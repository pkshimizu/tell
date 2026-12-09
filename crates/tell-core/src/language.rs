//! 画面の言語（#132）。
//!
//! 設定（`settings.json` の `language`）で選ぶのは [`LanguageSetting`]（System / English / 日本語）。
//! System のときは OS の言語に従い、日本語なら日本語、それ以外は英語にする。OS の言語は呼び出し側
//! （tell-app）が OS から取って渡す。

use serde::{Deserialize, Serialize};

/// 設定で選ぶ言語。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LanguageSetting {
    #[serde(rename = "en")]
    English,
    #[serde(rename = "ja")]
    Japanese,
    /// OS の言語に従う。知らない値（後の版で足した言語など）も、これとして読む
    /// （`other` は最後の項目にしか付けられないので、ここに置く）
    #[default]
    #[serde(rename = "system", other)]
    System,
}

impl LanguageSetting {
    /// 設定の画面の選択肢の並び（System / English / 日本語）。
    pub const ALL: [Self; 3] = [Self::System, Self::English, Self::Japanese];

    /// 選択肢（[`Self::ALL`]）の中の位置。
    pub fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|setting| *setting == self)
            .expect("ALL has every language setting")
    }

    /// 選択肢の位置から引く。範囲外なら `None`。
    pub fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }

    /// 実際に使う言語。`system_locale` は OS の言語（`ja-JP`、`en_US.UTF-8` など。分からなければ
    /// `None`）。
    pub fn resolve(self, system_locale: Option<&str>) -> Language {
        match self {
            Self::English => Language::English,
            Self::Japanese => Language::Japanese,
            Self::System => match system_locale.map(primary_language) {
                Some(language) if language.eq_ignore_ascii_case("ja") => Language::Japanese,
                _ => Language::English,
            },
        }
    }
}

/// 画面に使う言語。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    English,
    Japanese,
}

impl Language {
    /// Slint の `select_bundled_translation` に渡す名前（`ui/translations/<名前>/`）。英語は訳を
    /// 持たない元の文言なので空にする。
    pub fn translation(self) -> &'static str {
        match self {
            Self::English => "",
            Self::Japanese => "ja",
        }
    }
}

/// ロケールの、言語の部分（`ja-JP` → `ja`、`en_US.UTF-8` → `en`）。
fn primary_language(locale: &str) -> &str {
    let locale = locale.trim();
    locale
        .find(['-', '_', '.', '@'])
        .map_or(locale, |end| &locale[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_settings_ignore_the_system_locale() {
        for locale in [Some("ja-JP"), Some("en-US"), None] {
            assert_eq!(
                LanguageSetting::English.resolve(locale),
                Language::English,
                "{locale:?}"
            );
            assert_eq!(
                LanguageSetting::Japanese.resolve(locale),
                Language::Japanese,
                "{locale:?}"
            );
        }
    }

    #[test]
    fn system_follows_japanese_locales() {
        for locale in [
            "ja",
            "ja-JP",
            "ja_JP",
            "ja_JP.UTF-8",
            "ja@calendar",
            "JA-jp",
            " ja-JP ",
        ] {
            assert_eq!(
                LanguageSetting::System.resolve(Some(locale)),
                Language::Japanese,
                "{locale}"
            );
        }
    }

    #[test]
    fn system_falls_back_to_english() {
        // 日本語以外（「ja」で始まるだけのジャワ語 jv / jav なども）と、分からないときは英語
        for locale in [
            Some("en-US"),
            Some("fr_FR.UTF-8"),
            Some("jav"),
            Some("jaa"),
            Some(""),
            Some("C"),
            None,
        ] {
            assert_eq!(
                LanguageSetting::System.resolve(locale),
                Language::English,
                "{locale:?}"
            );
        }
    }

    #[test]
    fn choices_are_system_english_japanese() {
        assert_eq!(
            LanguageSetting::ALL,
            [
                LanguageSetting::System,
                LanguageSetting::English,
                LanguageSetting::Japanese
            ]
        );
        for (index, setting) in LanguageSetting::ALL.into_iter().enumerate() {
            assert_eq!(setting.index(), index);
            assert_eq!(LanguageSetting::from_index(index), Some(setting));
        }
        assert_eq!(LanguageSetting::from_index(3), None);
        assert_eq!(LanguageSetting::from_index(usize::MAX), None);
        assert_eq!(LanguageSetting::default(), LanguageSetting::System);
    }

    #[test]
    fn reads_and_writes_short_names() {
        for (setting, json) in [
            (LanguageSetting::System, r#""system""#),
            (LanguageSetting::English, r#""en""#),
            (LanguageSetting::Japanese, r#""ja""#),
        ] {
            assert_eq!(serde_json::to_string(&setting).unwrap(), json);
            assert_eq!(
                serde_json::from_str::<LanguageSetting>(json).unwrap(),
                setting
            );
        }
    }

    #[test]
    fn unknown_language_reads_as_system() {
        // 後の版で足した言語を前の版で読んでも、設定の全体を読めなくしない
        assert_eq!(
            serde_json::from_str::<LanguageSetting>(r#""fr""#).unwrap(),
            LanguageSetting::System
        );
    }

    #[test]
    fn translation_names_match_the_translation_folders() {
        assert_eq!(Language::English.translation(), "");
        assert_eq!(Language::Japanese.translation(), "ja");
    }
}
