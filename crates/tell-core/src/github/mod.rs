//! GitHub のデータのモデルと、API の問い合わせの組み立て・応答の変換。
//!
//! 通信はしない。tell-app が [`query`] / [`rest`] の URL とクエリで問い合わせ、受け取った状態と本文を
//! [`error`] の判定と [`response`] / [`rest`] の変換に渡す。
//!
//! Electron 版の `src/main/models/github.ts` と `src/main/repositories/github/api-repository.ts`
//! を移したもので、同じ応答から同じ結果になることを `testdata/github/` のデータで確かめている。

pub mod error;
pub mod model;
pub mod query;
pub mod response;
pub mod rest;

pub use error::{GitHubError, OtherError};
pub use model::*;

#[cfg(test)]
mod fixture_tests {
    //! `testdata/github/` の応答を変換し、Electron 版の変換の結果（`*.expected.json`）と比べる。
    //!
    //! `*.expected.json` は、同じ応答を Electron 版の `GitHubApiRepository` に渡して作ったもの。
    //! Electron 版で値が `undefined` の項目（結果の無いチェックの `conclusion`）は JSON に出ないので、
    //! 読むときに `None` にしている。Electron 版に無い項目（#179 の `isDraft`）も JSON に出ないので、
    //! 読むときに既定の値（`false`）にしている。#161 の `body`・`reviewComments` も同じ
    //! （空なら JSON に出さず、読むときは空にする）。

    use serde::de::DeserializeOwned;

    use super::*;

    fn expected<T: DeserializeOwned>(json: &str) -> T {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn pull_requests_match_electron_version() {
        let actual =
            response::parse_pull_requests(include_str!("../../testdata/github/pull_requests.json"))
                .unwrap();
        let expected: Vec<PullRequest> = expected(include_str!(
            "../../testdata/github/pull_requests.expected.json"
        ));
        assert_eq!(actual.len(), 8);
        assert_eq!(actual, expected);
    }

    #[test]
    fn pull_requests_edge_cases_match_electron_version() {
        let mut actual = response::parse_pull_requests(include_str!(
            "../../testdata/github/pull_requests_edge_cases.json"
        ))
        .unwrap();
        // Electron 版に無い本文のあるレビュー（#161）は、ここでは外して比べる（中身は次のテスト）
        let review_comments: Vec<_> = actual
            .iter_mut()
            .map(|pr| std::mem::take(&mut pr.review_comments))
            .collect();
        assert!(review_comments.iter().any(|comments| !comments.is_empty()));
        let expected: Vec<PullRequest> = expected(include_str!(
            "../../testdata/github/pull_requests_edge_cases.expected.json"
        ));
        assert_eq!(actual, expected);
    }

    #[test]
    fn review_comments_keep_reviews_with_a_body_in_order() {
        let actual = response::parse_pull_requests(include_str!(
            "../../testdata/github/pull_requests_edge_cases.json"
        ))
        .unwrap();
        let comments: Vec<_> = actual
            .iter()
            .flat_map(|pr| &pr.review_comments)
            .map(|comment| comment.body.as_str())
            .collect();
        // 本文の空のレビューは入れず、応答の順を保つ
        assert!(!comments.contains(&""));
        let position = |body: &str| comments.iter().position(|c| *c == body).unwrap();
        assert!(position("LGTM") < position("追加のコメント"));
        assert!(actual.iter().all(|pr| pr.body.is_empty()));
    }

    #[test]
    fn pull_requests_serialize_like_electron_version() {
        // JSON にしても Electron 版の結果と同じ形になる。Electron 版は結果の無いチェックの
        // `conclusion` を出さない（`undefined`）ので、`null` を補ってから比べる。Electron 版に無い
        // `isDraft`（#179）も、応答の値（fixture は Draft の PR を含まないので `false`）を補う
        let actual =
            response::parse_pull_requests(include_str!("../../testdata/github/pull_requests.json"))
                .unwrap();
        let actual = serde_json::to_value(&actual).unwrap();
        let mut expected: serde_json::Value = expected(include_str!(
            "../../testdata/github/pull_requests.expected.json"
        ));
        for pr in expected.as_array_mut().unwrap() {
            pr.as_object_mut()
                .unwrap()
                .entry("isDraft")
                .or_insert(serde_json::Value::Bool(false));
            let Some(checks) = pr["statusChecks"]["checks"].as_array_mut() else {
                continue;
            };
            for check in checks {
                let check = check.as_object_mut().unwrap();
                check.entry("conclusion").or_insert(serde_json::Value::Null);
            }
        }
        assert_eq!(actual, expected);
    }

    #[test]
    fn account_matches_electron_version() {
        let actual = rest::parse_account(include_str!("../../testdata/github/user.json")).unwrap();
        let expected: Account = expected(include_str!("../../testdata/github/user.expected.json"));
        assert_eq!(actual, expected);
    }

    #[test]
    fn owners_match_electron_version() {
        let actual =
            rest::parse_owners(include_str!("../../testdata/github/user_orgs.json")).unwrap();
        let expected: Vec<Owner> = expected(include_str!(
            "../../testdata/github/user_orgs.expected.json"
        ));
        assert_eq!(actual, expected);
    }

    #[test]
    fn repositories_match_electron_version() {
        for (body, expected_json) in [
            (
                include_str!("../../testdata/github/user_repos.json"),
                include_str!("../../testdata/github/user_repos.expected.json"),
            ),
            (
                include_str!("../../testdata/github/org_repos.json"),
                include_str!("../../testdata/github/org_repos.expected.json"),
            ),
        ] {
            let actual = rest::parse_repositories(body).unwrap();
            let expected: Vec<Repository> = expected(expected_json);
            assert!(!actual.is_empty());
            assert_eq!(actual, expected);
        }
    }
}
