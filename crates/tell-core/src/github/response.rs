//! GraphQL の応答（[`crate::github::query::pull_requests_query`] の結果）を PR のモデルに変換する。
//!
//! Electron 版の `getPullRequests` の変換を移したもの。応答の値が欠けていても落ちないよう、応答の型の
//! 項目はすべて省略できるようにしてある。欠けたときの値は Electron 版と同じにしている。
//!
//! Electron 版と違うのは次の 2 点だけ（どちらも GitHub が返さない形）。
//! - `login` も `name` も無いレビュー依頼・レビュー（Electron 版では名前が `undefined` の
//!   レビュアーになる）は入れない。
//! - リポジトリの `owner` が無いとき、Electron 版は例外になるが、ここでは空の値にする。

use serde::Deserialize;
use serde_json::Value;

use crate::github::error::{GitHubError, graphql_error};
use crate::github::model::{
    CheckRun, CheckRunConclusion, CheckRunStatus, CheckStatusState, Owner, PullRequest,
    PullRequestReviewer, PullRequestUser, Repository, ReviewComment, ReviewStatus, StatusChecks,
};

/// GraphQL の応答の本文を PR の一覧にする。
///
/// 並びは応答の順（リポジトリの順、その中は PR の更新の新しい順）。認証エラーや `errors` があれば
/// エラーにする。
pub fn parse_pull_requests(body: &str) -> Result<Vec<PullRequest>, GitHubError> {
    let response: Value = serde_json::from_str(body).map_err(GitHubError::invalid_response)?;
    pull_requests_from_value(&response)
}

/// [`parse_pull_requests`] の、JSON を読んだあとの部分。
pub fn pull_requests_from_value(response: &Value) -> Result<Vec<PullRequest>, GitHubError> {
    if let Some(error) = graphql_error(response) {
        return Err(error);
    }
    let Some(data) = response.get("data").and_then(Value::as_object) else {
        return Ok(Vec::new());
    };

    let mut pull_requests = Vec::new();
    // serde_json の preserve_order で、応答のキーの順（repo_0, repo_1, ...）のまま回る
    for repo in data.values() {
        let repo: Option<RepositoryNode> =
            serde_json::from_value(repo.clone()).map_err(GitHubError::invalid_response)?;
        let Some(repo) = repo else { continue };
        let Some(nodes) = repo.pull_requests.as_ref().and_then(|c| c.nodes.as_ref()) else {
            continue;
        };
        for pr in nodes.iter().flatten() {
            pull_requests.push(convert_pull_request(&repo, pr));
        }
    }
    Ok(pull_requests)
}

// ---- 応答の型（GraphQL の項目名のまま） ----

#[derive(Debug, Default, Deserialize)]
struct Connection<T> {
    #[serde(default)]
    nodes: Option<Vec<Option<T>>>,
}

impl<T> Connection<T> {
    fn items(connection: &Option<Self>) -> impl Iterator<Item = &T> {
        connection
            .iter()
            .filter_map(|c| c.nodes.as_ref())
            .flatten()
            .flatten()
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActorNode {
    #[serde(default)]
    login: Option<String>,
    /// チームのレビュー依頼のときだけ入る
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    avatar_url: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RepositoryNode {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    owner: Option<ActorNode>,
    #[serde(default)]
    pull_requests: Option<Connection<PullRequestNode>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PullRequestNode {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    number: Option<u64>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    created_at: Option<String>,
    #[serde(default)]
    updated_at: Option<String>,
    #[serde(default)]
    base_ref_name: Option<String>,
    #[serde(default)]
    head_ref_name: Option<String>,
    #[serde(default)]
    is_draft: Option<bool>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    author: Option<ActorNode>,
    #[serde(default)]
    assignees: Option<Connection<ActorNode>>,
    #[serde(default)]
    review_requests: Option<Connection<ReviewRequestNode>>,
    #[serde(default)]
    reviews: Option<Connection<ReviewNode>>,
    #[serde(default)]
    commits: Option<Connection<CommitNode>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReviewRequestNode {
    #[serde(default)]
    requested_reviewer: Option<ActorNode>,
}

#[derive(Debug, Default, Deserialize)]
struct ReviewNode {
    #[serde(default)]
    author: Option<ActorNode>,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    body: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct CommitNode {
    #[serde(default)]
    commit: Option<CommitDetail>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommitDetail {
    #[serde(default)]
    status_check_rollup: Option<StatusCheckRollup>,
}

#[derive(Debug, Default, Deserialize)]
struct StatusCheckRollup {
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    contexts: Option<Connection<ContextNode>>,
}

/// CheckRun / StatusContext のどちらか。どちらでもない（`{}`）ときは `typename` が無い。
#[derive(Debug, Default, Deserialize)]
struct ContextNode {
    #[serde(default, rename = "__typename")]
    typename: Option<String>,
    // CheckRun
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    conclusion: Option<String>,
    // StatusContext
    #[serde(default)]
    context: Option<String>,
    #[serde(default)]
    state: Option<String>,
}

// ---- 変換 ----

fn text(value: &Option<String>) -> String {
    value.clone().unwrap_or_default()
}

/// JavaScript の `value || fallback` と同じ（空の文字列も欠けたものとみなす）。
fn non_empty(value: &Option<String>) -> Option<&str> {
    value.as_deref().filter(|value| !value.is_empty())
}

fn convert_pull_request(repo: &RepositoryNode, pr: &PullRequestNode) -> PullRequest {
    let owner = repo.owner.as_ref();
    let author = pr.author.as_ref();
    PullRequest {
        id: text(&pr.id),
        number: pr.number.unwrap_or_default(),
        owner: Owner {
            login: owner.map(|o| text(&o.login)).unwrap_or_default(),
            html_url: owner.map(|o| text(&o.url)).unwrap_or_default(),
            avatar_url: Some(owner.map(|o| text(&o.avatar_url)).unwrap_or_default()),
        },
        repository: Repository {
            name: text(&repo.name),
            html_url: text(&repo.url),
        },
        author: PullRequestUser {
            name: author
                .and_then(|a| non_empty(&a.login))
                .unwrap_or("unknown")
                .to_owned(),
            html_url: author
                .and_then(|a| non_empty(&a.url))
                .unwrap_or_default()
                .to_owned(),
            avatar_url: author
                .and_then(|a| non_empty(&a.avatar_url))
                .unwrap_or_default()
                .to_owned(),
        },
        assignees: Connection::items(&pr.assignees)
            .map(|assignee| PullRequestUser {
                name: text(&assignee.login),
                html_url: text(&assignee.url),
                avatar_url: text(&assignee.avatar_url),
            })
            .collect(),
        reviewers: aggregate_reviewers(pr),
        title: text(&pr.title),
        html_url: text(&pr.url),
        created_at: text(&pr.created_at),
        updated_at: text(&pr.updated_at),
        source_branch: text(&pr.head_ref_name),
        target_branch: text(&pr.base_ref_name),
        status_checks: status_checks(pr),
        // 欠けている（null を含む）ときは Draft ではないとみなす
        is_draft: pr.is_draft.unwrap_or(false),
        body: text(&pr.body),
        review_comments: review_comments(pr),
    }
}

/// 本文のあるレビューを、応答の順（古い順）に並べる。作成者のいない（消えたユーザーの）レビューは
/// `ghost` にする。
fn review_comments(pr: &PullRequestNode) -> Vec<ReviewComment> {
    Connection::items(&pr.reviews)
        .filter_map(|review| {
            let body = non_empty(&review.body)?;
            Some(ReviewComment {
                author: review
                    .author
                    .as_ref()
                    .and_then(|author| non_empty(&author.login))
                    .unwrap_or("ghost")
                    .to_owned(),
                state: text(&review.state),
                body: body.to_owned(),
            })
        })
        .collect()
}

/// レビュー依頼とレビューから、レビュアーの一覧を作る。
///
/// - 依頼された人・チームを、まず `pending` で入れる（チームはチームの名前で入れる）。
/// - レビューを古い順に見て、同じ人の状態を優先度で上書きする（`approved` は何にも上書きされない、
///   `changes_requested` は `approved` 以外を、`commented` は `approved` と `changes_requested`
///   以外を、`dismissed` は `approved` 以外を上書きする。`pending` は何も変えない）。
/// - 本文のあるレビューの数をコメント数として数える。
/// - 並びは、依頼の順のあとに、依頼されていない人が最初にレビューした順。
fn aggregate_reviewers(pr: &PullRequestNode) -> Vec<PullRequestReviewer> {
    let mut reviewers: Vec<PullRequestReviewer> = Vec::new();

    for request in Connection::items(&pr.review_requests) {
        let Some(reviewer) = request.requested_reviewer.as_ref() else {
            continue;
        };
        let Some(key) = non_empty(&reviewer.login).or(non_empty(&reviewer.name)) else {
            continue;
        };
        let entry = PullRequestReviewer {
            name: key.to_owned(),
            html_url: text(&reviewer.url),
            avatar_url: text(&reviewer.avatar_url),
            comments: 0,
            status: ReviewStatus::Pending,
        };
        // 同じキーがあれば、場所はそのままで値を置き換える（JavaScript の Map と同じ）
        match reviewers.iter_mut().find(|r| r.name == key) {
            Some(existing) => *existing = entry,
            None => reviewers.push(entry),
        }
    }

    for review in Connection::items(&pr.reviews) {
        let Some(author) = review.author.as_ref() else {
            continue;
        };
        let Some(login) = author.login.as_deref() else {
            continue;
        };
        let comments = u32::from(non_empty(&review.body).is_some());
        let state = review.state.as_deref().unwrap_or_default();

        if let Some(existing) = reviewers.iter_mut().find(|r| r.name == login) {
            existing.comments += comments;
            existing.status = merge_review_status(existing.status, state);
        } else {
            reviewers.push(PullRequestReviewer {
                name: login.to_owned(),
                html_url: text(&author.url),
                avatar_url: text(&author.avatar_url),
                comments,
                status: initial_review_status(state),
            });
        }
    }

    reviewers
}

/// まだ一覧にいない人の、最初のレビューの状態。知らない状態は `pending` にする。
fn initial_review_status(state: &str) -> ReviewStatus {
    match state {
        "APPROVED" => ReviewStatus::Approved,
        "CHANGES_REQUESTED" => ReviewStatus::ChangesRequested,
        "COMMENTED" => ReviewStatus::Commented,
        "DISMISSED" => ReviewStatus::Dismissed,
        _ => ReviewStatus::Pending,
    }
}

/// 一覧にいる人の状態を、次のレビューの状態で更新する。
fn merge_review_status(current: ReviewStatus, state: &str) -> ReviewStatus {
    use ReviewStatus::{Approved, ChangesRequested, Commented, Dismissed};
    match state {
        "APPROVED" => Approved,
        "CHANGES_REQUESTED" if current != Approved => ChangesRequested,
        "COMMENTED" if !matches!(current, Approved | ChangesRequested) => Commented,
        "DISMISSED" if current != Approved => Dismissed,
        // PENDING と知らない状態は変えない
        _ => current,
    }
}

/// 最新のコミットのチェックの集約。rollup が無ければ `None`。
fn status_checks(pr: &PullRequestNode) -> Option<StatusChecks> {
    let rollup = pr
        .commits
        .as_ref()?
        .nodes
        .as_ref()?
        .first()?
        .as_ref()?
        .commit
        .as_ref()?
        .status_check_rollup
        .as_ref()?;

    let checks = Connection::items(&rollup.contexts)
        .filter_map(convert_context)
        .collect();
    Some(StatusChecks {
        state: rollup_state(rollup.state.as_deref().unwrap_or_default()),
        checks,
    })
}

/// rollup の状態。知らない状態は `pending` にする。
fn rollup_state(state: &str) -> CheckStatusState {
    match state {
        "SUCCESS" => CheckStatusState::Success,
        "FAILURE" | "ERROR" => CheckStatusState::Failure,
        // PENDING / EXPECTED と、知らない状態
        _ => CheckStatusState::Pending,
    }
}

fn convert_context(context: &ContextNode) -> Option<CheckRun> {
    match context.typename.as_deref()? {
        "CheckRun" => Some(CheckRun {
            name: text(&context.name),
            status: CheckRunStatus::from(
                context.status.as_deref().unwrap_or_default().to_lowercase(),
            ),
            conclusion: context
                .conclusion
                .as_deref()
                .map(|conclusion| CheckRunConclusion::from(conclusion.to_lowercase())),
        }),
        // StatusContext を CheckRun の形にする
        "StatusContext" => {
            let state = context.state.as_deref().unwrap_or_default();
            Some(CheckRun {
                name: text(&context.context),
                status: if state == "PENDING" {
                    CheckRunStatus::InProgress
                } else {
                    CheckRunStatus::Completed
                },
                conclusion: match state {
                    "SUCCESS" => Some(CheckRunConclusion::Success),
                    "FAILURE" | "ERROR" => Some(CheckRunConclusion::Failure),
                    // PENDING / EXPECTED と、知らない状態
                    _ => None,
                },
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::github::error::OtherError;

    /// 1 つの PR だけを持つ応答を作る。
    fn response_with_pr(pr: Value) -> Value {
        json!({
            "data": {
                "repo_0": {
                    "name": "repo",
                    "url": "https://github.com/example-org/repo",
                    "owner": {
                        "login": "example-org",
                        "url": "https://github.com/example-org",
                        "avatarUrl": "https://avatars.githubusercontent.com/u/1?v=4"
                    },
                    "pullRequests": { "nodes": [pr] }
                }
            }
        })
    }

    fn user(login: &str) -> Value {
        json!({
            "login": login,
            "url": format!("https://github.com/{login}"),
            "avatarUrl": format!("https://avatars.githubusercontent.com/{login}")
        })
    }

    fn review(login: &str, state: &str, body: &str) -> Value {
        json!({ "author": user(login), "state": state, "body": body })
    }

    fn single_pr(pr: Value) -> PullRequest {
        let mut prs = pull_requests_from_value(&response_with_pr(pr)).unwrap();
        assert_eq!(prs.len(), 1);
        prs.remove(0)
    }

    fn reviewers_of(requests: Value, reviews: Value) -> Vec<(String, ReviewStatus, u32)> {
        single_pr(json!({
            "id": "PR_1",
            "reviewRequests": { "nodes": requests },
            "reviews": { "nodes": reviews }
        }))
        .reviewers
        .into_iter()
        .map(|r| (r.name, r.status, r.comments))
        .collect()
    }

    fn status_after(states: &[&str]) -> ReviewStatus {
        let reviews: Vec<Value> = states.iter().map(|s| review("alice", s, "")).collect();
        let reviewers = reviewers_of(json!([]), json!(reviews));
        assert_eq!(reviewers.len(), 1);
        reviewers[0].1
    }

    #[test]
    fn first_review_sets_the_status() {
        use ReviewStatus::*;
        assert_eq!(status_after(&["APPROVED"]), Approved);
        assert_eq!(status_after(&["CHANGES_REQUESTED"]), ChangesRequested);
        assert_eq!(status_after(&["COMMENTED"]), Commented);
        assert_eq!(status_after(&["DISMISSED"]), Dismissed);
        assert_eq!(status_after(&["PENDING"]), Pending);
        assert_eq!(status_after(&["SOMETHING_NEW"]), Pending);
    }

    #[test]
    fn approved_is_never_overwritten() {
        use ReviewStatus::*;
        for later in ["CHANGES_REQUESTED", "COMMENTED", "DISMISSED", "PENDING"] {
            assert_eq!(status_after(&["APPROVED", later]), Approved, "{later}");
        }
    }

    #[test]
    fn approved_overwrites_everything() {
        use ReviewStatus::*;
        for earlier in ["CHANGES_REQUESTED", "COMMENTED", "DISMISSED", "PENDING"] {
            assert_eq!(status_after(&[earlier, "APPROVED"]), Approved, "{earlier}");
        }
    }

    #[test]
    fn changes_requested_is_kept_over_comments() {
        use ReviewStatus::*;
        assert_eq!(
            status_after(&["CHANGES_REQUESTED", "COMMENTED"]),
            ChangesRequested
        );
        assert_eq!(
            status_after(&["COMMENTED", "CHANGES_REQUESTED"]),
            ChangesRequested
        );
    }

    #[test]
    fn dismissed_overwrites_changes_requested_and_comments() {
        use ReviewStatus::*;
        assert_eq!(status_after(&["CHANGES_REQUESTED", "DISMISSED"]), Dismissed);
        assert_eq!(status_after(&["COMMENTED", "DISMISSED"]), Dismissed);
        // dismissed のあとのコメントは commented にする（Electron 版と同じ）
        assert_eq!(status_after(&["DISMISSED", "COMMENTED"]), Commented);
    }

    #[test]
    fn pending_and_unknown_states_do_not_change_the_status() {
        use ReviewStatus::*;
        assert_eq!(status_after(&["COMMENTED", "PENDING"]), Commented);
        assert_eq!(status_after(&["COMMENTED", "SOMETHING_NEW"]), Commented);
    }

    #[test]
    fn requested_reviewers_start_as_pending_and_teams_use_their_name() {
        let requests = json!([
            { "requestedReviewer": {
                "name": "example-team",
                "url": "https://github.com/orgs/example-org/teams/example-team",
                "avatarUrl": null
            } },
            { "requestedReviewer": user("bob") }
        ]);
        let pr = single_pr(json!({ "reviewRequests": { "nodes": requests } }));
        assert_eq!(
            pr.reviewers,
            vec![
                PullRequestReviewer {
                    name: "example-team".to_owned(),
                    html_url: "https://github.com/orgs/example-org/teams/example-team".to_owned(),
                    avatar_url: String::new(),
                    comments: 0,
                    status: ReviewStatus::Pending,
                },
                PullRequestReviewer {
                    name: "bob".to_owned(),
                    html_url: "https://github.com/bob".to_owned(),
                    avatar_url: "https://avatars.githubusercontent.com/bob".to_owned(),
                    comments: 0,
                    status: ReviewStatus::Pending,
                },
            ]
        );
    }

    #[test]
    fn reviews_update_requested_reviewers_in_place() {
        let reviewers = reviewers_of(
            json!([{ "requestedReviewer": user("bob") }, { "requestedReviewer": user("carol") }]),
            json!([
                review("dave", "COMMENTED", "hi"),
                review("bob", "COMMENTED", "nit"),
                review("bob", "PENDING", "")
            ]),
        );
        assert_eq!(
            reviewers,
            vec![
                ("bob".to_owned(), ReviewStatus::Commented, 1),
                ("carol".to_owned(), ReviewStatus::Pending, 0),
                ("dave".to_owned(), ReviewStatus::Commented, 1),
            ]
        );
    }

    #[test]
    fn requested_reviewer_with_pending_review_stays_pending() {
        let reviewers = reviewers_of(
            json!([{ "requestedReviewer": user("bob") }]),
            json!([review("bob", "PENDING", "")]),
        );
        assert_eq!(
            reviewers,
            vec![("bob".to_owned(), ReviewStatus::Pending, 0)]
        );
    }

    #[test]
    fn only_reviews_with_a_body_count_as_comments() {
        let reviewers = reviewers_of(
            json!([]),
            json!([
                review("alice", "COMMENTED", "1"),
                review("alice", "COMMENTED", ""),
                { "author": user("alice"), "state": "COMMENTED", "body": null },
                { "author": user("alice"), "state": "COMMENTED" },
                review("alice", "APPROVED", "LGTM")
            ]),
        );
        assert_eq!(
            reviewers,
            vec![("alice".to_owned(), ReviewStatus::Approved, 2)]
        );
    }

    #[test]
    fn reviews_and_requests_without_identity_are_skipped() {
        let reviewers = reviewers_of(
            json!([null, { "requestedReviewer": null }, { "requestedReviewer": {} }]),
            json!([
                null,
                { "author": null, "state": "APPROVED", "body": "ghost" },
                { "author": {}, "state": "APPROVED", "body": "ghost" }
            ]),
        );
        assert!(reviewers.is_empty());
    }

    #[test]
    fn missing_values_use_the_same_fallbacks_as_electron() {
        let response = json!({
            "data": {
                "repo_0": {
                    "name": "repo",
                    "url": "https://github.com/example-org/repo",
                    "owner": { "login": "example-org", "url": "https://github.com/example-org" },
                    "pullRequests": { "nodes": [{
                        "id": "PR_1",
                        "number": 7,
                        "author": { "login": "alice", "url": "https://github.com/alice", "avatarUrl": null },
                        "assignees": { "nodes": [{ "login": "bob", "url": "https://github.com/bob" }] }
                    }] }
                }
            }
        });
        let prs = pull_requests_from_value(&response).unwrap();
        let pr = &prs[0];
        assert_eq!(pr.owner.avatar_url.as_deref(), Some(""));
        assert_eq!(pr.author.name, "alice");
        assert_eq!(pr.author.avatar_url, "");
        assert_eq!(pr.assignees[0].avatar_url, "");
        assert!(pr.reviewers.is_empty());
        assert_eq!(pr.status_checks, None);
        assert_eq!(pr.title, "");

        let no_author = single_pr(json!({ "id": "PR_2", "author": null, "assignees": null }));
        assert_eq!(
            no_author.author,
            PullRequestUser {
                name: "unknown".to_owned(),
                html_url: String::new(),
                avatar_url: String::new(),
            }
        );
        assert!(no_author.assignees.is_empty());
    }

    #[test]
    fn is_draft_is_read_and_defaults_to_false() {
        assert!(single_pr(json!({ "id": "PR_1", "isDraft": true })).is_draft);
        assert!(!single_pr(json!({ "id": "PR_1", "isDraft": false })).is_draft);
        assert!(!single_pr(json!({ "id": "PR_1" })).is_draft);
        assert!(!single_pr(json!({ "id": "PR_1", "isDraft": null })).is_draft);
    }

    #[test]
    fn repositories_without_pull_requests_are_skipped() {
        let response = json!({
            "data": {
                "repo_0": null,
                "repo_1": { "name": "no-connection" },
                "repo_2": { "name": "no-nodes", "pullRequests": { "nodes": null } },
                "repo_3": { "name": "null-node", "pullRequests": { "nodes": [null] } }
            }
        });
        assert_eq!(pull_requests_from_value(&response).unwrap(), vec![]);
        assert_eq!(
            pull_requests_from_value(&json!({ "data": null })).unwrap(),
            vec![]
        );
    }

    #[test]
    fn pull_requests_keep_the_response_order() {
        let repo = |name: &str, numbers: &[u64]| {
            let nodes: Vec<Value> = numbers.iter().map(|n| json!({ "number": n })).collect();
            json!({ "name": name, "pullRequests": { "nodes": nodes } })
        };
        // repo_10 が repo_2 より前に来ても、応答の順のまま
        let body = format!(
            r#"{{"data":{{"repo_0":{},"repo_10":{},"repo_2":{}}}}}"#,
            repo("a", &[3, 1]),
            repo("b", &[10]),
            repo("c", &[2])
        );
        let numbers: Vec<u64> = parse_pull_requests(&body)
            .unwrap()
            .iter()
            .map(|pr| pr.number)
            .collect();
        assert_eq!(numbers, vec![3, 1, 10, 2]);
    }

    fn checks_of(rollup: Value) -> Option<StatusChecks> {
        single_pr(json!({
            "commits": { "nodes": [{ "commit": { "statusCheckRollup": rollup } }] }
        }))
        .status_checks
    }

    #[test]
    fn rollup_states_map_to_check_status_state() {
        for (state, expected) in [
            ("SUCCESS", CheckStatusState::Success),
            ("FAILURE", CheckStatusState::Failure),
            ("ERROR", CheckStatusState::Failure),
            ("PENDING", CheckStatusState::Pending),
            ("EXPECTED", CheckStatusState::Pending),
            ("SOMETHING_NEW", CheckStatusState::Pending),
        ] {
            let checks = checks_of(json!({ "state": state, "contexts": { "nodes": [] } })).unwrap();
            assert_eq!(checks.state, expected, "{state}");
            assert!(checks.checks.is_empty());
        }
        let no_state = checks_of(json!({ "contexts": null })).unwrap();
        assert_eq!(no_state.state, CheckStatusState::Pending);
    }

    #[test]
    fn no_rollup_or_no_commit_means_no_status_checks() {
        assert_eq!(checks_of(Value::Null), None);
        let no_commits = single_pr(json!({ "commits": { "nodes": [] } }));
        assert_eq!(no_commits.status_checks, None);
        let null_commit = single_pr(json!({ "commits": { "nodes": [null] } }));
        assert_eq!(null_commit.status_checks, None);
    }

    #[test]
    fn status_contexts_become_check_runs() {
        let contexts: Vec<Value> = ["SUCCESS", "FAILURE", "ERROR", "PENDING", "EXPECTED", "NEW"]
            .iter()
            .map(|state| json!({ "__typename": "StatusContext", "context": format!("ci/{state}"), "state": state }))
            .collect();
        let checks = checks_of(json!({ "state": "PENDING", "contexts": { "nodes": contexts } }))
            .unwrap()
            .checks;
        let actual: Vec<(&str, CheckRunStatus, Option<CheckRunConclusion>)> = checks
            .iter()
            .map(|c| (c.name.as_str(), c.status.clone(), c.conclusion.clone()))
            .collect();
        assert_eq!(
            actual,
            vec![
                (
                    "ci/SUCCESS",
                    CheckRunStatus::Completed,
                    Some(CheckRunConclusion::Success)
                ),
                (
                    "ci/FAILURE",
                    CheckRunStatus::Completed,
                    Some(CheckRunConclusion::Failure)
                ),
                (
                    "ci/ERROR",
                    CheckRunStatus::Completed,
                    Some(CheckRunConclusion::Failure)
                ),
                ("ci/PENDING", CheckRunStatus::InProgress, None),
                ("ci/EXPECTED", CheckRunStatus::Completed, None),
                ("ci/NEW", CheckRunStatus::Completed, None),
            ]
        );
    }

    #[test]
    fn check_runs_are_lowercased_and_unknown_nodes_skipped() {
        let checks = checks_of(json!({
            "state": "SUCCESS",
            "contexts": { "nodes": [
                { "__typename": "CheckRun", "name": "build", "status": "COMPLETED", "conclusion": "SUCCESS" },
                { "__typename": "CheckRun", "name": "lint", "status": "IN_PROGRESS", "conclusion": null },
                { "__typename": "CheckRun", "name": "gate", "status": "WAITING" },
                { "__typename": "CheckRun", "name": "boot", "status": "COMPLETED", "conclusion": "STARTUP_FAILURE" },
                {},
                null
            ] }
        }))
        .unwrap()
        .checks;
        assert_eq!(
            checks,
            vec![
                CheckRun {
                    name: "build".to_owned(),
                    status: CheckRunStatus::Completed,
                    conclusion: Some(CheckRunConclusion::Success),
                },
                CheckRun {
                    name: "lint".to_owned(),
                    status: CheckRunStatus::InProgress,
                    conclusion: None,
                },
                CheckRun {
                    name: "gate".to_owned(),
                    status: CheckRunStatus::Other("waiting".to_owned()),
                    conclusion: None,
                },
                CheckRun {
                    name: "boot".to_owned(),
                    status: CheckRunStatus::Completed,
                    conclusion: Some(CheckRunConclusion::Other("startup_failure".to_owned())),
                },
            ]
        );
    }

    #[test]
    fn errors_in_the_response_are_returned() {
        assert_eq!(
            parse_pull_requests(r#"{"message":"Bad credentials"}"#),
            Err(GitHubError::Unauthorized)
        );
        assert!(matches!(
            parse_pull_requests(r#"{"data":{"repo_0":null},"errors":[{"type":"NOT_FOUND"}]}"#),
            Err(GitHubError::Other(OtherError::GraphQl { .. }))
        ));
        assert!(matches!(
            parse_pull_requests("<html>"),
            Err(GitHubError::Other(OtherError::InvalidResponse { .. }))
        ));
        assert!(matches!(
            parse_pull_requests(
                r#"{"data":{"repo_0":{"pullRequests":{"nodes":[{"number":"x"}]}}}}"#
            ),
            Err(GitHubError::Other(OtherError::InvalidResponse { .. }))
        ));
    }
}
