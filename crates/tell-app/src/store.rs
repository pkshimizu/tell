//! 画面の状態のストア。
//!
//! 状態と遷移は tell-core の [`ViewState`] にあり、ここではそれを画面のスレッドで持ち、変わったら
//! 画面（`AppState` / `Theme`）に入れ直す。画面からの操作（`AppState` のコールバック）や、別スレッド
//! の処理の結果は、[`Store::dispatch`] に [`ViewEvent`] を渡して反映する。

use std::cell::RefCell;
use std::rc::Rc;

use slint::ComponentHandle;
use tell_core::settings::ThemeMode as CoreThemeMode;
use tell_core::settings_screen::SettingsNotice;
use tell_core::update::UpdateStatus;
use tell_core::view_state::{Screen as CoreScreen, ViewEvent, ViewState};

use crate::shared_settings::SharedSettings;
use crate::{
    AppState, AppWindow, Screen, Theme, ThemeMode, settings_actions, settings_screen, theme,
};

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
        app.set_restart_prompt(state.prompts_restart());
        app.set_ready_version(ready_version(state.update()).into());
        settings_screen::sync_update_card(&ui, state.update());
        ui.global::<Theme>().invoke_set_dark(state.is_dark());
    }
}

/// `AppState` のコールバックを、ストアにつなぐ。選んだテーマは共有の設定に保存し、保存できなければ
/// トーストで知らせる。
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
        // 保存できなくても、選んだテーマは画面に当てたままにする（知らせるだけ）
        if let Some(settings) = weak_settings.upgrade()
            && let Err(notice) = save_theme(&settings, mode)
            && let Some(ui) = weak_ui.upgrade()
        {
            settings_screen::show_notice(&ui, &notice);
        }
    });
}

/// 選んだテーマを共有の設定に保存する。次の起動で残らない（保存しなかった・失敗した）なら、
/// 知らせる内容を返す。
fn save_theme(settings: &SharedSettings, mode: CoreThemeMode) -> Result<(), SettingsNotice> {
    let updated = settings.update(|settings| settings.theme = mode);
    settings_actions::check_saved(&updated.save)
}

/// 再起動すれば入る版。準備できていなければ空。
fn ready_version(status: &UpdateStatus) -> &str {
    match status {
        UpdateStatus::Ready { version } => version,
        _ => "",
    }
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
    fn ready_version_is_only_set_when_an_update_is_ready() {
        assert_eq!(
            ready_version(&UpdateStatus::Ready {
                version: "0.3.0".into()
            }),
            "0.3.0"
        );
        assert_eq!(
            ready_version(&UpdateStatus::Downloading {
                version: "0.3.0".into(),
                percent: 50.0
            }),
            ""
        );
        assert_eq!(ready_version(&UpdateStatus::Idle), "");
    }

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

    #[test]
    fn saving_the_theme_reports_only_lost_changes() {
        use std::fs;

        use tell_core::settings::Settings;

        use crate::settings_store::{SETTINGS_FILE, SettingsStore};

        let not_saved = |detail_is_empty: bool| {
            move |result: Result<(), SettingsNotice>| match result {
                Err(SettingsNotice::SettingsNotSaved { detail }) => {
                    assert_eq!(detail.is_empty(), detail_is_empty, "{detail}");
                }
                other => panic!("{other:?}"),
            }
        };

        // Saved / Unchanged は知らせない
        let dir = tempfile::tempdir().unwrap();
        let shared = SharedSettings::new(Settings::default(), Some(SettingsStore::new(dir.path())));
        assert_eq!(save_theme(&shared, CoreThemeMode::Dark), Ok(()));
        assert_eq!(save_theme(&shared, CoreThemeMode::Dark), Ok(()));
        assert_eq!(shared.get().theme, CoreThemeMode::Dark);

        // Skipped（設定フォルダが分からない）は知らせる。テーマはメモリの上では変わる
        let shared = SharedSettings::new(Settings::default(), None);
        not_saved(true)(save_theme(&shared, CoreThemeMode::Light));
        assert_eq!(shared.get().theme, CoreThemeMode::Light);

        // Skipped（settings.json を読めず、保存を止めている）も知らせる
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join(SETTINGS_FILE)).unwrap();
        let mut store = SettingsStore::new(dir.path());
        let (settings, _) = store.load();
        let shared = SharedSettings::new(settings, Some(store));
        not_saved(true)(save_theme(&shared, CoreThemeMode::Dark));

        // Failed（書けない）は、理由を添えて知らせる
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join("not-a-folder");
        fs::write(&blocker, "x").unwrap();
        let shared = SharedSettings::new(Settings::default(), Some(SettingsStore::new(&blocker)));
        not_saved(false)(save_theme(&shared, CoreThemeMode::Dark));
        assert_eq!(shared.get().theme, CoreThemeMode::Dark);
    }
}
