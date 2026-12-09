//! 画面の言語（#132）。
//!
//! 画面の文言は `.slint` の `@tr()` で書き、`ui/translations/` の `.po` を build.rs で実行ファイルに
//! 組み込んでいる。ここでは、設定（`settings.json` の `language`）で選んだ言語を
//! `slint::select_bundled_translation` で画面に当てる（再起動せずに切り替わる）。
//!
//! - 設定の画面の General の言語の選択（`SettingsState.select-language`）を、共有の設定に保存する。
//!   保存できなければトーストで知らせる（言語は画面に当てたままにする）
//! - 設定が変わったら（[`SharedSettings::subscribe`]）、言語を当て直す
//! - System のときは OS の言語に従う（起動のときと、設定を変えたときに読む）

use std::rc::Rc;

use slint::ComponentHandle;
use tell_core::language::{Language, LanguageSetting};
use tell_core::settings::Settings;
use tell_core::settings_screen::SettingsNotice;

use crate::shared_settings::SharedSettings;
use crate::{AppWindow, SettingsState, settings_actions, settings_screen};

/// OS の言語（`ja-JP` など）。分からなければ `None`。
fn system_locale() -> Option<String> {
    sys_locale::get_locale()
}

/// 設定で選んだ言語を、今の OS の言語で解決したもの。
pub fn current(settings: &Settings) -> Language {
    settings.language.resolve(system_locale().as_deref())
}

/// 画面の文言の言語を切り替える。
fn apply(language: Language) {
    if let Err(error) = slint::select_bundled_translation(language.translation()) {
        tracing::warn!("Failed to select the translation {language:?}: {error}");
    }
}

/// 画面に、今の言語の設定を入れる。
fn sync(ui: &AppWindow, settings: &Settings) {
    ui.global::<SettingsState>()
        .set_language_index(i32::try_from(settings.language.index()).unwrap_or(0));
    apply(current(settings));
}

/// 言語の選択を Rust につなぎ、今の設定の言語を画面に当てる。画面（`AppWindow`）を作ったあとに呼ぶ
/// （`select_bundled_translation` は画面を作る前には使えない）。
pub fn install(ui: &AppWindow, shared: &Rc<SharedSettings>) {
    shared.read(|settings| sync(ui, settings));

    let weak_ui = ui.as_weak();
    shared.subscribe(move |settings| {
        if let Some(ui) = weak_ui.upgrade() {
            sync(&ui, settings);
        }
    });

    let weak_ui = ui.as_weak();
    let weak_shared = Rc::downgrade(shared);
    ui.global::<SettingsState>()
        .on_select_language(move |index| {
            let Some(setting) = usize::try_from(index)
                .ok()
                .and_then(LanguageSetting::from_index)
            else {
                return;
            };
            // 保存できなくても、選んだ言語は画面に当てたままにする（知らせるだけ）
            if let Some(shared) = weak_shared.upgrade()
                && let Err(notice) = save_language(&shared, setting)
                && let Some(ui) = weak_ui.upgrade()
            {
                settings_screen::show_notice(&ui, &notice);
            }
        });
}

/// 選んだ言語を共有の設定に保存する。次の起動で残らない（保存しなかった・失敗した）なら、
/// 知らせる内容を返す。
fn save_language(shared: &SharedSettings, setting: LanguageSetting) -> Result<(), SettingsNotice> {
    let updated = shared.update(|settings| settings.language = setting);
    settings_actions::check_saved(&updated.save)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::fs;
    use std::path::Path;

    use super::*;
    use crate::settings_store::SettingsStore;

    fn not_saved(result: Result<(), SettingsNotice>) -> String {
        match result {
            Err(SettingsNotice::SettingsNotSaved { detail }) => detail,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn saves_the_language_without_touching_other_items() {
        let dir = tempfile::tempdir().unwrap();
        let settings = Settings {
            theme: tell_core::settings::ThemeMode::Dark,
            ..Settings::default()
        };
        let shared = SharedSettings::new(settings, Some(SettingsStore::new(dir.path())));
        let notified = Rc::new(Cell::new(0));
        {
            let notified = Rc::clone(&notified);
            shared.subscribe(move |_| notified.set(notified.get() + 1));
        }

        assert_eq!(save_language(&shared, LanguageSetting::Japanese), Ok(()));
        assert_eq!(shared.get().language, LanguageSetting::Japanese);
        let (saved, _) = SettingsStore::new(dir.path()).load();
        assert_eq!(saved.language, LanguageSetting::Japanese);
        // ほかの項目は残る
        assert_eq!(saved.theme, tell_core::settings::ThemeMode::Dark);
        assert_eq!(notified.get(), 1);

        // 同じ言語をもう一度選んでも、保存も知らせもしない
        assert_eq!(save_language(&shared, LanguageSetting::Japanese), Ok(()));
        assert_eq!(notified.get(), 1);

        assert_eq!(save_language(&shared, LanguageSetting::System), Ok(()));
        let (saved, _) = SettingsStore::new(dir.path()).load();
        assert_eq!(saved.language, LanguageSetting::System);
        assert_eq!(notified.get(), 2);
    }

    #[test]
    fn reports_a_language_that_will_be_lost() {
        // 設定フォルダが分からない（Skipped）。言語はメモリの上では変わる
        let shared = SharedSettings::new(Settings::default(), None);
        assert_eq!(
            not_saved(save_language(&shared, LanguageSetting::English)),
            ""
        );
        assert_eq!(shared.get().language, LanguageSetting::English);

        // 書けない（Failed）は、理由を添えて知らせる
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join("not-a-folder");
        fs::write(&blocker, "x").unwrap();
        let shared = SharedSettings::new(Settings::default(), Some(SettingsStore::new(&blocker)));
        assert!(!not_saved(save_language(&shared, LanguageSetting::Japanese)).is_empty());
        assert_eq!(shared.get().language, LanguageSetting::Japanese);
    }

    #[test]
    fn fixed_languages_do_not_depend_on_the_system() {
        let with = |language| Settings {
            language,
            ..Settings::default()
        };
        assert_eq!(
            current(&with(LanguageSetting::Japanese)),
            Language::Japanese
        );
        assert_eq!(current(&with(LanguageSetting::English)), Language::English);
    }

    #[test]
    fn every_translation_is_bundled() {
        // Language::translation の名前（英語の空を除く）が、ui/translations/<名前>/ にある
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/translations");
        for language in [Language::English, Language::Japanese] {
            let name = language.translation();
            if name.is_empty() {
                continue;
            }
            let po = root.join(name).join("LC_MESSAGES/tell-app.po");
            assert!(po.is_file(), "{}", po.display());
        }
    }
}
