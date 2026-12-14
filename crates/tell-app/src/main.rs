//! tell の Rust + Slint 版の実行ファイル。
//!
//! 画面の骨組み（#217）: メインウィンドウ、サイドバーと画面の切り替え、テーマ、共通の部品、
//! 別スレッドの処理と画面のつなぎ込み。その上に、PR の一覧（#218、pull_requests.rs）と設定の画面
//! （#220）、アプリ内アップデートと Debug Store ビューア（#219、updater.rs・debug_store.rs）、
//! 設定の画面の AI の API キー（#159、ai_settings.rs）と、画面の言語の切り替え（#132、language.rs）を
//! 足している。
//!
//! 設定（`settings.json`）は起動のときに読み込み、[`SharedSettings`] にまとめて持つ。設定を変える
//! 画面は、どれもそこを通して保存する。

// リリースのビルドでは、Windows でコンソールのウィンドウを出さない
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// MAS 版（#180）には Velopack を入れない。`--no-default-features --features mas` でビルドする
#[cfg(all(feature = "mas", feature = "velopack"))]
compile_error!(
    "The mas feature must not include Velopack. Build with `--no-default-features --features mas`."
);

mod ai_client;
mod ai_settings;
mod app_dirs;
mod avatar;
mod background;
// 通信・保存・ログ（#216）。画面とのつなぎ込み（#218・#220）までは、使っていない関数がある
#[allow(dead_code)]
mod credentials;
mod debug_store;
#[allow(dead_code)]
mod github_client;
mod language;
mod logging;
#[allow(dead_code)]
mod migration;
mod pull_requests;
mod settings_actions;
mod settings_screen;
#[allow(dead_code)]
mod settings_store;
mod shared_settings;
mod snapshot_store;
mod store;
mod system;
#[cfg(test)]
mod test_logs;
#[cfg(test)]
mod test_server;
mod theme;
#[cfg(test)]
mod translations;
#[cfg(test)]
mod ui_rules;
mod updater;
mod window_state;

use std::rc::Rc;
use std::sync::Arc;

use slint::ComponentHandle;
use slint::winit_030::winit::event_loop::ActiveEventLoop;
use slint::winit_030::{CustomApplicationHandler, EventResult, WinitWindowAccessor};
use tell_core::view_state::{Screen as CoreScreen, ViewEvent, ViewState};

use crate::background::{BackgroundRuntime, SlintDispatcher};
use crate::credentials::KeyringStore;
use crate::shared_settings::SharedSettings;
use crate::snapshot_store::SnapshotWriter;
use crate::store::Store;
use crate::window_state::WindowTracker;

slint::include_modules!();

/// winit のイベントループが終わるときの処理。
///
/// macOS の Dock の終了・ログアウトなど（NSApp の terminate:）では、winit は exiting を出したあと
/// そのままプロセスを終え、`ui.run()` から戻らない。終了のときの更新の適用を、ここでも行う。
struct ExitHandler;

impl CustomApplicationHandler for ExitHandler {
    fn exiting(&mut self, _event_loop: &ActiveEventLoop) -> EventResult {
        updater::apply_on_exit_from_event_loop();
        EventResult::Propagate
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Velopack の決まりで、最初に呼ぶ（インストール・更新のときのフックで、ここで終了することがある）
    #[cfg(all(feature = "velopack", not(feature = "mas")))]
    velopack::VelopackApp::build().run();

    // ディスプレイの一覧と OS の外観を読むため、winit のバックエンドを使う
    // （SLINT_BACKEND を指定したときは、そちらを使う。例: winit-software）
    if std::env::var_os("SLINT_BACKEND").is_none() {
        slint::BackendSelector::new()
            .backend_name("winit".into())
            .with_winit_custom_application_handler(ExitHandler)
            .select()?;
    }

    let dirs = app_dirs::resolve();
    // ログは main の終わりまで書けるよう、guard を持っておく
    let _log_guard = dirs.as_ref().and_then(|dirs| {
        logging::init(&dirs.logs)
            .inspect_err(|error| eprintln!("ログを始められません: {error}"))
            .ok()
    });
    let startup = match &dirs {
        Some(dirs) => {
            tracing::info!("設定フォルダ: {}", dirs.config.display());
            tracing::info!("ログフォルダ: {}", dirs.logs.display());
            // Mac App Store 版（#180）は Electron 版の設定を取り込まない（Sandbox の外を読めない）
            let electron_dir = migration::electron_dir_to_import(app_dirs::electron_dir());
            Some(migration::load_settings(
                &dirs.config,
                electron_dir.as_deref(),
                &KeyringStore,
            ))
        }
        None => {
            eprintln!("ホームフォルダが分からないため、設定フォルダを決められません");
            None
        }
    };

    // 設定はアプリの中でここだけに持つ（設定フォルダが分からなければ、既定の値で保存しない）
    let shared_settings = match startup {
        Some(startup) => SharedSettings::new(startup.settings, Some(startup.store)),
        None => SharedSettings::new(Default::default(), None),
    };

    let ui = AppWindow::new()?;
    let app = ui.global::<AppState>();
    app.set_version(env!("CARGO_PKG_VERSION").into());
    // macOS ではシステムのメニューバーに出す。Windows では出さない（Electron 版の autoHideMenuBar と同じ）
    app.set_show_menu_bar(cfg!(target_os = "macos"));
    // 画面の言語（#132）。settings.json の language（System なら OS の言語）を当てる
    language::install(&ui, &shared_settings);

    // 画面の状態。テーマは settings.json から読む。更新するかどうかは、ここで決める（updater.rs）
    let debug_enabled = cfg!(debug_assertions);
    let (update, update_backend) = updater::prepare();
    let store = Store::new(
        &ui,
        ViewState::new(
            debug_enabled,
            shared_settings.read(|settings| settings.theme),
            update,
        ),
    );
    store::install(&ui, &store, &shared_settings);
    if debug_enabled {
        debug_store::install(&ui, &shared_settings);
        debug_store::install_update_simulation(&ui, &store);
    }

    // 別スレッドの処理
    let runtime = BackgroundRuntime::new(Arc::new(SlintDispatcher))?;
    avatar::install(&ui, runtime.handle());
    system::install(&ui);
    let settings_screen = settings_screen::install(
        &ui,
        Rc::clone(&shared_settings),
        Arc::new(KeyringStore),
        runtime.handle(),
        // 設定の画面で PAT を更新したら、PR の一覧をすぐに取り直す
        pull_requests::refetch_after_token_update,
    );
    if debug_enabled {
        debug_store::install_sample_accounts(&ui, &settings_screen);
    }
    let _ai_settings = ai_settings::install(
        &ui,
        Rc::clone(&shared_settings),
        Arc::new(KeyringStore),
        runtime.handle(),
    );
    // 取得した PR のスナップショット（#160）。設定フォルダの SQLite に、専用のスレッドで書き込む
    let snapshots = SnapshotWriter::start(
        dirs.as_ref()
            .map(|dirs| dirs.config.join(snapshot_store::FILE_NAME)),
    );
    pull_requests::install(
        &ui,
        Rc::clone(&shared_settings),
        Arc::new(KeyringStore),
        runtime.handle(),
        snapshots,
    );

    // ウィンドウの位置とサイズ（settings.json の window）
    let saved = window_state::saved_state(&shared_settings);
    let tracker = Rc::new(WindowTracker::default());
    window_state::restore_before_show(&ui, saved.as_ref());

    let save_window = {
        let weak = ui.as_weak();
        let tracker = Rc::clone(&tracker);
        let shared_settings = Rc::clone(&shared_settings);
        move || {
            if let Some(ui) = weak.upgrade() {
                window_state::save(&ui, &tracker, &shared_settings);
            }
        }
    };

    let on_close = save_window.clone();
    ui.window().on_close_requested(move || {
        on_close();
        slint::CloseRequestResponse::HideWindow
    });
    // ウィンドウの状態を保存して終える（メニューの Quit と、更新の Restart now）
    let quit: Rc<dyn Fn()> = Rc::new(move || {
        save_window();
        if let Err(error) = slint::quit_event_loop() {
            eprintln!("終了できません: {error}");
        }
    });
    {
        let quit = Rc::clone(&quit);
        app.on_quit(move || quit());
    }
    let updater = updater::install(&ui, &store, update_backend, quit);

    {
        let tracker = Rc::clone(&tracker);
        let weak_store = Rc::downgrade(&store);
        let shortcut = debug_store::ShortcutTracker::default();
        ui.window().on_winit_window_event(move |window, event| {
            window_state::handle_event(&tracker, window, event);
            if let Some(store) = weak_store.upgrade() {
                theme::handle_event(&store, event);
                // Cmd/Ctrl+Shift+D で Debug の画面を開く（開発ビルドだけ。ほかでは ViewState が無視する）
                if shortcut.handle_event(event) {
                    store.dispatch(ViewEvent::Navigate(CoreScreen::Debug));
                }
            }
            EventResult::Propagate
        });
    }

    // 表示のあと（winit のウィンドウができてから）に行うこと。
    // Timer の 0 ms ではウィンドウがまだできていないことがあるため、できるのを待つ。
    {
        let weak = ui.as_weak();
        let store = Rc::clone(&store);
        let tracker = Rc::clone(&tracker);
        slint::spawn_local(async move {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            if let Err(error) = ui.window().winit_window().await {
                eprintln!("winit のウィンドウを取れません: {error}");
                return;
            }
            theme::start(&ui, &store);
            window_state::finish_restore(&ui, saved.as_ref(), &tracker);
        })?;
    }

    ui.run()?;
    // 準備できた更新があれば、終了後に適用する（Later を選んだときも、ここで入る）。
    // winit の exiting（ExitHandler）で先に適用していれば、何もしない
    updater.apply_on_exit();
    runtime.shutdown();
    Ok(())
}
