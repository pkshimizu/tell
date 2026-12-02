//! 画面の状態のストア。
//!
//! 状態と遷移は tell-core の [`ViewState`] にあり、ここではそれを画面のスレッドで持ち、変わったら
//! 画面（`AppState` / `Theme`）に入れ直す。画面からの操作（`AppState` のコールバック）や、別スレッド
//! の処理の結果は、[`Store::dispatch`] に [`ViewEvent`] を渡して反映する。

use std::cell::RefCell;
use std::rc::Rc;

use slint::ComponentHandle;
use tell_core::settings::ThemeMode as CoreThemeMode;
use tell_core::view_state::{Screen as CoreScreen, ViewEvent, ViewState};

use crate::shared_settings::SharedSettings;
use crate::{AppState, AppWindow, Screen, Theme, ThemeMode, settings_screen, theme};

pub struct Store {
    state: RefCell<ViewState>,
    ui: slint::Weak<AppWindow>,
}

impl Store {
    /// ストアを作り、今の状態を画面に入れる。
    pub fn new(ui: &AppWindow, state: ViewState) -> Rc<Self> {
        let store = Rc::new(Self {
            state: RefCell::new(state),
            ui: ui.as_weak(),
        });
        store.sync();
        store
    }

    /// 出来事を反映し、変わったら画面に入れ直す。
    pub fn dispatch(&self, event: ViewEvent) {
        let changed = self.state.borrow_mut().apply(event);
        if changed {
            self.sync();
        }
    }

    /// 今の状態の写し。
    pub fn state(&self) -> ViewState {
        self.state.borrow().clone()
    }

    fn sync(&self) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let state = self.state.borrow();
        let app = ui.global::<AppState>();
        app.set_screen(to_ui_screen(state.screen()));
        app.set_debug_enabled(state.debug_enabled());
        app.set_theme_mode(to_ui_theme(state.theme()));
        app.set_update_ready(state.shows_update_button());
        settings_screen::sync_update_card(&ui, state.update());
        ui.global::<Theme>().invoke_set_dark(state.is_dark());
    }
}

/// `AppState` のコールバックを、ストアにつなぐ。選んだテーマは共有の設定に保存する。
pub fn install(ui: &AppWindow, store: &Rc<Store>, settings: &Rc<SharedSettings>) {
    let app = ui.global::<AppState>();

    let weak_store = Rc::downgrade(store);
    app.on_navigate(move |screen| {
        if let Some(store) = weak_store.upgrade() {
            store.dispatch(ViewEvent::Navigate(from_ui_screen(screen)));
        }
    });

    let weak_store = Rc::downgrade(store);
    let weak_ui = ui.as_weak();
    let weak_settings = Rc::downgrade(settings);
    app.on_select_theme(move |mode| {
        let mode = from_ui_theme(mode);
        if let (Some(store), Some(ui)) = (weak_store.upgrade(), weak_ui.upgrade()) {
            theme::select(&ui, &store, mode);
        }
        if let Some(settings) = weak_settings.upgrade() {
            settings.update(|settings| settings.theme = mode);
        }
    });
}

pub fn to_ui_screen(screen: CoreScreen) -> Screen {
    match screen {
        CoreScreen::Home => Screen::Home,
        CoreScreen::Settings => Screen::Settings,
        CoreScreen::Debug => Screen::Debug,
    }
}

pub fn from_ui_screen(screen: Screen) -> CoreScreen {
    match screen {
        Screen::Home => CoreScreen::Home,
        Screen::Settings => CoreScreen::Settings,
        Screen::Debug => CoreScreen::Debug,
    }
}

pub fn to_ui_theme(mode: CoreThemeMode) -> ThemeMode {
    match mode {
        CoreThemeMode::Light => ThemeMode::Light,
        CoreThemeMode::Dark => ThemeMode::Dark,
        CoreThemeMode::System => ThemeMode::System,
    }
}

pub fn from_ui_theme(mode: ThemeMode) -> CoreThemeMode {
    match mode {
        ThemeMode::Light => CoreThemeMode::Light,
        ThemeMode::Dark => CoreThemeMode::Dark,
        ThemeMode::System => CoreThemeMode::System,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_screens_both_ways() {
        for screen in [CoreScreen::Home, CoreScreen::Settings, CoreScreen::Debug] {
            assert_eq!(from_ui_screen(to_ui_screen(screen)), screen);
        }
        assert_eq!(to_ui_screen(CoreScreen::Settings), Screen::Settings);
    }

    #[test]
    fn converts_theme_modes_both_ways() {
        for mode in [
            CoreThemeMode::Light,
            CoreThemeMode::Dark,
            CoreThemeMode::System,
        ] {
            assert_eq!(from_ui_theme(to_ui_theme(mode)), mode);
        }
        assert_eq!(to_ui_theme(CoreThemeMode::Dark), ThemeMode::Dark);
    }
}
