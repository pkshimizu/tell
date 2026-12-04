//! 開発ビルドだけの Debug Store ビューア（Electron 版の `debug-store.ts` / `store-viewer.tsx`）の、
//! 画面に依存しない部分: 設定を JSON にして秘密の値を伏せることと、開くショートカットの判定。

use serde_json::Value;

use crate::settings::Settings;

/// 伏せた値の代わりに出す文字。
pub const MASK: &str = "********";

/// 設定を、整形した JSON の文字列にする。PAT などの秘密の値は伏せる。
///
/// 今の `settings.json` には PAT を入れていない（資格情報の保存先に置く）が、項目が増えても
/// 画面に出さないよう、名前で判定して伏せる（[`is_secret_key`]）。
pub fn settings_json(settings: &Settings) -> String {
    match serde_json::to_value(settings) {
        Ok(mut value) => {
            mask_secrets(&mut value);
            serde_json::to_string_pretty(&value).unwrap_or_else(|error| error.to_string())
        }
        Err(error) => error.to_string(),
    }
}

/// JSON の中の、秘密の値（[`is_secret_key`] の名前の項目）を [`MASK`] に置き換える。
/// 値が空の文字列か null なら、無いことが分かるようそのままにする。
pub fn mask_secrets(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (key, item) in map.iter_mut() {
                if is_secret_key(key) {
                    if !matches!(item, Value::Null) && item.as_str() != Some("") {
                        *item = Value::String(MASK.to_owned());
                    }
                } else {
                    mask_secrets(item);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(mask_secrets),
        _ => {}
    }
}

/// 秘密の値の項目の名前か（`token`・`accessToken`・`personal_access_token`・`pat`・`password`・`secret`）。
pub fn is_secret_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    lower == "pat"
        || ["token", "password", "secret"]
            .iter()
            .any(|word| lower.contains(word))
}

/// 押したキーと修飾キー。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KeyModifiers {
    pub control: bool,
    pub shift: bool,
    pub alt: bool,
    /// macOS の Command（Windows のキー）
    pub meta: bool,
}

/// Debug Store ビューアを開くショートカット（Cmd/Ctrl+Shift+D）か。macOS では Command、それ以外では
/// Control と組み合わせる（Electron の `CommandOrControl`）。`key` は押したキーの文字。
pub fn is_debug_store_shortcut(key: &str, modifiers: KeyModifiers, macos: bool) -> bool {
    let command = if macos {
        modifiers.meta && !modifiers.control
    } else {
        modifiers.control && !modifiers.meta
    };
    command && modifiers.shift && !modifiers.alt && key.eq_ignore_ascii_case("d")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn masks_secret_values_at_any_depth() {
        let mut value = json!({
            "theme": "dark",
            "token": "ghp_secret",
            "github": {
                "accounts": [
                    { "login": "alice", "accessToken": "ghp_a", "personal_access_token": "ghp_b" },
                    { "login": "bob", "PAT": "ghp_c", "password": 1234, "clientSecret": { "x": 1 } }
                ]
            }
        });
        mask_secrets(&mut value);
        assert_eq!(
            value,
            json!({
                "theme": "dark",
                "token": MASK,
                "github": {
                    "accounts": [
                        { "login": "alice", "accessToken": MASK, "personal_access_token": MASK },
                        { "login": "bob", "PAT": MASK, "password": MASK, "clientSecret": MASK }
                    ]
                }
            })
        );
    }

    #[test]
    fn keeps_missing_secrets_visible_as_missing() {
        let mut value = json!({ "token": "", "accessToken": null });
        mask_secrets(&mut value);
        assert_eq!(value, json!({ "token": "", "accessToken": null }));
    }

    #[test]
    fn does_not_mask_similar_but_harmless_names() {
        for key in ["path", "patch", "expires", "login", "html_url"] {
            assert!(!is_secret_key(key), "{key}");
        }
    }

    #[test]
    fn shows_settings_as_pretty_json() {
        let json = settings_json(&Settings::default());
        let parsed: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, serde_json::to_value(Settings::default()).unwrap());
        assert!(json.contains('\n'), "{json}");
    }

    #[test]
    fn opens_with_command_shift_d_on_macos() {
        let command_shift = KeyModifiers {
            meta: true,
            shift: true,
            ..KeyModifiers::default()
        };
        assert!(is_debug_store_shortcut("d", command_shift, true));
        assert!(is_debug_store_shortcut("D", command_shift, true));
        assert!(!is_debug_store_shortcut("d", command_shift, false));
        assert!(!is_debug_store_shortcut("e", command_shift, true));
    }

    #[test]
    fn opens_with_control_shift_d_elsewhere() {
        let control_shift = KeyModifiers {
            control: true,
            shift: true,
            ..KeyModifiers::default()
        };
        assert!(is_debug_store_shortcut("D", control_shift, false));
        assert!(!is_debug_store_shortcut("D", control_shift, true));
    }

    #[test]
    fn needs_exactly_the_shortcut_modifiers() {
        let cases = [
            // Shift が無い
            KeyModifiers {
                control: true,
                ..KeyModifiers::default()
            },
            // Alt が余分
            KeyModifiers {
                control: true,
                shift: true,
                alt: true,
                ..KeyModifiers::default()
            },
            // Control と Meta の両方
            KeyModifiers {
                control: true,
                shift: true,
                meta: true,
                ..KeyModifiers::default()
            },
            KeyModifiers::default(),
        ];
        for modifiers in cases {
            assert!(
                !is_debug_store_shortcut("d", modifiers, false),
                "{modifiers:?}"
            );
        }
    }
}
