//! テーマと OS の外観。
//!
//! - System のときに OS の外観に従うため、winit の `theme()` と `ThemeChanged` を読み、ストアに送る
//!   （Slint の `Palette` からは OS の外観を読めない）
//! - macOS と Windows では `Palette.color-scheme` がタイトルバーに伝わらないため、winit の
//!   `set_theme` でタイトルバーの外観を合わせる

use slint::ComponentHandle;
use slint::winit_030::{WinitWindowAccessor, winit};
use tell_core::settings::ThemeMode;
use tell_core::view_state::ViewEvent;

use crate::AppWindow;
use crate::store::Store;

/// ウィンドウの今の外観がダークか。winit のウィンドウがまだ無い、または分からなければ `None`。
fn window_is_dark(ui: &AppWindow) -> Option<bool> {
    ui.window()
        .with_winit_window(|window: &winit::window::Window| window.theme())
        .flatten()
        .map(|theme| theme == winit::window::Theme::Dark)
}

/// タイトルバーなど、OS が描く部分の外観を合わせる。System のときは OS に任せる。
fn apply_window_theme(ui: &AppWindow, mode: ThemeMode) {
    ui.window()
        .with_winit_window(|window: &winit::window::Window| {
            window.set_theme(match mode {
                ThemeMode::Light => Some(winit::window::Theme::Light),
                ThemeMode::Dark => Some(winit::window::Theme::Dark),
                ThemeMode::System => None,
            });
        });
}

/// System のときに、OS の外観を読み直してストアに送る。
fn refresh_system_appearance(ui: &AppWindow, store: &Store) {
    if store.state().theme() != ThemeMode::System {
        return;
    }
    if let Some(dark) = window_is_dark(ui) {
        store.dispatch(ViewEvent::SystemAppearance { dark });
    }
}

/// テーマを選ぶ（設定の画面から、または起動時に設定から）。
pub fn select(ui: &AppWindow, store: &Store, mode: ThemeMode) {
    store.dispatch(ViewEvent::SelectTheme(mode));
    apply_window_theme(ui, mode);
    refresh_system_appearance(ui, store);
}

/// winit のウィンドウができたあとに呼ぶ。今のテーマをタイトルバーに合わせ、OS の外観を読む。
pub fn start(ui: &AppWindow, store: &Store) {
    apply_window_theme(ui, store.state().theme());
    refresh_system_appearance(ui, store);
}

/// OS の外観が変わったら、ストアに送る（System のときだけ反映される）。
pub fn handle_event(store: &Store, event: &winit::event::WindowEvent) {
    if let winit::event::WindowEvent::ThemeChanged(theme) = event {
        store.dispatch(ViewEvent::SystemAppearance {
            dark: *theme == winit::window::Theme::Dark,
        });
    }
}
