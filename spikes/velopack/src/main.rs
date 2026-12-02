//! Velopack の試作用の最小のアプリ（#228 / #211）。
//!
//! 版と更新の取得元を表示し、「更新を確認」で Velopack の更新を取って再起動する。
//! Slint の Royalty-free ライセンスの表示（`AboutSlint`）の見え方も確かめられるようにしている。

// Windows で起動したときに、コンソールの窓を出さない。
#![cfg_attr(windows, windows_subsystem = "windows")]

mod update;

use std::thread;

use update::{SourceKind, UpdateConfig};
use velopack::locator::LocationContext;
use velopack::logging;
use velopack::sources::{GithubSource, HttpSource};
use velopack::{UpdateCheck, UpdateManager, VelopackApp};

slint::slint! {
    #[edition = "1.19"]
    import { AboutSlint, Button, VerticalBox } from "std-widgets.slint";

    export component MainWindow inherits Window {
        in property <string> version;
        in property <string> source;
        in property <bool> busy;
        in property <string> status;
        in property <string> log-path;
        callback check-update();

        title: "tell（Velopack の試作）";
        min-width: 420px;

        VerticalBox {
            Text {
                text: "tell " + root.version;
                font-size: 24px;
            }
            Text {
                text: "更新の取得元: " + root.source;
                wrap: word-wrap;
            }
            Button {
                text: "更新を確認";
                enabled: !root.busy;
                clicked => {
                    root.check-update();
                }
            }
            Text {
                text: root.status;
                wrap: word-wrap;
            }
            Text {
                text: "ログ: " + root.log-path;
                wrap: word-wrap;
            }
            AboutSlint { }
        }
    }
}

fn main() -> Result<(), slint::PlatformError> {
    // Velopack の決まりで、最初に呼ぶ（インストール・更新のときのフックで、ここで終了することがある）。
    VelopackApp::build().run();

    // 更新の経過（差分を使ったか、完全なパッケージに切り替えたか）をファイルに残す。
    let log_path = logging::default_logfile_path(LocationContext::FromCurrentExe);
    logging::init_logging("tell", Some(&log_path), false, false, None);

    let config = UpdateConfig::from_build_env();
    let window = MainWindow::new()?;
    window.set_log_path(log_path.display().to_string().into());

    match &config {
        Ok(config) => {
            window.set_source(config.describe().into());
            window.set_version(current_version(config).into());
        }
        Err(message) => {
            window.set_source("（設定の誤り）".into());
            window.set_version(env!("CARGO_PKG_VERSION").into());
            window.set_status(message.clone().into());
        }
    }

    let weak = window.as_weak();
    window.on_check_update(move || {
        let Ok(config) = config.clone() else {
            return;
        };
        let Some(window) = weak.upgrade() else {
            return;
        };
        window.set_busy(true);
        window.set_status("更新を確認しています…".into());
        let weak = weak.clone();
        thread::spawn(move || {
            // 更新があれば、ダウンロードして適用し、再起動する（成功すれば戻らない）。
            let message = check_and_apply(&config).unwrap_or_else(|error| error);
            let _ = weak.upgrade_in_event_loop(move |window| {
                window.set_busy(false);
                window.set_status(message.into());
            });
        });
    });

    window.run()
}

fn manager(config: &UpdateConfig) -> Result<UpdateManager, String> {
    let result = match config.kind {
        SourceKind::Http => UpdateManager::new(HttpSource::new(config.http_feed_url()), None, None),
        SourceKind::Github => UpdateManager::new(
            GithubSource::new(&config.github_repo_url(), None, false),
            None,
            None,
        ),
    };
    result.map_err(|error| {
        format!("Velopack でインストールされていないため、更新を確認できません（{error}）")
    })
}

/// インストール済みなら Velopack が知っている版、そうでなければ Cargo の版を返す。
fn current_version(config: &UpdateConfig) -> String {
    match manager(config) {
        Ok(manager) => manager.get_current_version_as_string(),
        Err(_) => format!("{}（未インストール）", env!("CARGO_PKG_VERSION")),
    }
}

fn check_and_apply(config: &UpdateConfig) -> Result<String, String> {
    let manager = manager(config)?;
    let check = manager
        .check_for_updates()
        .map_err(|error| format!("更新の確認に失敗しました: {error}"))?;
    match check {
        UpdateCheck::RemoteIsEmpty => Ok("取得元にリリースがありません".to_string()),
        UpdateCheck::NoUpdateAvailable => Ok("最新の版です".to_string()),
        UpdateCheck::UpdateAvailable(info) => {
            manager
                .download_updates(&info, None)
                .map_err(|error| format!("更新のダウンロードに失敗しました: {error}"))?;
            manager
                .apply_updates_and_restart(&*info)
                .map_err(|error| format!("更新の適用に失敗しました: {error}"))?;
            Ok("更新を適用しています…".to_string())
        }
    }
}
