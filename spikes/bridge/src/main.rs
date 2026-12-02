//! ブリッジの試作用の「Hello World」（#226 / #209）。
//!
//! Electron 版のアプリ内アップデートで入れ替わったあとに起動して、次のことを画面で確かめるためのもの。
//! - 版（Velopack でインストールされていれば Velopack が持っている版）
//! - 実行ファイルの場所と、起動のときの引数
//! - Electron 版の設定フォルダが残っているか
//! - 「更新を確認」で、Velopack の次の版への更新を受け取れるか

// Windows で起動したときに、コンソールの窓を出さない。
#![cfg_attr(windows, windows_subsystem = "windows")]

mod config;

use std::path::Path;
use std::thread;

use config::{UpdateRepo, describe_settings_dir, electron_settings_dir};
use velopack::locator::LocationContext;
use velopack::logging;
use velopack::sources::HttpSource;
use velopack::{UpdateCheck, UpdateManager, VelopackApp};

slint::slint! {
    #[edition = "1.19"]
    import { Button, VerticalBox } from "std-widgets.slint";

    export component MainWindow inherits Window {
        in property <string> version;
        in property <string> exe-path;
        in property <string> args;
        in property <string> source;
        in property <string> settings-dir;
        in property <bool> busy;
        in property <string> status;
        in property <string> log-path;
        callback check-update();

        title: "tell（ブリッジの試作）";
        min-width: 480px;

        VerticalBox {
            Text {
                text: "Hello, tell " + root.version;
                font-size: 24px;
            }
            Text {
                text: "実行ファイル: " + root.exe-path;
                wrap: word-wrap;
            }
            Text {
                text: "起動の引数: " + root.args;
                wrap: word-wrap;
            }
            Text {
                text: "Electron 版の設定フォルダ: " + root.settings-dir;
                wrap: word-wrap;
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
        }
    }
}

fn main() -> Result<(), slint::PlatformError> {
    // Velopack の決まりで、最初に呼ぶ（インストール・更新のときのフックで、ここで終了することがある）。
    VelopackApp::build().run();

    let log_path = logging::default_logfile_path(LocationContext::FromCurrentExe);
    logging::init_logging("tell", Some(&log_path), false, false, None);

    let window = MainWindow::new()?;
    window.set_log_path(log_path.display().to_string().into());
    window.set_exe_path(
        std::env::current_exe()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|error| format!("（分かりません: {error}）"))
            .into(),
    );
    let args: Vec<String> = std::env::args().skip(1).collect();
    window.set_args(if args.is_empty() {
        "（なし）".into()
    } else {
        args.join(" ").into()
    });
    window.set_settings_dir(settings_dir_text().into());

    let repo = UpdateRepo::from_build_env();
    match &repo {
        Ok(repo) => {
            window.set_source(format!("{}/", repo.feed_url()).into());
            window.set_version(current_version(repo).into());
        }
        Err(message) => {
            window.set_source("（設定の誤り）".into());
            window.set_version(env!("CARGO_PKG_VERSION").into());
            window.set_status(message.clone().into());
        }
    }

    let weak = window.as_weak();
    window.on_check_update(move || {
        let Ok(repo) = repo.clone() else {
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
            let message = check_and_apply(&repo).unwrap_or_else(|error| error);
            let _ = weak.upgrade_in_event_loop(move |window| {
                window.set_busy(false);
                window.set_status(message.into());
            });
        });
    });

    window.run()
}

fn settings_dir_text() -> String {
    let home = std::env::var("HOME").ok();
    let appdata = std::env::var("APPDATA").ok();
    let dir = electron_settings_dir(std::env::consts::OS, home.as_deref(), appdata.as_deref());
    let (exists, entries) = match dir.as_deref() {
        Some(dir) if dir.is_dir() => (true, count_entries(dir)),
        _ => (false, 0),
    };
    describe_settings_dir(dir.as_ref(), exists, entries)
}

fn count_entries(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .map(|entries| entries.count())
        .unwrap_or(0)
}

fn manager(repo: &UpdateRepo) -> Result<UpdateManager, String> {
    UpdateManager::new(HttpSource::new(repo.feed_url()), None, None).map_err(|error| {
        format!("Velopack でインストールされていないため、更新を確認できません（{error}）")
    })
}

/// インストール済みなら Velopack が知っている版、そうでなければ Cargo の版を返す。
fn current_version(repo: &UpdateRepo) -> String {
    match manager(repo) {
        Ok(manager) => manager.get_current_version_as_string(),
        Err(_) => format!("{}（Velopack の管理の外）", env!("CARGO_PKG_VERSION")),
    }
}

fn check_and_apply(repo: &UpdateRepo) -> Result<String, String> {
    let manager = manager(repo)?;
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
