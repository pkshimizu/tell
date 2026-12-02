//! REST の API の URL と、応答の変換。
//!
//! Electron 版の `getAccount` / `getOwners` / `getUserRepositories` / `getRepositories` と同じ
//! URL を使い、同じ項目を取り出す。応答の中の、ここで使わない項目は読まない。

use serde::Deserialize;

use crate::github::error::GitHubError;
use crate::github::model::{Account, Owner, Repository};

/// GitHub の API の URL。
pub const API_BASE_URL: &str = "https://api.github.com";
/// REST の API に付ける `X-GitHub-Api-Version` ヘッダーの値。
pub const API_VERSION: &str = "2022-11-28";

/// GraphQL の URL。
pub fn graphql_url() -> String {
    format!("{API_BASE_URL}/graphql")
}

/// トークンの持ち主（`GET /user`）。
pub fn user_url() -> String {
    format!("{API_BASE_URL}/user")
}

/// 所属する組織（`GET /user/orgs`）。
pub fn user_orgs_url() -> String {
    format!("{API_BASE_URL}/user/orgs?per_page=100")
}

/// 自分が持つリポジトリ（`GET /user/repos`）。
pub fn user_repos_url() -> String {
    format!("{API_BASE_URL}/user/repos?affiliation=owner&per_page=100")
}

/// 組織のリポジトリ（`GET /orgs/{org}/repos`）。
pub fn org_repos_url(org: &str) -> String {
    format!("{API_BASE_URL}/orgs/{org}/repos?per_page=100")
}

#[derive(Debug, Deserialize)]
struct UserResponse {
    login: String,
    #[serde(default)]
    name: Option<String>,
    html_url: String,
    avatar_url: String,
}

#[derive(Debug, Deserialize)]
struct OrganizationResponse {
    login: String,
    avatar_url: String,
}

#[derive(Debug, Deserialize)]
struct RepositoryResponse {
    name: String,
    html_url: String,
}

/// `GET /user` の応答をアカウントにする。
pub fn parse_account(body: &str) -> Result<Account, GitHubError> {
    let user: UserResponse = serde_json::from_str(body).map_err(GitHubError::invalid_response)?;
    Ok(Account {
        login: user.login,
        name: user.name,
        html_url: user.html_url,
        avatar_url: user.avatar_url,
    })
}

/// `GET /user/orgs` の応答をオーナーの一覧にする。
///
/// 組織の `html_url` は応答に無いので、`https://github.com/{login}` を組み立てる（Electron 版と
/// 同じ）。
pub fn parse_owners(body: &str) -> Result<Vec<Owner>, GitHubError> {
    let orgs: Vec<OrganizationResponse> =
        serde_json::from_str(body).map_err(GitHubError::invalid_response)?;
    Ok(orgs
        .into_iter()
        .map(|org| Owner {
            html_url: format!("https://github.com/{}", org.login),
            login: org.login,
            avatar_url: Some(org.avatar_url),
        })
        .collect())
}

/// `GET /user/repos`・`GET /orgs/{org}/repos` の応答をリポジトリの一覧にする。
pub fn parse_repositories(body: &str) -> Result<Vec<Repository>, GitHubError> {
    let repos: Vec<RepositoryResponse> =
        serde_json::from_str(body).map_err(GitHubError::invalid_response)?;
    Ok(repos
        .into_iter()
        .map(|repo| Repository {
            name: repo.name,
            html_url: repo.html_url,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::error::OtherError;

    #[test]
    fn urls_match_the_electron_version() {
        assert_eq!(graphql_url(), "https://api.github.com/graphql");
        assert_eq!(user_url(), "https://api.github.com/user");
        assert_eq!(
            user_orgs_url(),
            "https://api.github.com/user/orgs?per_page=100"
        );
        assert_eq!(
            user_repos_url(),
            "https://api.github.com/user/repos?affiliation=owner&per_page=100"
        );
        assert_eq!(
            org_repos_url("octo-org"),
            "https://api.github.com/orgs/octo-org/repos?per_page=100"
        );
    }

    #[test]
    fn account_name_may_be_null_or_missing() {
        let account = parse_account(
            r#"{"login":"user-1","name":null,"html_url":"https://github.com/user-1","avatar_url":"https://avatars.githubusercontent.com/u/1"}"#,
        )
        .unwrap();
        assert_eq!(account.name, None);
        let account = parse_account(
            r#"{"login":"user-1","html_url":"https://github.com/user-1","avatar_url":"a"}"#,
        )
        .unwrap();
        assert_eq!(account.name, None);
    }

    #[test]
    fn owners_get_a_github_url_built_from_login() {
        let owners = parse_owners(
            r#"[{"login":"example-org","url":"https://api.github.com/orgs/example-org","avatar_url":"a"}]"#,
        )
        .unwrap();
        assert_eq!(
            owners,
            vec![Owner {
                login: "example-org".to_owned(),
                html_url: "https://github.com/example-org".to_owned(),
                avatar_url: Some("a".to_owned()),
            }]
        );
        assert_eq!(parse_owners("[]").unwrap(), vec![]);
    }

    #[test]
    fn unexpected_bodies_are_invalid_responses() {
        for result in [
            parse_account("[]").map(|_| ()),
            parse_owners(r#"{"message":"x"}"#).map(|_| ()),
            parse_repositories("not json").map(|_| ()),
        ] {
            assert!(matches!(
                result,
                Err(GitHubError::Other(OtherError::InvalidResponse { .. }))
            ));
        }
    }
}
