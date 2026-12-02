//! GitHub の API のエラーの種類と、その判定。
//!
//! Electron 版の `handleApiError` と `getPullRequests` の判定を移したもの。画面に出す文言は
//! ここでは作らず、「種類 + 値」で持つ（文言は画面の側で、言語に合わせて作る）。

use serde_json::Value;

/// GitHub の API のエラー。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitHubError {
    /// 認証エラー（HTTP 401、GraphQL の `Bad credentials` / `UNAUTHORIZED`）。トークンの見直しが要る。
    Unauthorized,
    /// レート制限（HTTP 403 で本文に `rate limit exceeded`）
    RateLimited {
        /// 制限が解ける時刻（UNIX 時間の秒。`x-ratelimit-reset` ヘッダー）。分からないときは `None`
        reset_at: Option<i64>,
    },
    /// 権限なし（レート制限以外の HTTP 403）
    PermissionDenied {
        /// GitHub の応答の `message`
        message: String,
    },
    /// 見つからない（HTTP 404）
    NotFound,
    /// GitHub のサーバーのエラー（HTTP 5xx）
    Server { status: u16 },
    /// その他
    Other(OtherError),
}

/// [`GitHubError::Other`] の中身。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OtherError {
    /// 上のどれにも当たらない HTTP のエラー
    Http {
        status: u16,
        /// GitHub の応答の `message`（本文が JSON でない・`message` が無いときは `None`）
        message: Option<String>,
    },
    /// GraphQL の `errors`（認証エラー以外）
    GraphQl {
        /// `errors` を JSON の文字列にしたもの
        errors: String,
    },
    /// 応答を読めなかった（JSON でない・形が違う）
    InvalidResponse { detail: String },
    /// 応答が届かなかった（接続できない・時間切れなど）。tell-app の API クライアントが作る
    Network { detail: String },
}

impl GitHubError {
    pub(crate) fn invalid_response(detail: impl ToString) -> Self {
        Self::Other(OtherError::InvalidResponse {
            detail: detail.to_string(),
        })
    }
}

/// HTTP の応答の状態から、エラーかどうかを判定する。
///
/// - `status`: HTTP の状態のコード
/// - `body`: 応答の本文
/// - `rate_limit_reset`: `x-ratelimit-reset` ヘッダーの値
///
/// 成功（2xx）なら `None`。
pub fn http_error(status: u16, body: &str, rate_limit_reset: Option<&str>) -> Option<GitHubError> {
    if (200..300).contains(&status) {
        return None;
    }
    let message = response_message(body);

    if status == 401 {
        return Some(GitHubError::Unauthorized);
    }
    // message の無い 403 は、その他の HTTP のエラーとして扱う（Electron 版と同じ）
    if status == 403
        && let Some(message) = &message
    {
        if message.contains("rate limit exceeded") {
            let reset_at = rate_limit_reset.and_then(|reset| reset.trim().parse::<i64>().ok());
            return Some(GitHubError::RateLimited { reset_at });
        }
        if !message.is_empty() {
            return Some(GitHubError::PermissionDenied {
                message: message.clone(),
            });
        }
    }
    if status == 404 {
        return Some(GitHubError::NotFound);
    }
    if status >= 500 {
        return Some(GitHubError::Server { status });
    }
    Some(GitHubError::Other(OtherError::Http {
        status,
        message: message.filter(|message| !message.is_empty()),
    }))
}

/// GraphQL の応答（HTTP 200）の本文から、エラーかどうかを判定する。
///
/// GitHub の GraphQL は、HTTP 200 でも認証エラーや `errors` を返すことがある。`errors` があれば、
/// `data` に値があってもエラーにする（Electron 版と同じ）。
pub fn graphql_error(response: &Value) -> Option<GitHubError> {
    if response.get("message").and_then(Value::as_str) == Some("Bad credentials") {
        return Some(GitHubError::Unauthorized);
    }
    let errors = response.get("errors").filter(|errors| !errors.is_null())?;
    let unauthorized = errors.as_array().is_some_and(|errors| {
        errors.iter().any(|error| {
            error.get("type").and_then(Value::as_str) == Some("UNAUTHORIZED")
                || error
                    .get("message")
                    .and_then(Value::as_str)
                    .is_some_and(|message| message.to_lowercase().contains("unauthorized"))
        })
    });
    if unauthorized {
        return Some(GitHubError::Unauthorized);
    }
    Some(GitHubError::Other(OtherError::GraphQl {
        errors: errors.to_string(),
    }))
}

/// 本文が JSON で `message` が文字列なら、その値。
fn response_message(body: &str) -> Option<String> {
    let value: Value = serde_json::from_str(body).ok()?;
    value.get("message")?.as_str().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn success_is_not_an_error() {
        assert_eq!(http_error(200, "{}", None), None);
        assert_eq!(http_error(204, "", None), None);
    }

    #[test]
    fn status_401_is_unauthorized() {
        let body = r#"{"message":"Bad credentials","documentation_url":"https://docs.github.com/rest","status":"401"}"#;
        assert_eq!(http_error(401, body, None), Some(GitHubError::Unauthorized));
        // 本文が JSON でなくても認証エラー
        assert_eq!(
            http_error(401, "Unauthorized", None),
            Some(GitHubError::Unauthorized)
        );
    }

    #[test]
    fn status_403_with_rate_limit_message_is_rate_limited_with_reset_time() {
        let body = r#"{"message":"API rate limit exceeded for user ID 1.","documentation_url":"https://docs.github.com/rest/overview/rate-limits-for-the-rest-api"}"#;
        assert_eq!(
            http_error(403, body, Some("1764649200")),
            Some(GitHubError::RateLimited {
                reset_at: Some(1_764_649_200)
            })
        );
    }

    #[test]
    fn rate_limit_without_valid_reset_header_has_no_reset_time() {
        let body = r#"{"message":"API rate limit exceeded"}"#;
        assert_eq!(
            http_error(403, body, None),
            Some(GitHubError::RateLimited { reset_at: None })
        );
        assert_eq!(
            http_error(403, body, Some("soon")),
            Some(GitHubError::RateLimited { reset_at: None })
        );
    }

    #[test]
    fn other_403_is_permission_denied_with_message() {
        let body = r#"{"message":"Resource not accessible by personal access token"}"#;
        assert_eq!(
            http_error(403, body, Some("1764649200")),
            Some(GitHubError::PermissionDenied {
                message: "Resource not accessible by personal access token".to_owned()
            })
        );
    }

    #[test]
    fn status_403_without_message_is_other_http_error() {
        assert_eq!(
            http_error(403, "<html>Forbidden</html>", None),
            Some(GitHubError::Other(OtherError::Http {
                status: 403,
                message: None
            }))
        );
        assert_eq!(
            http_error(403, r#"{"message":""}"#, None),
            Some(GitHubError::Other(OtherError::Http {
                status: 403,
                message: None
            }))
        );
    }

    #[test]
    fn status_404_is_not_found() {
        assert_eq!(
            http_error(404, r#"{"message":"Not Found"}"#, None),
            Some(GitHubError::NotFound)
        );
    }

    #[test]
    fn status_5xx_is_server_error() {
        assert_eq!(
            http_error(500, "", None),
            Some(GitHubError::Server { status: 500 })
        );
        assert_eq!(
            http_error(503, r#"{"message":"Service Unavailable"}"#, None),
            Some(GitHubError::Server { status: 503 })
        );
    }

    #[test]
    fn other_status_keeps_status_and_message() {
        assert_eq!(
            http_error(422, r#"{"message":"Validation Failed"}"#, None),
            Some(GitHubError::Other(OtherError::Http {
                status: 422,
                message: Some("Validation Failed".to_owned())
            }))
        );
        assert_eq!(
            http_error(400, "not json", None),
            Some(GitHubError::Other(OtherError::Http {
                status: 400,
                message: None
            }))
        );
    }

    #[test]
    fn graphql_bad_credentials_is_unauthorized() {
        let response = json!({
            "message": "Bad credentials",
            "documentation_url": "https://docs.github.com/graphql"
        });
        assert_eq!(graphql_error(&response), Some(GitHubError::Unauthorized));
    }

    #[test]
    fn graphql_unauthorized_type_or_message_is_unauthorized() {
        let by_type = json!({ "errors": [{ "type": "UNAUTHORIZED", "message": "x" }] });
        assert_eq!(graphql_error(&by_type), Some(GitHubError::Unauthorized));
        let by_message = json!({
            "data": null,
            "errors": [
                { "type": "NOT_FOUND", "message": "missing" },
                { "message": "Request is Unauthorized" }
            ]
        });
        assert_eq!(graphql_error(&by_message), Some(GitHubError::Unauthorized));
    }

    #[test]
    fn other_graphql_errors_keep_the_errors() {
        let response = json!({
            "data": { "repo_0": null },
            "errors": [{
                "type": "NOT_FOUND",
                "path": ["repo_0"],
                "message": "Could not resolve to a Repository with the name 'example-org/missing'."
            }]
        });
        let Some(GitHubError::Other(OtherError::GraphQl { errors })) = graphql_error(&response)
        else {
            panic!("GraphQl のエラーになるはず");
        };
        let errors: Value = serde_json::from_str(&errors).unwrap();
        assert_eq!(errors, response["errors"]);
    }

    #[test]
    fn graphql_errors_even_if_empty_is_an_error() {
        // Electron 版は `if (data.errors)` で判定しているので、空の配列でもエラーになる
        let response = json!({ "data": {}, "errors": [] });
        assert_eq!(
            graphql_error(&response),
            Some(GitHubError::Other(OtherError::GraphQl {
                errors: "[]".to_owned()
            }))
        );
    }

    #[test]
    fn graphql_without_errors_is_not_an_error() {
        assert_eq!(graphql_error(&json!({ "data": {} })), None);
        assert_eq!(graphql_error(&json!({ "data": {}, "errors": null })), None);
        // Bad credentials 以外の message は見ない
        assert_eq!(
            graphql_error(&json!({ "message": "other", "data": {} })),
            None
        );
    }
}
