//! アプリで 1 つだけ持つ設定（`settings.json` の値と、その読み書きの [`SettingsStore`]）。
//!
//! 画面（PR の一覧 #218、設定 #220）やウィンドウの状態の保存（#239）は、ここを通して設定を読み、
//! 変える。変えるときは [`AppSettings::update`] で、値を変え、保存し、変わったことを登録した処理に
//! 知らせる（ほかの画面の表示を合わせるため）。画面のスレッドだけで使う。
//!
//! 保存できないとき（設定フォルダが決められない、`settings.json` を読めず保存を止めている）は、値は
//! メモリの上で変え、保存の失敗をログに残す。

use std::cell::RefCell;
use std::io;
use std::rc::Rc;

use tell_core::settings::Settings;

use crate::settings_store::SettingsStore;

type Listener = Rc<dyn Fn(&Settings)>;

/// アプリの設定。`Rc` で共有する。
pub struct AppSettings {
    settings: RefCell<Settings>,
    /// 設定フォルダが決められなければ `None`（保存しない）
    store: Option<SettingsStore>,
    listeners: RefCell<Vec<Listener>>,
}

impl AppSettings {
    pub fn new(settings: Settings, store: Option<SettingsStore>) -> Rc<Self> {
        Rc::new(Self {
            settings: RefCell::new(settings),
            store,
            listeners: RefCell::new(Vec::new()),
        })
    }

    /// 今の設定の写し。
    pub fn get(&self) -> Settings {
        self.settings.borrow().clone()
    }

    /// 設定を変えて保存し、変わったら登録した処理に知らせる。`change` の戻り値をそのまま返す。
    ///
    /// 保存に失敗しても、メモリの上の値は変えたままにする（ログに残す）。
    pub fn update<R>(&self, change: impl FnOnce(&mut Settings) -> R) -> R {
        let (result, changed) = {
            let mut settings = self.settings.borrow_mut();
            let before = settings.clone();
            let result = change(&mut settings);
            (result, *settings != before)
        };
        if changed {
            if let Err(error) = self.save() {
                tracing::error!("Failed to save settings: {error}");
            }
            self.notify();
        }
        result
    }

    fn save(&self) -> io::Result<()> {
        match &self.store {
            Some(store) => store.save(&self.settings.borrow()),
            None => Err(io::Error::other("the settings folder is unknown")),
        }
    }

    /// 設定が変わったときに呼ぶ処理を登録する。
    pub fn subscribe(&self, listener: impl Fn(&Settings) + 'static) {
        self.listeners.borrow_mut().push(Rc::new(listener));
    }

    fn notify(&self) {
        // 知らせた先で、さらに設定を変えたり登録したりできるよう、借用を外してから呼ぶ
        let listeners = self.listeners.borrow().clone();
        let settings = self.get();
        for listener in listeners {
            listener(&settings);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use tell_core::settings::{ReloadInterval, SortKey, ThemeMode};

    use super::*;

    #[test]
    fn update_saves_and_notifies() {
        let dir = tempfile::tempdir().unwrap();
        let settings = AppSettings::new(Settings::default(), Some(SettingsStore::new(dir.path())));
        let calls = Rc::new(Cell::new(0));
        let seen = Rc::clone(&calls);
        settings.subscribe(move |settings| {
            assert_eq!(settings.pull_requests.sort_by, SortKey::Author);
            seen.set(seen.get() + 1);
        });

        let returned = settings.update(|settings| {
            settings.pull_requests.sort_by = SortKey::Author;
            42
        });
        assert_eq!(returned, 42);
        assert_eq!(calls.get(), 1);
        assert_eq!(settings.get().pull_requests.sort_by, SortKey::Author);
        let (saved, _) = SettingsStore::new(dir.path()).load();
        assert_eq!(saved.pull_requests.sort_by, SortKey::Author);
    }

    #[test]
    fn unchanged_update_neither_saves_nor_notifies() {
        let dir = tempfile::tempdir().unwrap();
        let settings = AppSettings::new(Settings::default(), Some(SettingsStore::new(dir.path())));
        let calls = Rc::new(Cell::new(0));
        let seen = Rc::clone(&calls);
        settings.subscribe(move |_| seen.set(seen.get() + 1));
        settings.update(|settings| settings.theme = ThemeMode::System);
        assert_eq!(calls.get(), 0);
        assert!(!dir.path().join("settings.json").exists());
    }

    #[test]
    fn keeps_the_change_in_memory_without_a_settings_folder() {
        let settings = AppSettings::new(Settings::default(), None);
        settings.update(|settings| settings.pull_requests.reload_interval = ReloadInterval::One);
        assert_eq!(
            settings.get().pull_requests.reload_interval,
            ReloadInterval::One
        );
    }

    #[test]
    fn listeners_can_update_again() {
        let settings = AppSettings::new(Settings::default(), None);
        let inner = Rc::downgrade(&settings);
        settings.subscribe(move |current| {
            if current.theme == ThemeMode::Dark
                && let Some(settings) = inner.upgrade()
            {
                settings.update(|settings| settings.theme = ThemeMode::Light);
            }
        });
        settings.update(|settings| settings.theme = ThemeMode::Dark);
        assert_eq!(settings.get().theme, ThemeMode::Light);
    }
}
