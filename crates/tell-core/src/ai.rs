//! AI の API キー（#159）の設定のロジック。
//!
//! - どの AI の API か（[`AiProvider`]）と、`settings.json` に置く有効 / 無効（[`AiSettings`]）
//! - キーが使えるかを確かめる問い合わせ（[`verify_request`]）と、その応答の扱い（[`classify_verification`]・
//!   保存するかの判断は [`decide_key`]）
//! - 設定の画面の、キーの入力欄の状態（[`AiKeyForm`]）
//!
//! API キーそのものは、ここにも `settings.json` にも持たない（tell-app が OS の資格情報の保存場所に
//! 置く）。通信も tell-app で行い、その結果をここに渡す。

use std::fmt;

use serde::{Deserialize, Serialize};

/// AI の API の提供元。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AiProvider {
    /// Claude（Anthropic）
    Anthropic,
    /// ChatGPT（OpenAI）
    OpenAi,
}

impl AiProvider {
    /// すべての提供元（設定の画面に並べる順）。
    pub const ALL: [Self; 2] = [Self::Anthropic, Self::OpenAi];

    /// 画面やログに出す名前（固有名詞なので翻訳しない）。
    pub const fn name(self) -> &'static str {
        match self {
            Self::Anthropic => "Anthropic",
            Self::OpenAi => "OpenAI",
        }
    }
}

impl fmt::Display for AiProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// `settings.json` の `ai`。API キーは持たない。
///
/// 項目が無い古い `settings.json` は、どちらも無効として読む。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiSettings {
    pub anthropic: AiProviderSettings,
    pub openai: AiProviderSettings,
}

impl AiSettings {
    pub fn provider(&self, provider: AiProvider) -> &AiProviderSettings {
        match provider {
            AiProvider::Anthropic => &self.anthropic,
            AiProvider::OpenAi => &self.openai,
        }
    }

    pub fn provider_mut(&mut self, provider: AiProvider) -> &mut AiProviderSettings {
        match provider {
            AiProvider::Anthropic => &mut self.anthropic,
            AiProvider::OpenAi => &mut self.openai,
        }
    }
}

/// 提供元ごとの設定。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiProviderSettings {
    /// 使うか。既定は無効
    pub enabled: bool,
}

/// キーを確かめる問い合わせ（モデルの一覧。料金がかからず、応答も小さい）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyRequest {
    pub url: &'static str,
    /// 付けるヘッダー。キーを含むものは `secret` を `true` にする（ログに出さないため）
    pub headers: Vec<RequestHeader>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct RequestHeader {
    pub name: &'static str,
    pub value: String,
    pub secret: bool,
}

impl fmt::Debug for RequestHeader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = if self.secret { "***" } else { &self.value };
        write!(f, "{}: {value}", self.name)
    }
}

/// Anthropic の API の版（`anthropic-version` のヘッダー）。
pub const ANTHROPIC_API_VERSION: &str = "2023-06-01";
pub const ANTHROPIC_MODELS_URL: &str = "https://api.anthropic.com/v1/models";
pub const OPENAI_MODELS_URL: &str = "https://api.openai.com/v1/models";

/// `key` が使えるかを確かめる問い合わせ（`GET`）。
pub fn verify_request(provider: AiProvider, key: &str) -> VerifyRequest {
    match provider {
        AiProvider::Anthropic => VerifyRequest {
            url: ANTHROPIC_MODELS_URL,
            headers: vec![
                RequestHeader {
                    name: "x-api-key",
                    value: key.to_owned(),
                    secret: true,
                },
                RequestHeader {
                    name: "anthropic-version",
                    value: ANTHROPIC_API_VERSION.to_owned(),
                    secret: false,
                },
            ],
        },
        AiProvider::OpenAi => VerifyRequest {
            url: OPENAI_MODELS_URL,
            headers: vec![RequestHeader {
                name: "authorization",
                value: format!("Bearer {key}"),
                secret: true,
            }],
        },
    }
}

/// キーを確かめられなかった理由。応答の本文は使わない（OpenAI はキーの一部を本文に入れて返すため）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiKeyError {
    /// キーが正しくない（401）
    InvalidKey,
    /// キーに権限が無い（403）
    PermissionDenied,
    /// レート制限・使用量の上限（429）
    RateLimited,
    /// 提供元のサーバーのエラー（5xx。Anthropic の 529 Overloaded を含む）
    Server { status: u16 },
    /// そのほかの HTTP のエラー
    Http { status: u16 },
    /// 通信できなかった
    Network { detail: String },
}

/// キーを確かめた応答の HTTP の状態から、使えるかを決める。2xx なら使える。
pub fn classify_verification(status: u16) -> Result<(), AiKeyError> {
    match status {
        200..=299 => Ok(()),
        401 => Err(AiKeyError::InvalidKey),
        403 => Err(AiKeyError::PermissionDenied),
        429 => Err(AiKeyError::RateLimited),
        500..=599 => Err(AiKeyError::Server { status }),
        _ => Err(AiKeyError::Http { status }),
    }
}

/// キーを確かめた結果から決めた、キーの扱い（[`decide_key`]）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyDecision {
    /// 使えると確かめた。保存する
    Verified,
    /// 確かめられなかった（一時的な失敗）。保存して、確かめられなかったことを知らせる
    Unverified(AiKeyError),
    /// 提供元にキーを拒まれた。保存しない
    Rejected(AiKeyError),
}

/// キーを確かめた結果から、保存するかを決める。
///
/// 保存しないのは、提供元がキーを拒んだとき（401 / 403）だけ。429 は認証が通ったあとに返り
/// （OpenAI はクレジットが無いと 429 を返す）、5xx・通信の失敗・そのほかの状態はキーの正しさと
/// 関係が無いので、保存して「確かめられなかった」と知らせる（オフラインのときなどもキーを入れられる）。
pub fn decide_key(verified: Result<(), AiKeyError>) -> KeyDecision {
    match verified {
        Ok(()) => KeyDecision::Verified,
        Err(error @ (AiKeyError::InvalidKey | AiKeyError::PermissionDenied)) => {
            KeyDecision::Rejected(error)
        }
        Err(
            error @ (AiKeyError::RateLimited
            | AiKeyError::Server { .. }
            | AiKeyError::Http { .. }
            | AiKeyError::Network { .. }),
        ) => KeyDecision::Unverified(error),
    }
}

/// 保存のボタンを押したときに行うこと（[`AiKeyForm::start_save`]）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveStart {
    /// このキー（前後の空白を除いたもの）を確かめる
    Verify(String),
    /// 入力が空（入力欄に「必須」と出す）
    Missing,
    /// 確かめている途中（何もしない）
    Busy,
}

/// 設定の画面の、提供元ごとのキーの入力欄の状態。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AiKeyForm {
    /// 資格情報の保存場所にキーがあるか
    pub has_key: bool,
    /// キーを確かめている途中か
    pub verifying: bool,
    /// 空のまま保存しようとした
    pub key_missing: bool,
    /// 保存できたら増える（画面は入力欄を空にする）
    pub saved_serial: i32,
}

impl AiKeyForm {
    pub fn new(has_key: bool) -> Self {
        Self {
            has_key,
            ..Self::default()
        }
    }

    /// 保存のボタンを押した。確かめ始めるなら `verifying` にする。
    pub fn start_save(&mut self, input: &str) -> SaveStart {
        if self.verifying {
            return SaveStart::Busy;
        }
        let key = input.trim();
        if key.is_empty() {
            self.key_missing = true;
            return SaveStart::Missing;
        }
        self.key_missing = false;
        self.verifying = true;
        SaveStart::Verify(key.to_owned())
    }

    /// 確かめ終わった。`stored` はキーを確かめて資格情報の保存場所に置けたか。置けなければ前の状態
    /// （前のキーがあればそれ）のまま。
    pub fn finish_save(&mut self, stored: bool) {
        self.verifying = false;
        if stored {
            self.has_key = true;
            self.saved_serial = self.saved_serial.wrapping_add(1);
        }
    }

    /// 入力し直した（「必須」の表示を消す）。
    pub fn edited(&mut self) {
        self.key_missing = false;
    }

    /// キーを消せるか（確かめている途中は、結果と入れ違いにならないよう消さない）。
    pub fn can_delete(&self) -> bool {
        self.has_key && !self.verifying
    }

    /// キーを消した。
    pub fn deleted(&mut self) {
        self.has_key = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    #[test]
    fn providers_have_names() {
        assert_eq!(AiProvider::Anthropic.name(), "Anthropic");
        assert_eq!(AiProvider::OpenAi.to_string(), "OpenAI");
        assert_eq!(AiProvider::ALL, [AiProvider::Anthropic, AiProvider::OpenAi]);
    }

    #[test]
    fn old_settings_without_ai_are_disabled() {
        let settings: Settings = serde_json::from_str(r#"{"theme":"dark"}"#).unwrap();
        assert_eq!(settings.ai, AiSettings::default());
        assert!(!settings.ai.anthropic.enabled);
        assert!(!settings.ai.openai.enabled);
        // ai はあっても、提供元の項目が欠けている
        let partial: Settings =
            serde_json::from_str(r#"{"ai":{"openai":{"enabled":true}}}"#).unwrap();
        assert!(!partial.ai.anthropic.enabled);
        assert!(partial.ai.openai.enabled);
        let empty: Settings = serde_json::from_str(r#"{"ai":{"anthropic":{}}}"#).unwrap();
        assert_eq!(empty.ai, AiSettings::default());
    }

    #[test]
    fn ai_settings_round_trip_without_keys() {
        let mut settings = Settings::default();
        settings.ai.provider_mut(AiProvider::Anthropic).enabled = true;
        let json = serde_json::to_string(&settings).unwrap();
        assert!(
            json.contains(r#""ai":{"anthropic":{"enabled":true},"openai":{"enabled":false}}"#),
            "{json}"
        );
        assert!(!json.to_lowercase().contains("key"), "{json}");
        let read: Settings = serde_json::from_str(&json).unwrap();
        assert!(read.ai.provider(AiProvider::Anthropic).enabled);
        assert!(!read.ai.provider(AiProvider::OpenAi).enabled);
    }

    #[test]
    fn anthropic_request_uses_the_api_key_header() {
        let request = verify_request(AiProvider::Anthropic, "sk-ant-123");
        assert_eq!(request.url, "https://api.anthropic.com/v1/models");
        assert_eq!(
            request
                .headers
                .iter()
                .map(|h| (h.name, h.value.as_str(), h.secret))
                .collect::<Vec<_>>(),
            [
                ("x-api-key", "sk-ant-123", true),
                ("anthropic-version", "2023-06-01", false)
            ]
        );
    }

    #[test]
    fn openai_request_uses_a_bearer_token() {
        let request = verify_request(AiProvider::OpenAi, "sk-123");
        assert_eq!(request.url, "https://api.openai.com/v1/models");
        assert_eq!(request.headers.len(), 1);
        assert_eq!(request.headers[0].name, "authorization");
        assert_eq!(request.headers[0].value, "Bearer sk-123");
        assert!(request.headers[0].secret);
    }

    #[test]
    fn secret_headers_are_hidden_in_debug_output() {
        let request = verify_request(AiProvider::Anthropic, "sk-ant-secret");
        let debug = format!("{request:?}");
        assert!(!debug.contains("sk-ant-secret"), "{debug}");
        assert!(debug.contains("x-api-key: ***"), "{debug}");
        assert!(debug.contains("anthropic-version: 2023-06-01"), "{debug}");
    }

    #[test]
    fn classifies_verification_statuses() {
        assert_eq!(classify_verification(200), Ok(()));
        assert_eq!(classify_verification(204), Ok(()));
        assert_eq!(classify_verification(401), Err(AiKeyError::InvalidKey));
        assert_eq!(
            classify_verification(403),
            Err(AiKeyError::PermissionDenied)
        );
        assert_eq!(classify_verification(429), Err(AiKeyError::RateLimited));
        assert_eq!(
            classify_verification(500),
            Err(AiKeyError::Server { status: 500 })
        );
        // Anthropic の Overloaded
        assert_eq!(
            classify_verification(529),
            Err(AiKeyError::Server { status: 529 })
        );
        assert_eq!(
            classify_verification(404),
            Err(AiKeyError::Http { status: 404 })
        );
        assert_eq!(
            classify_verification(302),
            Err(AiKeyError::Http { status: 302 })
        );
    }

    #[test]
    fn verified_key_is_stored() {
        assert_eq!(decide_key(Ok(())), KeyDecision::Verified);
    }

    #[test]
    fn rejects_only_keys_the_provider_refused() {
        assert_eq!(
            decide_key(Err(AiKeyError::InvalidKey)),
            KeyDecision::Rejected(AiKeyError::InvalidKey)
        );
        assert_eq!(
            decide_key(Err(AiKeyError::PermissionDenied)),
            KeyDecision::Rejected(AiKeyError::PermissionDenied)
        );
    }

    #[test]
    fn stores_keys_that_could_not_be_verified() {
        // 状態から決めた結果も通して確かめる（429・5xx・そのほかの状態）
        for status in [429, 500, 503, 529, 404, 302] {
            let decision = decide_key(classify_verification(status));
            assert!(
                matches!(decision, KeyDecision::Unverified(_)),
                "{status}: {decision:?}"
            );
        }
        assert_eq!(
            decide_key(Err(AiKeyError::RateLimited)),
            KeyDecision::Unverified(AiKeyError::RateLimited)
        );
        // 通信の失敗（オフライン・プロキシなど）
        let network = AiKeyError::Network {
            detail: "timed out".into(),
        };
        assert_eq!(
            decide_key(Err(network.clone())),
            KeyDecision::Unverified(network)
        );
        // 401 / 403 は状態から決めても拒む
        for status in [401, 403] {
            assert!(
                matches!(
                    decide_key(classify_verification(status)),
                    KeyDecision::Rejected(_)
                ),
                "{status}"
            );
        }
    }

    #[test]
    fn saving_requires_a_key() {
        let mut form = AiKeyForm::default();
        assert_eq!(form.start_save(" \n\t"), SaveStart::Missing);
        assert!(form.key_missing);
        assert!(!form.verifying);
        // 入力し直すと「必須」の表示を消す
        form.edited();
        assert!(!form.key_missing);
    }

    #[test]
    fn saving_trims_the_key_and_blocks_until_finished() {
        let mut form = AiKeyForm::new(false);
        form.key_missing = true;
        assert_eq!(
            form.start_save("  sk-123 \n"),
            SaveStart::Verify("sk-123".into())
        );
        assert!(form.verifying);
        assert!(!form.key_missing);
        // 確かめている途中は、もう一度押しても確かめない
        assert_eq!(form.start_save("sk-456"), SaveStart::Busy);
        assert!(!form.can_delete());
    }

    #[test]
    fn stored_key_bumps_the_serial() {
        let mut form = AiKeyForm::new(false);
        form.start_save("sk-123");
        form.finish_save(true);
        assert!(form.has_key);
        assert!(!form.verifying);
        assert_eq!(form.saved_serial, 1);
        assert!(form.can_delete());
    }

    #[test]
    fn failed_verification_keeps_the_previous_key() {
        // 前のキーがあれば残る
        let mut form = AiKeyForm::new(true);
        form.start_save("sk-bad");
        form.finish_save(false);
        assert!(form.has_key);
        assert!(!form.verifying);
        assert_eq!(form.saved_serial, 0);

        // 無ければ無いまま
        let mut form = AiKeyForm::new(false);
        form.start_save("sk-bad");
        form.finish_save(false);
        assert!(!form.has_key);
        assert!(!form.can_delete());
    }

    #[test]
    fn deleting_removes_the_key() {
        let mut form = AiKeyForm::new(true);
        assert!(form.can_delete());
        form.deleted();
        assert!(!form.has_key);
        assert!(!form.can_delete());
        // 消したあとも保存し直せる
        assert_eq!(
            form.start_save("sk-new"),
            SaveStart::Verify("sk-new".into())
        );
    }
}
