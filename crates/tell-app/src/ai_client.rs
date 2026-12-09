//! AI の API キー（#159）が使えるかを確かめる通信（reqwest + rustls）。
//!
//! 問い合わせの形（URL・ヘッダー）と応答の扱いは `tell_core::ai` のものを使い、ここでは通信とログだけを
//! 行う。キーはヘッダーにだけ入れ、sensitive にしてログや `Debug` に出さない。応答の本文は読まない
//! （OpenAI はキーの一部を本文に入れて返すため）。

use std::fmt::Write as _;
use std::time::Duration;

use reqwest::header::{HeaderName, HeaderValue};
use tell_core::ai::{AiKeyError, AiProvider, classify_verification, verify_request};

use crate::credentials::Secret;

/// ログの target。
pub const LOG_TARGET: &str = "ai_api";

/// 1 回の問い合わせの時間切れ。
const TIMEOUT: Duration = Duration::from_secs(30);

/// キーを確かめるクライアント。`Clone` しても接続のプールを共有する。
#[derive(Debug, Clone)]
pub struct AiKeyVerifier {
    http: reqwest::Client,
    /// 問い合わせ先を替える（テスト用）。`None` なら各社の API
    base_url: Option<String>,
}

impl AiKeyVerifier {
    pub fn new() -> Result<Self, AiKeyError> {
        Self::build(None)
    }

    /// 問い合わせ先を替えたクライアント（テスト用）。プロキシは使わない。
    #[cfg(test)]
    fn with_base_url(base_url: &str) -> Self {
        Self::build(Some(base_url.trim_end_matches('/').to_owned())).unwrap()
    }

    fn build(base_url: Option<String>) -> Result<Self, AiKeyError> {
        let mut builder = reqwest::Client::builder()
            .user_agent(concat!("tell/", env!("CARGO_PKG_VERSION")))
            .timeout(TIMEOUT);
        if base_url.is_some() {
            builder = builder.no_proxy();
        }
        let http = builder.build().map_err(|error| network_error(&error))?;
        Ok(Self { http, base_url })
    }

    /// `key` で `provider` の API に問い合わせ、使えるかを確かめる。
    pub async fn verify(&self, provider: AiProvider, key: &Secret) -> Result<(), AiKeyError> {
        let spec = verify_request(provider, key.expose());
        let url = self.endpoint(spec.url);
        let mut request = self.http.get(&url);
        for header in &spec.headers {
            let mut value = HeaderValue::from_str(&header.value)
                // ヘッダーに入れられない文字を含むキーは、各社の API でも通らない
                .map_err(|_| AiKeyError::InvalidKey)?;
            value.set_sensitive(header.secret);
            request = request.header(HeaderName::from_static(header.name), value);
        }
        let status = match request.send().await {
            Ok(response) => response.status().as_u16(),
            Err(error) => {
                let error = network_error(&error);
                tracing::error!(target: LOG_TARGET, "{provider} GET {url} failed: {error:?}");
                return Err(error);
            }
        };
        let result = classify_verification(status);
        match &result {
            Ok(()) => tracing::debug!(target: LOG_TARGET, "{provider} GET {url} -> {status}"),
            Err(error) => {
                tracing::error!(target: LOG_TARGET, "{provider} GET {url} -> {status}: {error:?}");
            }
        }
        result
    }

    fn endpoint(&self, url: &str) -> String {
        let Some(base_url) = &self.base_url else {
            return url.to_owned();
        };
        // https://api.example.com/v1/models の、パスから先を替える
        let path = url
            .strip_prefix("https://")
            .and_then(|rest| rest.find('/').map(|index| &rest[index..]))
            .unwrap_or("/");
        format!("{base_url}{path}")
    }
}

fn network_error(error: &reqwest::Error) -> AiKeyError {
    let mut detail = error.to_string();
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        let _ = write!(detail, ": {cause}");
        source = cause.source();
    }
    AiKeyError::Network { detail }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_logs::Logs;
    use crate::test_server::{Response, TestServer};

    const KEY: &str = "sk-test-key-never-logged";

    fn key() -> Secret {
        Secret::new(KEY)
    }

    #[tokio::test]
    async fn verifies_an_anthropic_key_with_its_headers() {
        let server = TestServer::start(|_| Response::new(200, r#"{"data":[]}"#));
        let verifier = AiKeyVerifier::with_base_url(&server.url);
        assert_eq!(verifier.verify(AiProvider::Anthropic, &key()).await, Ok(()));
        let requests = server.requests();
        assert_eq!(requests.len(), 1);
        let request = &requests[0];
        assert_eq!(request.method, "GET");
        assert_eq!(request.path, "/v1/models");
        assert_eq!(request.header("x-api-key"), Some(KEY));
        assert_eq!(request.header("anthropic-version"), Some("2023-06-01"));
        assert_eq!(request.header("authorization"), None);
    }

    #[tokio::test]
    async fn verifies_an_openai_key_with_a_bearer_token() {
        let server = TestServer::start(|_| Response::new(200, r#"{"data":[]}"#));
        let verifier = AiKeyVerifier::with_base_url(&server.url);
        assert_eq!(verifier.verify(AiProvider::OpenAi, &key()).await, Ok(()));
        let request = &server.requests()[0];
        assert_eq!(request.path, "/v1/models");
        assert_eq!(
            request.header("authorization"),
            Some("Bearer sk-test-key-never-logged")
        );
        assert_eq!(request.header("x-api-key"), None);
    }

    #[tokio::test]
    async fn rejected_keys_are_classified_by_status() {
        let server = TestServer::start(|request| {
            let status = match request.header("x-api-key") {
                Some("forbidden") => 403,
                Some("limited") => 429,
                Some("overloaded") => 529,
                _ => 401,
            };
            Response::new(status, r#"{"error":{"message":"sk-...***"}}"#)
        });
        let verifier = AiKeyVerifier::with_base_url(&server.url);
        let verify = |value: &'static str| {
            let verifier = verifier.clone();
            async move {
                verifier
                    .verify(AiProvider::Anthropic, &Secret::new(value))
                    .await
            }
        };
        assert_eq!(verify("wrong").await, Err(AiKeyError::InvalidKey));
        assert_eq!(verify("forbidden").await, Err(AiKeyError::PermissionDenied));
        assert_eq!(verify("limited").await, Err(AiKeyError::RateLimited));
        assert_eq!(
            verify("overloaded").await,
            Err(AiKeyError::Server { status: 529 })
        );
    }

    #[tokio::test]
    async fn connection_failures_are_network_errors() {
        // 使っていないポート（開いてすぐ閉じる）
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let verifier = AiKeyVerifier::with_base_url(&format!("http://127.0.0.1:{port}"));
        let result = verifier.verify(AiProvider::OpenAi, &key()).await;
        assert!(
            matches!(result, Err(AiKeyError::Network { .. })),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn key_with_invalid_characters_is_invalid() {
        let verifier = AiKeyVerifier::with_base_url("http://127.0.0.1:9");
        assert_eq!(
            verifier
                .verify(AiProvider::Anthropic, &Secret::new("bad\nkey"))
                .await,
            Err(AiKeyError::InvalidKey)
        );
    }

    #[tokio::test]
    async fn logs_requests_without_the_key() {
        let server = TestServer::start(|request| match request.header("authorization") {
            Some(_) => Response::new(401, r#"{"error":{"message":"Incorrect API key"}}"#),
            None => Response::new(200, "{}"),
        });
        let verifier = AiKeyVerifier::with_base_url(&server.url);
        let logs = Logs::default();
        logs.capture();

        verifier
            .verify(AiProvider::Anthropic, &key())
            .await
            .unwrap();
        let _ = verifier.verify(AiProvider::OpenAi, &key()).await;

        let text = logs.text();
        assert!(!text.contains(KEY), "{text}");
        assert!(
            text.lines().any(|line| line.contains("DEBUG")
                && line.contains("Anthropic GET")
                && line.contains("-> 200")),
            "{text}"
        );
        assert!(
            text.lines().any(|line| line.contains("ERROR")
                && line.contains("OpenAI GET")
                && line.contains("-> 401: InvalidKey")),
            "{text}"
        );
    }

    #[test]
    fn uses_the_real_urls_without_a_base_url() {
        let verifier = AiKeyVerifier::new().unwrap();
        assert_eq!(
            verifier.endpoint("https://api.openai.com/v1/models"),
            "https://api.openai.com/v1/models"
        );
        let test = AiKeyVerifier::with_base_url("http://127.0.0.1:1/");
        assert_eq!(
            test.endpoint("https://api.anthropic.com/v1/models"),
            "http://127.0.0.1:1/v1/models"
        );
    }

    /// 実際の API で確かめる（キーを環境変数で渡す）。
    /// `TELL_TEST_ANTHROPIC_API_KEY=... cargo test -p tell-app -- --ignored real_ai_api`
    #[tokio::test]
    #[ignore = "実際の AI の API を使う"]
    async fn real_ai_api() {
        let verifier = AiKeyVerifier::new().unwrap();
        for (provider, name) in [
            (AiProvider::Anthropic, "TELL_TEST_ANTHROPIC_API_KEY"),
            (AiProvider::OpenAi, "TELL_TEST_OPENAI_API_KEY"),
        ] {
            assert_eq!(
                verifier
                    .verify(provider, &Secret::new("sk-invalid-key"))
                    .await,
                Err(AiKeyError::InvalidKey),
                "{provider}"
            );
            if let Ok(value) = std::env::var(name) {
                assert_eq!(
                    verifier.verify(provider, &Secret::new(value)).await,
                    Ok(()),
                    "{provider}"
                );
            }
        }
    }
}
