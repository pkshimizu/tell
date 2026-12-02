//! tell の Rust + Slint 版の実行ファイル。
//!
//! 画面の骨組み（#217）: メインウィンドウ、サイドバーと画面の切り替え、テーマ、共通の部品、
//! 別スレッドの処理と画面のつなぎ込み。その上に、PR の一覧（#218、pull_requests.rs）と設定の画面
//! （#220）を足している。
//!
//! 設定（`settings.json`）は起動のときに読み込み、[`SharedSettings`] にまとめて持つ。設定を変える
//! 画面は、どれもそこを通して保存する。

// リリースのビルドでは、Windows でコンソールのウィンドウを出さない
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app_dirs;
mod avatar;
mod background;
// 通信・保存・ログ（#216）。画面とのつなぎ込み（#218・#220）までは、使っていない関数がある
#[allow(dead_code)]
mod credentials;
#[allow(dead_code)]
mod github_client;
mod logging;
#[allow(dead_code)]
mod migration;
mod pull_requests;
mod settings_actions;
mod settings_screen;
#[allow(dead_code)]
mod settings_store;
mod shared_settings;
mod store;
mod system;
#[cfg(test)]
mod test_logs;
#[cfg(test)]
mod test_server;
mod theme;
#[cfg(test)]
mod ui_rules;
mod window_state;

use std::rc::Rc;
use std::sync::Arc;

use slint::ComponentHandle;
use slint::winit_030::{EventResult, WinitWindowAccessor};
use tell_core::update::{UnsupportedReason, UpdateStatus};
use tell_core::view_state::ViewState;

use crate::background::{BackgroundRuntime, SlintDispatcher};
use crate::credentials::KeyringStore;
use crate::shared_settings::SharedSettings;
use crate::store::Store;
use crate::window_state::{WindowStateFile, WindowTracker};

slint::include_modules!();

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // ディスプレイの一覧と OS の外観を読むため、winit のバックエンドを使う
    // （SLINT_BACKEND を指定したときは、そちらを使う。例: winit-software）
    if std::env::var_os("SLINT_BACKEND").is_none() {
        slint::BackendSelector::new()
            .backend_name("winit".into())
            .select()?;
    }

    let dirs = app_dirs::resolve();
    // ログは main の終わりまで書けるよう、guard を持っておく
    let _log_guard = dirs.as_ref().and_then(|dirs| {
        logging::init(&dirs.logs)
            .inspect_err(|error| eprintln!("ログを始められません: {error}"))
            .ok()
    });
    let startup = match (&dirs, app_dirs::electron_dir()) {
        (Some(dirs), Some(electron_dir)) => {
            tracing::info!("設定フォルダ: {}", dirs.config.display());
            tracing::info!("ログフォルダ: {}", dirs.logs.display());
            Some(migration::load_settings(
                &dirs.config,
                &electron_dir,
                &KeyringStore,
            ))
        }
        _ => {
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

    // 画面の状態。テーマは settings.json から読む。更新の状態は Velopack（#219）からまだ読まない
    let debug_enabled = cfg!(debug_assertions);
    let update = if debug_enabled {
        UpdateStatus::Unsupported {
            reason: UnsupportedReason::Development,
        }
    } else {
        UpdateStatus::Idle
    };
    let store = Store::new(
        &ui,
        ViewState::new(
            debug_enabled,
            shared_settings.read(|settings| settings.theme),
            update,
        ),
    );
    store::install(&ui, &store, &shared_settings);

    // 別スレッドの処理
    let runtime = BackgroundRuntime::new(Arc::new(SlintDispatcher))?;
    avatar::install(&ui, runtime.handle());
    system::install(&ui);
    let _settings_screen = settings_screen::install(
        &ui,
        Rc::clone(&shared_settings),
        Arc::new(KeyringStore),
        runtime.handle(),
    );
    pull_requests::install(
        &ui,
        Rc::clone(&shared_settings),
        Arc::new(KeyringStore),
        runtime.handle(),
    );

    // ウィンドウの位置とサイズ
    let window_file = dirs.as_ref().map(|dirs| WindowStateFile::new(&dirs.config));
    let saved = window_file.as_ref().and_then(WindowStateFile::load);
    let tracker = Rc::new(WindowTracker::default());
    window_state::restore_before_show(&ui, saved.as_ref());

    let window_file = Rc::new(window_file);
    let save_window = {
        let weak = ui.as_weak();
        let tracker = Rc::clone(&tracker);
        let window_file = Rc::clone(&window_file);
        move || {
            if let (Some(ui), Some(file)) = (weak.upgrade(), window_file.as_ref()) {
                window_state::save(&ui, &tracker, file);
            }
        }
    };

    let on_close = save_window.clone();
    ui.window().on_close_requested(move || {
        on_close();
        slint::CloseRequestResponse::HideWindow
    });
    let on_quit = save_window;
    app.on_quit(move || {
        on_quit();
        if let Err(error) = slint::quit_event_loop() {
            eprintln!("終了できません: {error}");
        }
    });

    {
        let tracker = Rc::clone(&tracker);
        let weak_store = Rc::downgrade(&store);
        ui.window().on_winit_window_event(move |window, event| {
            window_state::handle_event(&tracker, window, event);
            if let Some(store) = weak_store.upgrade() {
                theme::handle_event(&store, event);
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
    runtime.shutdown();
    Ok(())
}
