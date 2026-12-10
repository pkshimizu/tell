//! GraphQL のクエリの組み立て。
//!
//! Electron 版の `getPullRequests` が作るクエリと同じ項目を取る。リポジトリごとに `repo_{n}` の
//! エイリアスを付けて、1 回の問い合わせで複数のリポジトリの PR を取る。
//!
//! PR の項目を足すときは [`PULL_REQUEST_FIELDS`] に足し、`response` モジュールの応答の型と
//! [`crate::github::model::PullRequest`] にも足す（例: #179 の `isDraft`）。

use std::fmt::Write as _;

use crate::github::model::PullRequestState;

/// 取る PR の数（リポジトリごと）。更新の新しい順に取る。
pub const PULL_REQUESTS_PER_REPOSITORY: u32 = 100;

/// PR のノードで取る項目。
pub const PULL_REQUEST_FIELDS: &str = r"id
              number
              title
              url
              createdAt
              updatedAt
              baseRefName
              headRefName
              isDraft
              body

              author {
                login
                url
                avatarUrl
              }

              assignees(first: 10) {
                nodes {
                  login
                  url
                  avatarUrl
                }
              }

              reviewRequests(first: 10) {
                nodes {
                  requestedReviewer {
                    ... on User {
                      login
                      url
                      avatarUrl
                    }
                    ... on Team {
                      name
                      url
                      avatarUrl
                    }
                  }
                }
              }

              reviews(first: 100) {
                nodes {
                  author {
                    login
                    url
                    avatarUrl
                  }
                  state
                  body
                }
              }

              commits(last: 1) {
                nodes {
                  commit {
                    statusCheckRollup {
                      state
                      contexts(first: 50) {
                        nodes {
                          ... on CheckRun {
                            __typename
                            name
                            status
                            conclusion
                          }
                          ... on StatusContext {
                            __typename
                            context
                            state
                          }
                        }
                      }
                    }
                  }
                }
              }";

/// 問い合わせるリポジトリ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryRef {
    pub owner: String,
    pub name: String,
}

impl RepositoryRef {
    pub fn new(owner: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            owner: owner.into(),
            name: name.into(),
        }
    }
}

/// `index` 番目のリポジトリに付けるエイリアス（`repo_{index}`）。
pub fn repository_alias(index: usize) -> String {
    format!("repo_{index}")
}

/// GraphQL の `states` に渡す値。
pub fn graphql_state(state: PullRequestState) -> &'static str {
    match state {
        PullRequestState::Open => "OPEN",
        PullRequestState::Closed => "CLOSED",
    }
}

/// 複数のリポジトリの PR を取るクエリを作る。リポジトリが無いときは `None`（問い合わせない）。
pub fn pull_requests_query(
    repositories: &[RepositoryRef],
    state: PullRequestState,
) -> Option<String> {
    if repositories.is_empty() {
        return None;
    }
    let states = graphql_state(state);
    let mut repo_queries = Vec::with_capacity(repositories.len());
    for (index, repo) in repositories.iter().enumerate() {
        let mut fragment = String::new();
        // String への書き込みは失敗しない
        let _ = write!(
            fragment,
            r#"
        {alias}: repository(owner: "{owner}", name: "{name}") {{
          name
          url
          owner {{
            login
            url
            avatarUrl
          }}
          pullRequests(states: [{states}], first: {first}, orderBy: {{field: UPDATED_AT, direction: DESC}}) {{
            nodes {{
              {fields}
            }}
          }}
        }}
      "#,
            alias = repository_alias(index),
            owner = escape_string(&repo.owner),
            name = escape_string(&repo.name),
            first = PULL_REQUESTS_PER_REPOSITORY,
            fields = PULL_REQUEST_FIELDS,
        );
        repo_queries.push(fragment);
    }
    Some(format!(
        "\n      query GetPullRequests {{\n        {}\n      }}\n    ",
        repo_queries.join("\n")
    ))
}

/// GraphQL の文字列の中に入れる値をエスケープする。
///
/// GitHub のオーナー名・リポジトリ名には `"` や `\` は使えないので、普段は何も変わらない。
/// 設定ファイルが壊れていてもクエリの形が崩れないようにするためのもの。
fn escape_string(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(escaped, "\\u{:04x}", u32::from(c));
            }
            c => escaped.push(c),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_repositories_means_no_query() {
        assert_eq!(pull_requests_query(&[], PullRequestState::Open), None);
    }

    #[test]
    fn query_is_the_same_text_as_electron_version() {
        // Electron 版の getPullRequests が送ったクエリをそのまま保存したものに、#179 の isDraft を
        // 足したもの（#161 の body も足した）
        let expected = include_str!("../../testdata/github/pull_requests_query.expected.graphql");
        let repos = [
            RepositoryRef::new("octo-org", "alpha"),
            RepositoryRef::new("octocat", "hello-world"),
        ];
        assert_eq!(
            pull_requests_query(&repos, PullRequestState::Open).unwrap(),
            expected
        );
    }

    #[test]
    fn each_repository_gets_an_alias_in_order() {
        let repos = [
            RepositoryRef::new("octo-org", "alpha"),
            RepositoryRef::new("octocat", "beta"),
            RepositoryRef::new("octo-org", "gamma"),
        ];
        let query = pull_requests_query(&repos, PullRequestState::Open).unwrap();
        let first = query
            .find(r#"repo_0: repository(owner: "octo-org", name: "alpha")"#)
            .unwrap();
        let second = query
            .find(r#"repo_1: repository(owner: "octocat", name: "beta")"#)
            .unwrap();
        let third = query
            .find(r#"repo_2: repository(owner: "octo-org", name: "gamma")"#)
            .unwrap();
        assert!(first < second && second < third);
        assert!(query.trim_start().starts_with("query GetPullRequests {"));
        assert_eq!(query.matches("pullRequests(states: [OPEN]").count(), 3);
    }

    #[test]
    fn state_is_passed_to_graphql() {
        let repos = [RepositoryRef::new("octo-org", "alpha")];
        let closed = pull_requests_query(&repos, PullRequestState::Closed).unwrap();
        assert!(closed.contains(
            "pullRequests(states: [CLOSED], first: 100, orderBy: {field: UPDATED_AT, direction: DESC})"
        ));
        assert!(!closed.contains("OPEN"));
    }

    #[test]
    fn query_requests_the_fields_the_conversion_reads() {
        let query =
            pull_requests_query(&[RepositoryRef::new("o", "r")], PullRequestState::Open).unwrap();
        for field in [
            "headRefName",
            "baseRefName",
            "isDraft",
            "body",
            "... on Team {",
            "reviews(first: 100)",
            "commits(last: 1)",
            "statusCheckRollup",
            "contexts(first: 50)",
            "... on StatusContext {",
        ] {
            assert!(query.contains(field), "{field}");
        }
        // 括弧の対応が取れている
        assert_eq!(query.matches('{').count(), query.matches('}').count());
    }

    #[test]
    fn quotes_in_names_are_escaped() {
        let repos = [RepositoryRef::new(r#"bad"owner"#, r"back\slash")];
        let query = pull_requests_query(&repos, PullRequestState::Open).unwrap();
        assert!(query.contains(r#"repository(owner: "bad\"owner", name: "back\\slash")"#));
    }
}
