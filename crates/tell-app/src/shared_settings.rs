//! アプリの中で 1 か所にまとめて持つ設定（`settings.json`）。
//!
//! 起動のときに読み込んだ [`Settings`] と [`SettingsStore`] をここに入れ、画面のスレッドで共有する
//! （`Rc<SharedSettings>`）。設定を変えるところ（設定の画面・PR の一覧の並べ替え・ウィンドウの状態）は、
//! どれも [`SharedSettings::update`] か [`SharedSettings::try_update`] を通す。
//!
//! - 変えるのは、ここで持っている今の値の写し。ほかの項目は今の値のまま保存するので、ある項目を
//!   保存しても、ほかの項目を古い値に戻さない
//! - 値が変わったときだけ保存し、[`SharedSettings::subscribe`] で登録した処理に知らせる
//! - [`SettingsStore::can_save`] が偽のとき（読めなかったファイルを守っているとき）や、設定フォルダが
//!   分からないときは保存しない（値はメモリの上では変わる）
//! - 保存の失敗はログに残す（画面の操作は続ける）

use std::cell::RefCell;
use std::rc::Rc;

use tell_core::settings::Settings;

use crate::settings_store::SettingsStore;

type Listener = Rc<dyn Fn(&Settings)>;

/// 共有の設定。画面のスレッドだけで使う。
pub struct SharedSettings {
    settings: RefCell<Settings>,
    store: Option<SettingsStore>,
    listeners: RefCell<Vec<Listener>>,
}

impl SharedSettings {
    /// 読み込んだ設定と、保存先（設定フォルダが分からなければ `None`）から作る。
    pub fn new(settings: Settings, store: Option<SettingsStore>) -> Rc<Self> {
        if let Some(store) = &store
            && !store.can_save()
        {
            tracing::warn!(
                "Settings changes will not be saved to {} (saving is disabled)",
                store.path().display()
            );
        }
        Rc::new(Self {
            settings: RefCell::new(settings),
            store,
            listeners: RefCell::new(Vec::new()),
        })
    }

    /// 今の値の写し。
    pub fn get(&self) -> Settings {
        self.settings.borrow().clone()
    }

    /// 今の値を読む（写さずに一部だけ読む）。`read` の中で `update` を呼ばない。
    pub fn read<R>(&self, read: impl FnOnce(&Settings) -> R) -> R {
        read(&self.settings.borrow())
    }

    /// 値を変えて保存する。変わったら、登録した処理に知らせる。
    pub fn update<R>(&self, change: impl FnOnce(&mut Settings) -> R) -> R {
        match self.try_update(|settings| Ok::<R, std::convert::Infallible>(change(settings))) {
            Ok(result) => result,
            Err(never) => match never {},
        }
    }

    /// 値を変えて保存する。`change` が失敗したら何も変えない（途中まで変えた値も捨てる）。
    pub fn try_update<R, E>(
        &self,
        change: impl FnOnce(&mut Settings) -> Result<R, E>,
    ) -> Result<R, E> {
        let mut next = self.get();
        let result = change(&mut next)?;
        if *self.settings.borrow() == next {
            return Ok(result);
        }
        self.save(&next);
        *self.settings.borrow_mut() = next.clone();
        // 知らせる処理の中で、さらに update を呼んでもよいように、借用を外してから呼ぶ
        let listeners = self.listeners.borrow().clone();
        for listener in listeners {
            listener(&next);
        }
        Ok(result)
    }

    /// 値が変わったときに呼ぶ処理を登録する。
    pub fn subscribe(&self, listener: impl Fn(&Settings) + 'static) {
        self.listeners.borrow_mut().push(Rc::new(listener));
    }

    fn save(&self, settings: &Settings) {
        let Some(store) = &self.store else {
            return;
        };
        if !store.can_save() {
            tracing::debug!("Skipped saving settings (saving is disabled)");
            return;
        }
        if let Err(error) = store.save(settings) {
            tracing::error!(
                "Failed to save settings to {}: {error}",
                store.path().display()
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fs;

    use tell_core::settings::{ReloadInterval, SettingsError, ThemeMode};
    use tell_core::window_state::WindowState;

    use super::*;
    use crate::settings_store::SETTINGS_FILE;

    fn shared_in(dir: &std::path::Path) -> Rc<SharedSettings> {
        let mut store = SettingsStore::new(dir);
        let (settings, _) = store.load();
        SharedSettings::new(settings, Some(store))
    }

    fn saved(dir: &std::path::Path) -> Settings {
        let mut store = SettingsStore::new(dir);
        store.load().0
    }

    #[test]
    fn saves_each_change() {
        let dir = tempfile::tempdir().unwrap();
        let shared = shared_in(dir.path());
        shared.update(|settings| settings.theme = ThemeMode::Dark);
        assert_eq!(saved(dir.path()).theme, ThemeMode::Dark);
        assert_eq!(shared.get().theme, ThemeMode::Dark);
    }

    #[test]
    fn saving_one_item_keeps_the_others() {
        let dir = tempfile::tempdir().unwrap();
        let shared = shared_in(dir.path());
        // 別々の画面が、それぞれの項目だけを変える
        shared.update(|settings| settings.theme = ThemeMode::Light);
        shared.update(|settings| settings.pull_requests.reload_interval = ReloadInterval::Ten);
        shared.update(|settings| settings.window = Some(WindowState::default()));

        let saved = saved(dir.path());
        assert_eq!(saved.theme, ThemeMode::Light);
        assert_eq!(saved.pull_requests.reload_interval, ReloadInterval::Ten);
        assert_eq!(saved.window, Some(WindowState::default()));
        assert_eq!(saved, shared.get());
    }

    #[test]
    fn failed_change_keeps_the_previous_value() {
        let dir = tempfile::tempdir().unwrap();
        let shared = shared_in(dir.path());
        let result = shared.try_update(|settings| {
            settings.theme = ThemeMode::Dark;
            settings.github.delete_account("missing")
        });
        assert_eq!(
            result,
            Err(SettingsError::AccountNotFound {
                id: "missing".into()
            })
        );
        // 途中まで変えたテーマも残さず、保存もしない
        assert_eq!(shared.get().theme, ThemeMode::System);
        assert!(!dir.path().join(SETTINGS_FILE).exists());
    }

    #[test]
    fn notifies_only_when_the_value_changes() {
        let dir = tempfile::tempdir().unwrap();
        let shared = shared_in(dir.path());
        let calls = Rc::new(Cell::new(0));
        let counted = Rc::clone(&calls);
        shared.subscribe(move |settings| {
            assert_eq!(settings.theme, ThemeMode::Dark);
            counted.set(counted.get() + 1);
        });
        shared.update(|settings| settings.theme = ThemeMode::Dark);
        shared.update(|settings| settings.theme = ThemeMode::Dark);
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn listeners_may_update_again() {
        let dir = tempfile::tempdir().unwrap();
        let shared = shared_in(dir.path());
        let weak = Rc::downgrade(&shared);
        shared.subscribe(move |settings| {
            if settings.theme == ThemeMode::Dark
                && let Some(shared) = weak.upgrade()
            {
                shared.update(|settings| {
                    settings.pull_requests.reload_interval = ReloadInterval::One;
                });
            }
        });
        shared.update(|settings| settings.theme = ThemeMode::Dark);
        assert_eq!(
            saved(dir.path()).pull_requests.reload_interval,
            ReloadInterval::One
        );
    }

    #[test]
    fn does_not_save_when_saving_is_disabled() {
        let dir = tempfile::tempdir().unwrap();
        // settings.json がフォルダだと読めず、保存が止まる
        fs::create_dir(dir.path().join(SETTINGS_FILE)).unwrap();
        let shared = shared_in(dir.path());
        shared.update(|settings| settings.theme = ThemeMode::Dark);
        // メモリの上では変わるが、元のファイル（ここではフォルダ）は触らない
        assert_eq!(shared.get().theme, ThemeMode::Dark);
        assert!(dir.path().join(SETTINGS_FILE).is_dir());
    }

    #[test]
    fn works_without_a_store() {
        let shared = SharedSettings::new(Settings::default(), None);
        shared.update(|settings| settings.theme = ThemeMode::Light);
        assert_eq!(shared.read(|settings| settings.theme), ThemeMode::Light);
    }
}
