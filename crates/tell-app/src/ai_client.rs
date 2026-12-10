//! AI の API との通信（reqwest + rustls）。
//!
//! - API キー（#159）が使えるかを確かめる（[`AiKeyVerifier`]）。応答の本文は読まない（OpenAI はキーの
//!   一部を本文に入れて返すため）
//! - PR の緊急度・優先度を判定してもらう（[`AiAssessor`]。#161）。本文は 2xx のときだけ読む
//!
//! 問い合わせの形（URL・ヘッダー・本文）と応答の扱いは `tell_core::ai`・
//! `tell_core::pull_request_priority` のものを使い、ここでは通信とログだけを行う。キーはヘッダーに
//! だけ入れ、sensitive にしてログや `Debug` に出さない。

use std::fmt::Write as _;
use std::time::Duration;

use reqwest::header::{HeaderName, HeaderValue};
use tell_core::ai::{AiKeyError, AiProvider, RequestHeader, classify_verification, verify_request};
use tell_core::pull_request_priority::{
    Assessment, AssessmentError, AssessmentInput, assessment_request, parse_assessment_response,
};

use crate::credentials::Secret;

/// ログの target。
pub const LOG_TARGET: &str = "ai_api";

/// 1 回の問い合わせの時間切れ。
const TIMEOUT: Duration = Duration::from_secs(30);
/// 判定の問い合わせの時間切れ（AI が考えて答えるので長めにする）。
const ASSESSMENT_TIMEOUT: Duration = Duration::from_secs(120);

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
        let http = http_client(base_url.is_some(), TIMEOUT)?;
        Ok(Self { http, base_url })
    }

    /// `key` で `provider` の API に問い合わせ、使えるかを確かめる。
    pub async fn verify(&self, provider: AiProvider, key: &Secret) -> Result<(), AiKeyError> {
        let spec = verify_request(provider, key.expose());
        let url = endpoint(self.base_url.as_deref(), spec.url);
        let request = with_headers(self.http.get(&url), &spec.headers)?;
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
}

/// PR の緊急度・優先度を AI に判定してもらうクライアント（#161）。`Clone` しても接続のプールを共有する。
#[derive(Debug, Clone)]
pub struct AiAssessor {
    http: reqwest::Client,
    /// 問い合わせ先を替える（テスト用）。`None` なら各社の API
    base_url: Option<String>,
}

impl AiAssessor {
    pub fn new() -> Result<Self, AiKeyError> {
        Self::build(None)
    }

    /// 問い合わせ先を替えたクライアント（テスト用）。プロキシは使わない。
    #[cfg(test)]
    fn with_base_url(base_url: &str) -> Self {
        Self::build(Some(base_url.trim_end_matches('/').to_owned())).unwrap()
    }

    fn build(base_url: Option<String>) -> Result<Self, AiKeyError> {
        let http = http_client(base_url.is_some(), ASSESSMENT_TIMEOUT)?;
        Ok(Self { http, base_url })
    }

    /// `key` で `provider` の API に、`input` の PR の判定を頼む。`label` はログに出す PR の名前
    /// （`owner/name#番号`）。
    pub async fn assess(
        &self,
        provider: AiProvider,
        key: &Secret,
        input: &AssessmentInput,
        today: &str,
        language: &str,
    ) -> Result<Assessment, AssessmentError> {
        let spec = assessment_request(provider, key.expose(), input, today, language);
        let url = endpoint(self.base_url.as_deref(), spec.url);
        let label = format!("{}#{}", input.repository, input.number);
        let request = with_headers(self.http.post(&url), &spec.headers)
            .map_err(AssessmentError::Api)?
            .body(spec.body);
        let response = match request.send().await {
            Ok(response) => response,
            Err(error) => {
                let error = network_error(&error);
                tracing::error!(target: LOG_TARGET, "{provider} POST {url} ({label}) failed: {error:?}");
                return Err(AssessmentError::Api(error));
            }
        };
        let status = response.status().as_u16();
        // 2xx でなければ本文を読まない（キーの一部を含むことがあるため）
        let body = if response.status().is_success() {
            match response.text().await {
                Ok(body) => body,
                Err(error) => {
                    let error = network_error(&error);
                    tracing::error!(target: LOG_TARGET, "{provider} POST {url} ({label}) -> {status}: {error:?}");
                    return Err(AssessmentError::Api(error));
                }
            }
        } else {
            String::new()
        };
        let result = parse_assessment_response(provider, status, &body);
        match &result {
            Ok(assessment) => tracing::debug!(
                target: LOG_TARGET,
                "{provider} POST {url} ({label}) -> {status}: {} / {}",
                assessment.urgency.as_str(),
                assessment.priority.as_str()
            ),
            Err(error) => {
                tracing::error!(target: LOG_TARGET, "{provider} POST {url} ({label}) -> {status}: {error:?}");
            }
        }
        result
    }
}

fn http_client(test: bool, timeout: Duration) -> Result<reqwest::Client, AiKeyError> {
    let mut builder = reqwest::Client::builder()
        .user_agent(concat!("tell/", env!("CARGO_PKG_VERSION")))
        .timeout(timeout);
    if test {
        builder = builder.no_proxy();
    }
    builder.build().map_err(|error| network_error(&error))
}

/// ヘッダーを付ける。キーを含むものは sensitive にする。
fn with_headers(
    mut request: reqwest::RequestBuilder,
    headers: &[RequestHeader],
) -> Result<reqwest::RequestBuilder, AiKeyError> {
    for header in headers {
        let mut value = HeaderValue::from_str(&header.value)
            // ヘッダーに入れられない文字を含むキーは、各社の API でも通らない
            .map_err(|_| AiKeyError::InvalidKey)?;
        value.set_sensitive(header.secret);
        request = request.header(HeaderName::from_static(header.name), value);
    }
    Ok(request)
}

/// 問い合わせ先の URL。`base_url`（テスト用）があれば、`url` のパスから先をそこにつなぐ。
fn endpoint(base_url: Option<&str>, url: &str) -> String {
    let Some(base_url) = base_url else {
        return url.to_owned();
    };
    // https://api.example.com/v1/models の、パスから先を替える
    let path = url
        .strip_prefix("https://")
        .and_then(|rest| rest.find('/').map(|index| &rest[index..]))
        .unwrap_or("/");
    format!("{base_url}{path}")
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
            endpoint(
                verifier.base_url.as_deref(),
                "https://api.openai.com/v1/models"
            ),
            "https://api.openai.com/v1/models"
        );
        let test = AiKeyVerifier::with_base_url("http://127.0.0.1:1/");
        assert_eq!(
            endpoint(
                test.base_url.as_deref(),
                "https://api.anthropic.com/v1/models"
            ),
            "http://127.0.0.1:1/v1/models"
        );
    }

    // --- 判定（#161） ---

    fn input() -> AssessmentInput {
        AssessmentInput {
            repository: "octo/tell".to_owned(),
            number: 7,
            title: "Fix the crash".to_owned(),
            description: String::new(),
            is_draft: false,
            author: "alice".to_owned(),
            created_at: "2026-12-01T00:00:00Z".to_owned(),
            updated_at: "2026-12-02T00:00:00Z".to_owned(),
            ci: None,
            reviewers: Vec::new(),
            review_comments: Vec::new(),
            omitted_review_comments: 0,
            recent_changes: Vec::new(),
        }
    }

    const ANSWER: &str = r#"{"urgency":"urgent","priority":"high","reason":"Hotfix for a crash."}"#;

    #[tokio::test]
    async fn assesses_with_anthropic() {
        let server = TestServer::start(|_| {
            Response::new(
                200,
                serde_json::json!({
                    "content": [{ "type": "text", "text": ANSWER }],
                    "stop_reason": "end_turn"
                })
                .to_string(),
            )
        });
        let assessor = AiAssessor::with_base_url(&server.url);
        let assessment = assessor
            .assess(
                AiProvider::Anthropic,
                &key(),
                &input(),
                "2026/12/10",
                "English",
            )
            .await
            .unwrap();
        assert_eq!(assessment.reason, "Hotfix for a crash.");
        let request = &server.requests()[0];
        assert_eq!(request.method, "POST");
        assert_eq!(request.path, "/v1/messages");
        assert_eq!(request.header("x-api-key"), Some(KEY));
        assert_eq!(request.header("content-type"), Some("application/json"));
        let body: serde_json::Value = serde_json::from_str(&request.body).unwrap();
        assert_eq!(body["model"], "claude-opus-5-5");
        assert!(!request.body.contains(KEY));
    }

    #[tokio::test]
    async fn assesses_with_openai() {
        let server = TestServer::start(|_| {
            Response::new(
                200,
                serde_json::json!({
                    "status": "completed",
                    "output": [{
                        "type": "message",
                        "content": [{ "type": "output_text", "text": ANSWER }]
                    }]
                })
                .to_string(),
            )
        });
        let assessor = AiAssessor::with_base_url(&server.url);
        let assessment = assessor
            .assess(AiProvider::OpenAi, &key(), &input(), "today", "English")
            .await
            .unwrap();
        assert_eq!(assessment.reason, "Hotfix for a crash.");
        let request = &server.requests()[0];
        assert_eq!(request.path, "/v1/responses");
        assert_eq!(
            request.header("authorization"),
            Some("Bearer sk-test-key-never-logged")
        );
    }

    #[tokio::test]
    async fn assessment_failures_are_classified_and_logged_without_the_key() {
        let server = TestServer::start(|request| {
            match request.header("x-api-key") {
                Some("limited") => Response::new(429, "{}"),
                Some("overloaded") => Response::new(529, "{}"),
                // OpenAI のように、キーの一部を本文に入れて返す
                _ => Response::new(
                    401,
                    r#"{"error":{"message":"Incorrect API key: sk-test-key-never-logged"}}"#,
                ),
            }
        });
        let assessor = AiAssessor::with_base_url(&server.url);
        let logs = Logs::default();
        logs.capture();
        let assess = |value: &'static str| {
            let assessor = assessor.clone();
            async move {
                assessor
                    .assess(
                        AiProvider::Anthropic,
                        &Secret::new(value),
                        &input(),
                        "today",
                        "English",
                    )
                    .await
            }
        };
        assert_eq!(
            assess(KEY).await,
            Err(AssessmentError::Api(AiKeyError::InvalidKey))
        );
        assert_eq!(
            assess("limited").await,
            Err(AssessmentError::Api(AiKeyError::RateLimited))
        );
        assert_eq!(
            assess("overloaded").await,
            Err(AssessmentError::Api(AiKeyError::Server { status: 529 }))
        );
        let text = logs.text();
        assert!(!text.contains(KEY), "{text}");
        assert!(text.contains("Anthropic POST"), "{text}");
        assert!(text.contains("(octo/tell#7) -> 401"), "{text}");
    }

    #[tokio::test]
    async fn assessment_connection_failures_are_network_errors() {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let assessor = AiAssessor::with_base_url(&format!("http://127.0.0.1:{port}"));
        let result = assessor
            .assess(AiProvider::OpenAi, &key(), &input(), "today", "English")
            .await;
        assert!(
            matches!(
                result,
                Err(AssessmentError::Api(AiKeyError::Network { .. }))
            ),
            "{result:?}"
        );
    }

    /// 実際の API で判定してもらう（キーを環境変数で渡す。費用がかかる）。
    /// `TELL_TEST_ANTHROPIC_API_KEY=... cargo test -p tell-app -- --ignored real_ai_assessment`
    #[tokio::test]
    #[ignore = "実際の AI の API を使う（費用がかかる）"]
    async fn real_ai_assessment() {
        let assessor = AiAssessor::new().unwrap();
        for (provider, name) in [
            (AiProvider::Anthropic, "TELL_TEST_ANTHROPIC_API_KEY"),
            (AiProvider::OpenAi, "TELL_TEST_OPENAI_API_KEY"),
        ] {
            if let Ok(value) = std::env::var(name) {
                let assessment = assessor
                    .assess(
                        provider,
                        &Secret::new(value),
                        &input(),
                        "2026/12/10",
                        "English",
                    )
                    .await;
                assert!(assessment.is_ok(), "{provider}: {assessment:?}");
            }
        }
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
