//! 複数アカウントの PR の取得の結果のまとめ（Electron 版の `GitHubService.getPullRequests`）。

use crate::github::{GitHubError, PullRequest};

/// 認証エラーになったアカウント。トークンの見直しが要る。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthFailed<K> {
    /// 認証エラーになったアカウント（入力の順）
    pub accounts: Vec<K>,
}

/// アカウントごとの取得の結果をまとめる。
///
/// - 認証エラー（[`GitHubError::Unauthorized`]）のアカウントは、すべて集めてから [`AuthFailed`] で返す
///   （ほかのアカウントの PR は返さない。Electron 版と同じ）
/// - それ以外のエラーは、そのアカウントの PR を空にして続ける
/// - PR は、アカウントの順、アカウントの中では取得した順に並べる
///
/// `K` はアカウントを表す値（tell-app のアカウントの ID など）。
pub fn merge_account_results<K>(
    results: impl IntoIterator<Item = (K, Result<Vec<PullRequest>, GitHubError>)>,
) -> Result<Vec<PullRequest>, AuthFailed<K>> {
    let mut pull_requests = Vec::new();
    let mut auth_failed = Vec::new();
    for (account, result) in results {
        match result {
            Ok(fetched) => pull_requests.extend(fetched),
            Err(GitHubError::Unauthorized) => auth_failed.push(account),
            Err(_) => {}
        }
    }
    if auth_failed.is_empty() {
        Ok(pull_requests)
    } else {
        Err(AuthFailed {
            accounts: auth_failed,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::OtherError;
    use crate::pull_request_list::test_support::{ids, pull_request};

    fn prs(list: &[&str]) -> Vec<PullRequest> {
        list.iter()
            .map(|id| pull_request(id, "branch", "main", "repository"))
            .collect()
    }

    #[test]
    fn concatenates_pull_requests_in_account_order() {
        let result = merge_account_results([
            ("a", Ok(prs(&["1", "2"]))),
            ("b", Ok(Vec::new())),
            ("c", Ok(prs(&["3"]))),
        ])
        .unwrap();
        assert_eq!(ids(&result), vec!["1", "2", "3"]);
    }

    #[test]
    fn no_accounts_is_empty() {
        let result = merge_account_results(Vec::<(&str, _)>::new()).unwrap();
        assert!(result.is_empty());
    }

    #[test]
    fn other_errors_are_treated_as_empty() {
        let result = merge_account_results([
            ("a", Err(GitHubError::NotFound)),
            ("b", Ok(prs(&["1"]))),
            ("c", Err(GitHubError::RateLimited { reset_at: None })),
            ("d", Err(GitHubError::Server { status: 502 })),
            (
                "e",
                Err(GitHubError::Other(OtherError::InvalidResponse {
                    detail: "x".to_owned(),
                })),
            ),
        ])
        .unwrap();
        assert_eq!(ids(&result), vec!["1"]);
    }

    #[test]
    fn all_other_errors_give_empty_list() {
        let result = merge_account_results([(
            "a",
            Err(GitHubError::PermissionDenied {
                message: "denied".to_owned(),
            }),
        )])
        .unwrap();
        assert!(result.is_empty());
    }

    #[test]
    fn collects_every_auth_error_before_returning() {
        let result = merge_account_results([
            ("a", Err(GitHubError::Unauthorized)),
            ("b", Ok(prs(&["1"]))),
            ("c", Err(GitHubError::NotFound)),
            ("d", Err(GitHubError::Unauthorized)),
        ]);
        assert_eq!(
            result,
            Err(AuthFailed {
                accounts: vec!["a", "d"]
            })
        );
    }

    #[test]
    fn auth_error_after_success_still_fails() {
        let result = merge_account_results([
            ("a", Ok(prs(&["1"]))),
            ("b", Err(GitHubError::Unauthorized)),
        ]);
        assert_eq!(
            result,
            Err(AuthFailed {
                accounts: vec!["b"]
            })
        );
    }
}
