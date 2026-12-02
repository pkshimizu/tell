//! tell の Rust + Slint 版の実行ファイル。
//!
//! 画面の骨組み（#217）: メインウィンドウ、サイドバーと画面の切り替え、テーマ、共通の部品、
//! 別スレッドの処理と画面のつなぎ込み。PR の一覧（#218）や設定（#220）の中身は、この上に足す。

// リリースのビルドでは、Windows でコンソールのウィンドウを出さない
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app_dirs;
mod avatar;
mod background;
mod store;
mod system;
mod theme;
#[cfg(test)]
mod ui_rules;
mod window_state;

use std::rc::Rc;
use std::sync::Arc;

use slint::ComponentHandle;
use slint::winit_030::{EventResult, WinitWindowAccessor};
use tell_core::settings::ThemeMode as CoreThemeMode;
use tell_core::update::{UnsupportedReason, UpdateStatus};
use tell_core::view_state::ViewState;

use crate::background::{BackgroundRuntime, SlintDispatcher};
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
    if dirs.is_none() {
        eprintln!("ホームフォルダが分からないため、設定フォルダを決められません");
    }

    let ui = AppWindow::new()?;
    let app = ui.global::<AppState>();
    app.set_version(env!("CARGO_PKG_VERSION").into());
    // macOS ではシステムのメニューバーに出す。Windows では出さない（Electron 版の autoHideMenuBar と同じ）
    app.set_show_menu_bar(cfg!(target_os = "macos"));

    // 画面の状態。テーマは settings.json（#216）、更新の状態は Velopack（#219）からまだ読まない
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
        ViewState::new(debug_enabled, CoreThemeMode::System, update),
    );
    store::install(&ui, &store);

    // 別スレッドの処理
    let runtime = BackgroundRuntime::new(Arc::new(SlintDispatcher))?;
    avatar::install(&ui, runtime.handle());
    system::install(&ui);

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
