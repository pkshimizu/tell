//! GitHub の API クライアント（reqwest + rustls）。
//!
//! Electron 版の `GitHubApiRepository`（`src/main/repositories/github/api-repository.ts`）を移したもの。
//! URL・クエリ・エラーの判定・応答の変換は `tell_core::github` のものを使い、ここでは通信とログだけを
//! 行う。通信は tokio の上で動かす（画面とのつなぎ込みは #217）。
//!
//! ログ（Electron 版の `logGitHubApiRequest` と同じ）:
//! - 4xx・5xx（403 のレート制限を含む）、通信の失敗、応答を読めないとき: error
//! - レート制限の残りが 10% 未満: warn
//! - それ以外: debug
//!
//! PAT は `Authorization` ヘッダーにだけ入れ、ログには出さない（ヘッダーは sensitive にして、reqwest の
//! `Debug` でも伏せる）。

use std::fmt::{self, Write as _};
use std::time::Duration;

use chrono::{DateTime, SecondsFormat, Utc};
use reqwest::Method;
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue};
use serde_json::Value;
use tell_core::github::query::{RepositoryRef, pull_requests_query};
use tell_core::github::rest::{self, API_BASE_URL, API_VERSION};
use tell_core::github::{
    Account, GitHubError, OtherError, Owner, PullRequest, PullRequestState, Repository, error,
    response,
};

use crate::credentials::Secret;

/// API のログの target（Electron 版の `github-api` のスコープに当たる）。
pub const LOG_TARGET: &str = "github_api";

/// PAT の有効期限が入る、GraphQL の応答のヘッダー。
pub const TOKEN_EXPIRATION_HEADER: &str = "github-authentication-token-expiration";

/// 1 回の問い合わせの時間切れ。
const TIMEOUT: Duration = Duration::from_secs(30);

/// PAT の有効期限を取るための GraphQL のクエリ（Electron 版と同じ）。
const VIEWER_QUERY: &str = "
        query {
          viewer {
            login
          }
        }
      ";

/// GitHub の API クライアント。`Clone` しても接続のプールを共有する。
#[derive(Debug, Clone)]
pub struct GitHubClient {
    http: reqwest::Client,
    base_url: String,
}

/// アカウントごとの、PR を取るリポジトリ（[`GitHubClient::get_pull_requests_by_account`]）。
#[derive(Debug, Clone)]
pub struct AccountPullRequestsRequest {
    pub account_id: String,
    pub token: Secret,
    pub repositories: Vec<RepositoryRef>,
}

/// アカウントごとの、PR を取った結果。
#[derive(Debug, Clone)]
pub struct AccountPullRequests {
    pub account_id: String,
    pub result: Result<Vec<PullRequest>, GitHubError>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ApiKind {
    Rest,
    GraphQl,
}

impl fmt::Display for ApiKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Rest => "REST",
            Self::GraphQl => "GraphQL",
        })
    }
}

/// 受け取った応答。
struct Reply {
    status: u16,
    headers: HeaderMap,
    body: String,
}

impl Reply {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|value| value.to_str().ok())
    }
}

impl GitHubClient {
    /// `https://api.github.com` に問い合わせるクライアント。
    pub fn new() -> Result<Self, GitHubError> {
        Self::build(API_BASE_URL, true)
    }

    /// 問い合わせ先を替えたクライアント（テスト用）。プロキシは使わない。
    #[cfg(test)]
    fn with_base_url(base_url: &str) -> Self {
        Self::build(base_url, false).unwrap()
    }

    fn build(base_url: &str, use_proxy: bool) -> Result<Self, GitHubError> {
        let mut headers = HeaderMap::new();
        headers.insert(
            ACCEPT,
            HeaderValue::from_static("application/vnd.github+json"),
        );
        let mut builder = reqwest::Client::builder()
            // GitHub の API は User-Agent の無い問い合わせを断る
            .user_agent(concat!("tell/", env!("CARGO_PKG_VERSION")))
            .default_headers(headers)
            .timeout(TIMEOUT);
        if !use_proxy {
            builder = builder.no_proxy();
        }
        let http = builder.build().map_err(|error| network_error(&error))?;
        Ok(Self {
            http,
            base_url: base_url.trim_end_matches('/').to_owned(),
        })
    }

    /// トークンの持ち主のアカウント（`GET /user`）。
    pub async fn get_account(&self, token: &Secret) -> Result<Account, GitHubError> {
        self.rest_get(rest::user_url(), token, rest::parse_account)
            .await
    }

    /// PAT の有効期限（ISO 8601。例: `2027-01-01T00:00:00.000Z`）。
    ///
    /// GraphQL の応答のヘッダー `github-authentication-token-expiration` から取る。無ければ本文の
    /// `expires_at` を見る。期限の無い PAT や、取れなかったときは `None`（Electron 版と同じく、失敗に
    /// しない）。
    pub async fn get_token_expiration(&self, token: &Secret) -> Option<String> {
        let body = graphql_body(VIEWER_QUERY);
        let reply = match self
            .send(ApiKind::GraphQl, rest::graphql_url(), token, Some(body))
            .await
        {
            Ok(reply) => reply,
            Err(error) => {
                tracing::warn!(target: LOG_TARGET, "Failed to fetch token expiration: {error:?}");
                return None;
            }
        };
        if let Some(header) = reply.header(TOKEN_EXPIRATION_HEADER) {
            let expiration = parse_token_expiration(header);
            if expiration.is_none() {
                tracing::warn!(target: LOG_TARGET, "Unknown token expiration format: {header}");
            }
            return expiration;
        }
        serde_json::from_str::<Value>(&reply.body)
            .ok()
            .and_then(|body| body.get("expires_at")?.as_str().map(str::to_owned))
            .and_then(|expires_at| parse_token_expiration(&expires_at))
    }

    /// 所属する組織（`GET /user/orgs`）。
    pub async fn get_owners(&self, token: &Secret) -> Result<Vec<Owner>, GitHubError> {
        self.rest_get(rest::user_orgs_url(), token, rest::parse_owners)
            .await
    }

    /// 自分が持つリポジトリ（`GET /user/repos`）。
    pub async fn get_user_repositories(
        &self,
        token: &Secret,
    ) -> Result<Vec<Repository>, GitHubError> {
        self.rest_get(rest::user_repos_url(), token, rest::parse_repositories)
            .await
    }

    /// 組織のリポジトリ（`GET /orgs/{org}/repos`）。
    pub async fn get_repositories(
        &self,
        token: &Secret,
        owner_login: &str,
    ) -> Result<Vec<Repository>, GitHubError> {
        self.rest_get(
            rest::org_repos_url(owner_login),
            token,
            rest::parse_repositories,
        )
        .await
    }

    /// 複数のリポジトリの PR を、GraphQL の 1 回の問い合わせで取る。リポジトリが無ければ問い合わせない。
    pub async fn get_pull_requests(
        &self,
        token: &Secret,
        repositories: &[RepositoryRef],
        state: PullRequestState,
    ) -> Result<Vec<PullRequest>, GitHubError> {
        let Some(query) = pull_requests_query(repositories, state) else {
            return Ok(Vec::new());
        };
        let url = rest::graphql_url();
        let reply = self
            .send(
                ApiKind::GraphQl,
                url.clone(),
                token,
                Some(graphql_body(&query)),
            )
            .await?;
        let result =
            match error::http_error(reply.status, &reply.body, reply.header("x-ratelimit-reset")) {
                Some(error) => Err(error),
                None => response::parse_pull_requests(&reply.body),
            };
        if let Err(error) = &result {
            log_failure(ApiKind::GraphQl, &Method::POST, &url, error);
        }
        result
    }

    /// アカウントごとに、並行して PR を取る。結果は `requests` の順に返す。1 つのアカウントの失敗は
    /// ほかのアカウントに影響しない。
    pub async fn get_pull_requests_by_account(
        &self,
        requests: &[AccountPullRequestsRequest],
        state: PullRequestState,
    ) -> Vec<AccountPullRequests> {
        futures_util::future::join_all(requests.iter().map(|request| async move {
            AccountPullRequests {
                account_id: request.account_id.clone(),
                result: self
                    .get_pull_requests(&request.token, &request.repositories, state)
                    .await,
            }
        }))
        .await
    }

    async fn rest_get<T>(
        &self,
        url: String,
        token: &Secret,
        parse: fn(&str) -> Result<T, GitHubError>,
    ) -> Result<T, GitHubError> {
        let reply = self.send(ApiKind::Rest, url.clone(), token, None).await?;
        let result =
            match error::http_error(reply.status, &reply.body, reply.header("x-ratelimit-reset")) {
                Some(error) => Err(error),
                None => parse(&reply.body),
            };
        if let Err(error) = &result {
            log_failure(ApiKind::Rest, &Method::GET, &url, error);
        }
        result
    }

    /// 問い合わせて、応答をログに記録する。`url` は `tell_core::github::rest` が作った URL。
    async fn send(
        &self,
        kind: ApiKind,
        url: String,
        token: &Secret,
        body: Option<String>,
    ) -> Result<Reply, GitHubError> {
        let url = self.endpoint(&url);
        let method = if body.is_some() {
            Method::POST
        } else {
            Method::GET
        };
        let mut request = self
            .http
            .request(method.clone(), &url)
            .header(AUTHORIZATION, authorization(token)?);
        match kind {
            ApiKind::Rest => request = request.header("X-GitHub-Api-Version", API_VERSION),
            ApiKind::GraphQl => request = request.header(CONTENT_TYPE, "application/json"),
        }
        if let Some(body) = body {
            request = request.body(body);
        }

        let response = match request.send().await {
            Ok(response) => response,
            Err(error) => {
                let error = network_error(&error);
                log_failure(kind, &method, &url, &error);
                return Err(error);
            }
        };
        let status = response.status().as_u16();
        let headers = response.headers().clone();
        log_response(
            kind,
            &method,
            &url,
            status,
            &RateLimit::from_headers(&headers),
        );
        let body = match response.text().await {
            Ok(body) => body,
            Err(error) => {
                let error = network_error(&error);
                log_failure(kind, &method, &url, &error);
                return Err(error);
            }
        };
        Ok(Reply {
            status,
            headers,
            body,
        })
    }

    fn endpoint(&self, url: &str) -> String {
        match url.strip_prefix(API_BASE_URL) {
            Some(path) => format!("{}{path}", self.base_url),
            None => url.to_owned(),
        }
    }
}

/// `Authorization` ヘッダーの値。ログや `Debug` に出ないよう sensitive にする。
fn authorization(token: &Secret) -> Result<HeaderValue, GitHubError> {
    let mut value = HeaderValue::from_str(&format!("Bearer {}", token.expose()))
        // ヘッダーに入れられない文字を含む PAT は、GitHub でも通らない
        .map_err(|_| GitHubError::Unauthorized)?;
    value.set_sensitive(true);
    Ok(value)
}

fn graphql_body(query: &str) -> String {
    serde_json::json!({ "query": query }).to_string()
}

fn network_error(error: &reqwest::Error) -> GitHubError {
    let mut detail = error.to_string();
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        let _ = write!(detail, ": {cause}");
        source = cause.source();
    }
    GitHubError::Other(OtherError::Network { detail })
}

/// `github-authentication-token-expiration` の値を ISO 8601（UTC、ミリ秒まで）にする。
///
/// GitHub は `2027-01-01 00:00:00 UTC` や `2027-01-01 09:00:00 +0900` の形で返す。RFC 3339 の形
/// （本文の `expires_at`）も読む。読めなければ `None`。
pub fn parse_token_expiration(value: &str) -> Option<String> {
    let value = value.trim();
    let parsed = value
        .strip_suffix(" UTC")
        .map(|local| format!("{local} +0000"))
        .and_then(|value| DateTime::parse_from_str(&value, "%Y-%m-%d %H:%M:%S %z").ok())
        .or_else(|| DateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S %z").ok())
        .or_else(|| DateTime::parse_from_rfc3339(value).ok())?;
    Some(
        parsed
            .with_timezone(&Utc)
            .to_rfc3339_opts(SecondsFormat::Millis, true),
    )
}

/// 応答のヘッダーのレート制限。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RateLimit {
    pub remaining: Option<u64>,
    pub limit: Option<u64>,
    /// 制限が戻る時刻（UNIX 時間の秒）
    pub reset: Option<i64>,
}

impl RateLimit {
    fn from_headers(headers: &HeaderMap) -> Self {
        fn number<T: std::str::FromStr>(headers: &HeaderMap, name: &str) -> Option<T> {
            headers.get(name)?.to_str().ok()?.trim().parse().ok()
        }
        Self {
            remaining: number(headers, "x-ratelimit-remaining"),
            limit: number(headers, "x-ratelimit-limit"),
            reset: number(headers, "x-ratelimit-reset"),
        }
    }

    /// 残りの割合（%）。分からないときは `None`。
    pub fn remaining_percent(&self) -> Option<f64> {
        match (self.remaining, self.limit) {
            #[allow(clippy::cast_precision_loss)]
            (Some(remaining), Some(limit)) if limit > 0 => {
                Some(remaining as f64 / limit as f64 * 100.0)
            }
            _ => None,
        }
    }

    fn describe(&self) -> String {
        let mut parts = Vec::new();
        if let (Some(remaining), Some(limit)) = (self.remaining, self.limit) {
            parts.push(format!("remaining={remaining}/{limit}"));
        }
        if let Some(reset) = self
            .reset
            .and_then(|reset| DateTime::from_timestamp(reset, 0))
        {
            parts.push(format!(
                "reset={}",
                reset.to_rfc3339_opts(SecondsFormat::Secs, true)
            ));
        }
        if parts.is_empty() {
            String::new()
        } else {
            format!(" [{}]", parts.join(", "))
        }
    }
}

/// API のログの重さ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiLogLevel {
    Debug,
    Warn,
    Error,
}

/// 応答をどの重さでログに出すか（Electron 版の `logGitHubApiRequest` と同じ）。
pub fn api_log_level(status: u16, rate_limit: &RateLimit) -> ApiLogLevel {
    if status >= 400 {
        ApiLogLevel::Error
    } else if rate_limit
        .remaining_percent()
        .is_some_and(|percent| percent < 10.0)
    {
        ApiLogLevel::Warn
    } else {
        ApiLogLevel::Debug
    }
}

fn log_response(kind: ApiKind, method: &Method, url: &str, status: u16, rate_limit: &RateLimit) {
    let message = format!("{kind} {method} {url} -> {status}{}", rate_limit.describe());
    match api_log_level(status, rate_limit) {
        ApiLogLevel::Error if status == 403 && rate_limit.remaining == Some(0) => {
            tracing::error!(target: LOG_TARGET, "Rate limit exceeded: {message}");
        }
        ApiLogLevel::Error => tracing::error!(target: LOG_TARGET, "{message}"),
        ApiLogLevel::Warn => {
            let percent = rate_limit.remaining_percent().unwrap_or_default();
            tracing::warn!(
                target: LOG_TARGET,
                "Rate limit warning ({percent:.1}% remaining): {message}"
            );
        }
        ApiLogLevel::Debug => tracing::debug!(target: LOG_TARGET, "{message}"),
    }
}

fn log_failure(kind: ApiKind, method: &Method, url: &str, error: &GitHubError) {
    tracing::error!(target: LOG_TARGET, "{kind} {method} {url} failed: {error:?}");
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::sync::{Arc, Barrier, Mutex};

    use tracing_subscriber::layer::SubscriberExt;

    use super::*;
    use crate::test_server::{Response, TestServer};

    const TOKEN: &str = "ghp_test_token_never_logged";

    fn token() -> Secret {
        Secret::new(TOKEN)
    }

    fn testdata(name: &str) -> String {
        std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../tell-core/testdata/github")
                .join(name),
        )
        .unwrap()
    }

    /// ログを集める。
    ///
    /// `set_default` で範囲を決めた subscriber は、並行して動くほかのテストに callsite の可否の
    /// キャッシュを書き換えられて、ログを取りこぼすことがある。そこで、すべてを出す subscriber を
    /// テストの全体に 1 つ置き、書き込みはスレッドごとの入れ物に振り分ける（`#[tokio::test]` は
    /// 1 つのスレッドで動く）。
    #[derive(Clone, Default)]
    struct Logs(Arc<Mutex<Vec<u8>>>);

    thread_local! {
        static CAPTURE: std::cell::RefCell<Option<Logs>> = const { std::cell::RefCell::new(None) };
    }

    struct ThreadWriter;

    impl io::Write for ThreadWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            CAPTURE.with(|capture| {
                if let Some(logs) = capture.borrow().as_ref() {
                    logs.0.lock().unwrap().extend_from_slice(buf);
                }
            });
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Logs {
        fn text(&self) -> String {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
        }

        /// このスレッドのログを集め始める。
        fn capture(&self) {
            static GLOBAL: std::sync::Once = std::sync::Once::new();
            GLOBAL.call_once(|| {
                let subscriber = tracing_subscriber::registry().with(
                    tracing_subscriber::fmt::layer()
                        .with_ansi(false)
                        .with_writer(|| ThreadWriter),
                );
                let _ = tracing::subscriber::set_global_default(subscriber);
            });
            CAPTURE.with(|capture| *capture.borrow_mut() = Some(self.clone()));
        }
    }

    #[tokio::test]
    async fn gets_the_account_with_the_token_and_headers() {
        let server = TestServer::start(|_| Response::new(200, testdata("user.json")));
        let client = GitHubClient::with_base_url(&server.url);
        let account = client.get_account(&token()).await.unwrap();
        let expected: Account = serde_json::from_str(&testdata("user.expected.json")).unwrap();
        assert_eq!(account, expected);

        let request = &server.requests()[0];
        assert_eq!(request.method, "GET");
        assert_eq!(request.path, "/user");
        assert_eq!(
            request.header("authorization"),
            Some(format!("Bearer {TOKEN}").as_str())
        );
        assert_eq!(
            request.header("accept"),
            Some("application/vnd.github+json")
        );
        assert_eq!(request.header("x-github-api-version"), Some(API_VERSION));
        assert!(request.header("user-agent").unwrap().starts_with("tell/"));
    }

    #[tokio::test]
    async fn gets_owners_and_repositories_from_the_rest_urls() {
        let server = TestServer::start(|request| {
            let body = match request.path.as_str() {
                "/user/orgs?per_page=100" => testdata("user_orgs.json"),
                "/user/repos?affiliation=owner&per_page=100" => testdata("user_repos.json"),
                "/orgs/octo-org/repos?per_page=100" => testdata("org_repos.json"),
                _ => return Response::new(404, r#"{"message":"Not Found"}"#),
            };
            Response::new(200, body)
        });
        let client = GitHubClient::with_base_url(&server.url);
        let owners = client.get_owners(&token()).await.unwrap();
        let expected: Vec<Owner> =
            serde_json::from_str(&testdata("user_orgs.expected.json")).unwrap();
        assert_eq!(owners, expected);
        let repositories = client.get_user_repositories(&token()).await.unwrap();
        let expected: Vec<Repository> =
            serde_json::from_str(&testdata("user_repos.expected.json")).unwrap();
        assert_eq!(repositories, expected);
        let repositories = client.get_repositories(&token(), "octo-org").await.unwrap();
        let expected: Vec<Repository> =
            serde_json::from_str(&testdata("org_repos.expected.json")).unwrap();
        assert_eq!(repositories, expected);
    }

    #[tokio::test]
    async fn gets_pull_requests_with_the_graphql_query() {
        let server = TestServer::start(|_| Response::new(200, testdata("pull_requests.json")));
        let client = GitHubClient::with_base_url(&server.url);
        let repositories = [
            RepositoryRef::new("octo-org", "alpha"),
            RepositoryRef::new("octocat", "hello-world"),
        ];
        let pull_requests = client
            .get_pull_requests(&token(), &repositories, PullRequestState::Open)
            .await
            .unwrap();
        let expected: Vec<PullRequest> =
            serde_json::from_str(&testdata("pull_requests.expected.json")).unwrap();
        assert_eq!(pull_requests, expected);

        let request = &server.requests()[0];
        assert_eq!(request.method, "POST");
        assert_eq!(request.path, "/graphql");
        assert_eq!(request.header("content-type"), Some("application/json"));
        let body: Value = serde_json::from_str(&request.body).unwrap();
        assert_eq!(
            body["query"].as_str().unwrap(),
            pull_requests_query(&repositories, PullRequestState::Open).unwrap()
        );
    }

    #[tokio::test]
    async fn does_not_ask_for_pull_requests_without_repositories() {
        let server = TestServer::start(|_| Response::new(500, ""));
        let client = GitHubClient::with_base_url(&server.url);
        let pull_requests = client
            .get_pull_requests(&token(), &[], PullRequestState::Open)
            .await
            .unwrap();
        assert!(pull_requests.is_empty());
        assert!(server.requests().is_empty());
    }

    #[tokio::test]
    async fn http_errors_are_classified_by_tell_core() {
        let server = TestServer::start(|request| match request.path.as_str() {
            "/user" => Response::new(401, r#"{"message":"Bad credentials"}"#),
            "/user/orgs?per_page=100" => {
                Response::new(403, r#"{"message":"API rate limit exceeded for user"}"#)
                    .header("x-ratelimit-remaining", "0")
                    .header("x-ratelimit-limit", "5000")
                    .header("x-ratelimit-reset", "1764649200")
            }
            "/graphql" => Response::new(502, "Bad Gateway"),
            _ => Response::new(404, r#"{"message":"Not Found"}"#),
        });
        let client = GitHubClient::with_base_url(&server.url);
        assert_eq!(
            client.get_account(&token()).await,
            Err(GitHubError::Unauthorized)
        );
        assert_eq!(
            client.get_owners(&token()).await,
            Err(GitHubError::RateLimited {
                reset_at: Some(1_764_649_200)
            })
        );
        assert_eq!(
            client.get_repositories(&token(), "missing").await,
            Err(GitHubError::NotFound)
        );
        assert_eq!(
            client
                .get_pull_requests(
                    &token(),
                    &[RepositoryRef::new("o", "r")],
                    PullRequestState::Open
                )
                .await,
            Err(GitHubError::Server { status: 502 })
        );
    }

    #[tokio::test]
    async fn graphql_errors_in_a_200_response_are_errors() {
        let server = TestServer::start(|_| {
            Response::new(
                200,
                r#"{"data":null,"errors":[{"type":"UNAUTHORIZED","message":"x"}]}"#,
            )
        });
        let client = GitHubClient::with_base_url(&server.url);
        let result = client
            .get_pull_requests(
                &token(),
                &[RepositoryRef::new("o", "r")],
                PullRequestState::Open,
            )
            .await;
        assert_eq!(result, Err(GitHubError::Unauthorized));
    }

    #[tokio::test]
    async fn unreadable_bodies_are_invalid_responses() {
        let server = TestServer::start(|_| Response::new(200, "<html></html>"));
        let client = GitHubClient::with_base_url(&server.url);
        assert!(matches!(
            client.get_account(&token()).await,
            Err(GitHubError::Other(OtherError::InvalidResponse { .. }))
        ));
    }

    #[tokio::test]
    async fn connection_failures_are_network_errors() {
        // 使っていないポート（開いてすぐ閉じる）
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let client = GitHubClient::with_base_url(&format!("http://127.0.0.1:{port}"));
        assert!(matches!(
            client.get_account(&token()).await,
            Err(GitHubError::Other(OtherError::Network { .. }))
        ));
        // 有効期限は失敗にせず、無しにする
        assert_eq!(client.get_token_expiration(&token()).await, None);
    }

    #[tokio::test]
    async fn token_with_invalid_characters_is_unauthorized() {
        let server = TestServer::start(|_| Response::new(200, "{}"));
        let client = GitHubClient::with_base_url(&server.url);
        assert_eq!(
            client.get_account(&Secret::new("ghp\nbroken")).await,
            Err(GitHubError::Unauthorized)
        );
        assert!(server.requests().is_empty());
    }

    #[tokio::test]
    async fn token_expiration_comes_from_the_graphql_header() {
        let server = TestServer::start(|_| {
            Response::new(200, r#"{"data":{"viewer":{"login":"alice"}}}"#)
                .header(TOKEN_EXPIRATION_HEADER, "2027-01-01 09:00:00 +0900")
        });
        let client = GitHubClient::with_base_url(&server.url);
        assert_eq!(
            client.get_token_expiration(&token()).await.as_deref(),
            Some("2027-01-01T00:00:00.000Z")
        );
        let request = &server.requests()[0];
        assert_eq!(request.method, "POST");
        assert_eq!(request.path, "/graphql");
        let body: Value = serde_json::from_str(&request.body).unwrap();
        assert!(body["query"].as_str().unwrap().contains("viewer"));
    }

    #[tokio::test]
    async fn token_expiration_falls_back_to_the_body_or_none() {
        let server = TestServer::start(|request| match request.header("authorization") {
            Some("Bearer with-body") => {
                Response::new(200, r#"{"expires_at":"2027-02-03T04:05:06Z"}"#)
            }
            Some("Bearer broken-header") => {
                Response::new(200, "{}").header(TOKEN_EXPIRATION_HEADER, "someday")
            }
            _ => Response::new(200, r#"{"data":{"viewer":{"login":"alice"}}}"#),
        });
        let client = GitHubClient::with_base_url(&server.url);
        assert_eq!(
            client
                .get_token_expiration(&Secret::new("with-body"))
                .await
                .as_deref(),
            Some("2027-02-03T04:05:06.000Z")
        );
        assert_eq!(
            client
                .get_token_expiration(&Secret::new("broken-header"))
                .await,
            None
        );
        assert_eq!(
            client.get_token_expiration(&Secret::new("no-expiry")).await,
            None
        );
    }

    #[tokio::test]
    async fn gets_pull_requests_of_accounts_in_parallel() {
        // 2 つの問い合わせが同時に届くまで、どちらにも応えない（順に問い合わせると時間切れになる）
        let barrier = Arc::new(Barrier::new(2));
        let server = TestServer::start(move |request| {
            barrier.wait();
            match request.header("authorization") {
                Some("Bearer alice") => Response::new(200, testdata("pull_requests.json")),
                _ => Response::new(401, r#"{"message":"Bad credentials"}"#),
            }
        });
        let client = GitHubClient::with_base_url(&server.url);
        let requests = [
            AccountPullRequestsRequest {
                account_id: "id-alice".into(),
                token: Secret::new("alice"),
                repositories: vec![RepositoryRef::new("octo-org", "alpha")],
            },
            AccountPullRequestsRequest {
                account_id: "id-bob".into(),
                token: Secret::new("bob"),
                repositories: vec![RepositoryRef::new("bob", "dotfiles")],
            },
        ];
        let results = tokio::time::timeout(
            Duration::from_secs(10),
            client.get_pull_requests_by_account(&requests, PullRequestState::Open),
        )
        .await
        .expect("アカウントごとに並行して問い合わせるはず");
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].account_id, "id-alice");
        assert_eq!(results[0].result.as_ref().unwrap().len(), 8);
        // 1 つのアカウントの失敗は、ほかのアカウントに影響しない
        assert_eq!(results[1].account_id, "id-bob");
        assert_eq!(results[1].result, Err(GitHubError::Unauthorized));
    }

    #[tokio::test]
    async fn logs_requests_without_the_token() {
        let server = TestServer::start(|request| match request.path.as_str() {
            "/user" => Response::new(200, testdata("user.json"))
                .header("x-ratelimit-remaining", "4999")
                .header("x-ratelimit-limit", "5000"),
            "/user/orgs?per_page=100" => Response::new(200, "[]")
                .header("x-ratelimit-remaining", "10")
                .header("x-ratelimit-limit", "5000"),
            _ => Response::new(403, r#"{"message":"Resource not accessible"}"#),
        });
        let client = GitHubClient::with_base_url(&server.url);
        let logs = Logs::default();
        logs.capture();

        client.get_account(&token()).await.unwrap();
        client.get_owners(&token()).await.unwrap();
        let _ = client.get_user_repositories(&token()).await;

        let text = logs.text();
        assert!(!text.contains(TOKEN), "{text}");
        let line = |needle: &str| {
            text.lines()
                .find(|line| line.contains(needle))
                .unwrap_or_else(|| panic!("{needle} が無い: {text}"))
                .to_owned()
        };
        let user = line("GET http://127.0.0.1");
        assert!(user.contains("DEBUG"), "{user}");
        assert!(user.contains("REST GET"), "{user}");
        assert!(user.contains("-> 200 [remaining=4999/5000]"), "{user}");
        let orgs = line("/user/orgs");
        assert!(orgs.contains("WARN"), "{orgs}");
        assert!(
            orgs.contains("Rate limit warning (0.2% remaining)"),
            "{orgs}"
        );
        let repos = line("/user/repos?affiliation=owner&per_page=100 -> 403");
        assert!(repos.contains("ERROR"), "{repos}");
    }

    #[test]
    fn log_level_follows_status_and_rate_limit() {
        let plenty = RateLimit {
            remaining: Some(4999),
            limit: Some(5000),
            reset: None,
        };
        let low = RateLimit {
            remaining: Some(499),
            limit: Some(5000),
            reset: None,
        };
        let exactly_ten_percent = RateLimit {
            remaining: Some(500),
            limit: Some(5000),
            reset: None,
        };
        assert_eq!(api_log_level(200, &plenty), ApiLogLevel::Debug);
        assert_eq!(
            api_log_level(200, &RateLimit::default()),
            ApiLogLevel::Debug
        );
        assert_eq!(api_log_level(200, &exactly_ten_percent), ApiLogLevel::Debug);
        assert_eq!(api_log_level(200, &low), ApiLogLevel::Warn);
        assert_eq!(api_log_level(403, &plenty), ApiLogLevel::Error);
        assert_eq!(api_log_level(404, &low), ApiLogLevel::Error);
        assert_eq!(
            api_log_level(500, &RateLimit::default()),
            ApiLogLevel::Error
        );
    }

    #[test]
    fn rate_limit_percent_needs_both_values() {
        let percent = |remaining, limit| {
            RateLimit {
                remaining,
                limit,
                reset: None,
            }
            .remaining_percent()
        };
        assert_eq!(percent(Some(50), Some(100)), Some(50.0));
        assert_eq!(percent(Some(0), Some(100)), Some(0.0));
        assert_eq!(percent(Some(1), Some(0)), None);
        assert_eq!(percent(None, Some(100)), None);
        assert_eq!(percent(Some(1), None), None);
    }

    #[test]
    fn rate_limit_reads_headers() {
        let mut headers = HeaderMap::new();
        headers.insert("x-ratelimit-remaining", HeaderValue::from_static("12"));
        headers.insert("x-ratelimit-limit", HeaderValue::from_static("5000"));
        headers.insert("x-ratelimit-reset", HeaderValue::from_static("1764649200"));
        let rate_limit = RateLimit::from_headers(&headers);
        assert_eq!(
            rate_limit,
            RateLimit {
                remaining: Some(12),
                limit: Some(5000),
                reset: Some(1_764_649_200)
            }
        );
        assert_eq!(
            rate_limit.describe(),
            " [remaining=12/5000, reset=2025-12-02T04:20:00Z]"
        );
        headers.insert("x-ratelimit-remaining", HeaderValue::from_static("many"));
        assert_eq!(RateLimit::from_headers(&headers).remaining, None);
        assert_eq!(RateLimit::default().describe(), "");
    }

    #[test]
    fn parses_token_expiration_formats() {
        for (value, expected) in [
            ("2027-01-01 00:00:00 UTC", Some("2027-01-01T00:00:00.000Z")),
            (
                "2027-01-01 09:00:00 +0900",
                Some("2027-01-01T00:00:00.000Z"),
            ),
            (
                "2026-12-31 16:00:00 -0800",
                Some("2027-01-01T00:00:00.000Z"),
            ),
            (
                " 2027-01-01 00:00:00 UTC\n",
                Some("2027-01-01T00:00:00.000Z"),
            ),
            ("2027-01-01T00:00:00Z", Some("2027-01-01T00:00:00.000Z")),
            (
                "2027-01-01T09:00:00.5+09:00",
                Some("2027-01-01T00:00:00.500Z"),
            ),
            ("", None),
            ("someday", None),
            ("2027-13-01 00:00:00 UTC", None),
        ] {
            assert_eq!(
                parse_token_expiration(value).as_deref(),
                expected,
                "{value:?}"
            );
        }
    }

    #[test]
    fn only_github_api_urls_are_redirected_to_the_base_url() {
        let client = GitHubClient::with_base_url("http://127.0.0.1:1/");
        assert_eq!(
            client.endpoint(&rest::user_url()),
            "http://127.0.0.1:1/user"
        );
        assert_eq!(
            client.endpoint("https://example.com/x"),
            "https://example.com/x"
        );
        let real = GitHubClient::new().unwrap();
        assert_eq!(
            real.endpoint(&rest::user_url()),
            "https://api.github.com/user"
        );
    }

    /// 実際の PAT で GitHub に問い合わせる。`TELL_TEST_GITHUB_TOKEN` に PAT を入れて
    /// `cargo test -p tell-app -- --ignored real_github` で動かす。
    #[tokio::test]
    #[ignore = "実際の PAT と通信が要る"]
    async fn real_github() {
        let token = Secret::new(
            std::env::var("TELL_TEST_GITHUB_TOKEN").expect("TELL_TEST_GITHUB_TOKEN を設定する"),
        );
        let client = GitHubClient::new().unwrap();
        let account = client.get_account(&token).await.unwrap();
        println!("account: {} ({:?})", account.login, account.name);
        println!(
            "expiration: {:?}",
            client.get_token_expiration(&token).await
        );
        let owners = client.get_owners(&token).await.unwrap();
        println!("owners: {}", owners.len());
        let repositories = client.get_user_repositories(&token).await.unwrap();
        println!("user repositories: {}", repositories.len());
        if let Some(owner) = owners.first() {
            let repositories = client.get_repositories(&token, &owner.login).await.unwrap();
            println!("{} repositories: {}", owner.login, repositories.len());
        }
        let targets: Vec<_> = repositories
            .iter()
            .take(3)
            .map(|repository| RepositoryRef::new(&account.login, &repository.name))
            .collect();
        let pull_requests = client
            .get_pull_requests(&token, &targets, PullRequestState::Open)
            .await
            .unwrap();
        println!("pull requests: {}", pull_requests.len());
    }
}
