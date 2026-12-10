//! 取得した PR のスナップショットの、前回と比べた変化と、履歴を残す上限（#160）。
//!
//! 保存（SQLite）は tell-app の `snapshot_store` が行う。ここでは、保存の前後で使う決まり
//! （同じ PR をまとめる・前回との違いを取り出す・古い履歴を消す境目）だけを持つ。

use std::collections::{HashMap, HashSet};

use crate::github::{
    CheckRun, CheckRunConclusion, CheckRunStatus, CheckStatusState, PullRequest, ReviewStatus,
};
use crate::pull_request_list::Timestamp;

/// 履歴を残す期間（日）。最後に取得で確かめた日時がこれより古いスナップショットを消す。
///
/// 前回と比べる・経緯をたどる（#161）には数週間あれば足り、閉じた PR の履歴がいつまでも残らない
/// ように 30 日にする。
pub const RETENTION_DAYS: i64 = 30;

/// 1 つの PR について残すスナップショットの数の上限。新しいものから数えて、これを超えた分を消す。
///
/// スナップショットは内容が変わったときだけ増えるので、30 日の中で 100 回を超えて変わる PR は
/// まれ。CI の再実行を繰り返す PR などで、ファイルが大きくなり続けないための歯止めにする。
pub const MAX_SNAPSHOTS_PER_PULL_REQUEST: usize = 100;

const DAY_MILLIS: i64 = 24 * 60 * 60 * 1000;

/// これより前に最後に確かめたスナップショットを消す、という境目の日時（UNIX 時間のミリ秒）。
pub fn retention_cutoff(now: Timestamp) -> Timestamp {
    now.saturating_sub(RETENTION_DAYS * DAY_MILLIS)
}

/// 1 回の取得の PR から、同じ PR（node ID が同じもの）を 1 つにまとめる。
///
/// 複数のアカウントで同じリポジトリを登録していると、同じ PR が複数回届く。先に届いたものを残し、
/// 届いた順を保つ。
pub fn unique_pull_requests<'a>(
    pull_requests: impl IntoIterator<Item = &'a PullRequest>,
) -> Vec<&'a PullRequest> {
    let mut seen = HashSet::new();
    pull_requests
        .into_iter()
        .filter(|pull_request| seen.insert(pull_request.id.as_str()))
        .collect()
}

/// 1 つのチェックの状態（進み具合と結果）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRunState {
    pub status: CheckRunStatus,
    pub conclusion: Option<CheckRunConclusion>,
}

impl From<&CheckRun> for CheckRunState {
    fn from(check: &CheckRun) -> Self {
        Self {
            status: check.status.clone(),
            conclusion: check.conclusion.clone(),
        }
    }
}

/// 前回のスナップショットと比べた、1 つの変化。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PullRequestChange {
    /// 前回のスナップショットが無い（初めて取得した PR）
    Opened,
    /// タイトルが変わった
    TitleChanged { from: String, to: String },
    /// Draft になった（`true`）・Ready for review になった（`false`）
    DraftChanged { is_draft: bool },
    /// レビュアーが加わった（レビューの依頼・初めてのレビュー）
    ReviewerAdded {
        reviewer: String,
        status: ReviewStatus,
    },
    /// レビュアーがいなくなった（レビューの依頼の取り消しなど）
    ReviewerRemoved { reviewer: String },
    /// レビュアーの状態が変わった（承認・変更の依頼など）
    ReviewStatusChanged {
        reviewer: String,
        from: ReviewStatus,
        to: ReviewStatus,
    },
    /// レビュアーの本文のあるレビューが増えた（`added` は増えた数）
    ReviewCommentsAdded { reviewer: String, added: u32 },
    /// CI の集約の状態が変わった（`None` はチェックが無い）
    CheckStateChanged {
        from: Option<CheckStatusState>,
        to: Option<CheckStatusState>,
    },
    /// 1 つのチェックの状態が変わった（`from` が `None` は新しいチェック、`to` が `None` は消えたチェック）
    CheckRunChanged {
        name: String,
        from: Option<CheckRunState>,
        to: Option<CheckRunState>,
    },
}

/// 1 つの PR の、前回と比べた変化。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequestChanges {
    /// GitHub の node ID
    pub pull_request_id: String,
    pub owner: String,
    pub repository: String,
    pub number: u64,
    pub changes: Vec<PullRequestChange>,
}

impl PullRequestChanges {
    /// `previous`（前回のスナップショット。無ければ `None`）と `current` を比べる。
    pub fn between(previous: Option<&PullRequest>, current: &PullRequest) -> Self {
        Self {
            pull_request_id: current.id.clone(),
            owner: current.owner.login.clone(),
            repository: current.repository.name.clone(),
            number: current.number,
            changes: changes(previous, current),
        }
    }
}

/// `previous`（前回のスナップショット。無ければ `None`）から `current` への変化を、次の順で並べる:
/// タイトル・Draft・レビュー（`current` のレビュアーの順、いなくなったレビュアーは前回の順）・
/// CI の集約・チェック（`current` の順、消えたチェックは前回の順）。
///
/// 同じ名前のレビュアーが複数いるときは最初の 1 人で比べる。同じ名前のチェック（matrix など）は、
/// 名前ごとに現れた順で組にして比べる。
pub fn changes(previous: Option<&PullRequest>, current: &PullRequest) -> Vec<PullRequestChange> {
    let Some(previous) = previous else {
        return vec![PullRequestChange::Opened];
    };
    let mut changes = Vec::new();
    if previous.title != current.title {
        changes.push(PullRequestChange::TitleChanged {
            from: previous.title.clone(),
            to: current.title.clone(),
        });
    }
    if previous.is_draft != current.is_draft {
        changes.push(PullRequestChange::DraftChanged {
            is_draft: current.is_draft,
        });
    }
    review_changes(previous, current, &mut changes);
    check_changes(previous, current, &mut changes);
    changes
}

fn review_changes(
    previous: &PullRequest,
    current: &PullRequest,
    changes: &mut Vec<PullRequestChange>,
) {
    let mut before = HashMap::new();
    for reviewer in &previous.reviewers {
        before.entry(reviewer.name.as_str()).or_insert(reviewer);
    }
    let mut compared = HashSet::new();
    for reviewer in &current.reviewers {
        if !compared.insert(reviewer.name.as_str()) {
            continue;
        }
        let Some(old) = before.get(reviewer.name.as_str()) else {
            changes.push(PullRequestChange::ReviewerAdded {
                reviewer: reviewer.name.clone(),
                status: reviewer.status,
            });
            continue;
        };
        if old.status != reviewer.status {
            changes.push(PullRequestChange::ReviewStatusChanged {
                reviewer: reviewer.name.clone(),
                from: old.status,
                to: reviewer.status,
            });
        }
        if reviewer.comments > old.comments {
            changes.push(PullRequestChange::ReviewCommentsAdded {
                reviewer: reviewer.name.clone(),
                added: reviewer.comments - old.comments,
            });
        }
    }
    let mut removed = HashSet::new();
    for reviewer in &previous.reviewers {
        let name = reviewer.name.as_str();
        if !compared.contains(name) && removed.insert(name) {
            changes.push(PullRequestChange::ReviewerRemoved {
                reviewer: reviewer.name.clone(),
            });
        }
    }
}

fn check_changes(
    previous: &PullRequest,
    current: &PullRequest,
    changes: &mut Vec<PullRequestChange>,
) {
    let state_of = |pull_request: &PullRequest| {
        pull_request
            .status_checks
            .as_ref()
            .map(|checks| checks.state)
    };
    let (from, to) = (state_of(previous), state_of(current));
    if from != to {
        changes.push(PullRequestChange::CheckStateChanged { from, to });
    }

    let before = numbered_checks(previous);
    let after = numbered_checks(current);
    let lookup: HashMap<_, _> = before.iter().map(|(key, check)| (*key, *check)).collect();
    let current_keys: HashSet<_> = after.iter().map(|(key, _)| *key).collect();
    for (key, check) in &after {
        let new = CheckRunState::from(*check);
        match lookup.get(key) {
            Some(old) if CheckRunState::from(*old) == new => {}
            old => changes.push(PullRequestChange::CheckRunChanged {
                name: check.name.clone(),
                from: old.map(|old| CheckRunState::from(*old)),
                to: Some(new),
            }),
        }
    }
    for (key, check) in &before {
        if !current_keys.contains(key) {
            changes.push(PullRequestChange::CheckRunChanged {
                name: check.name.clone(),
                from: Some(CheckRunState::from(*check)),
                to: None,
            });
        }
    }
}

/// チェックに、名前ごとの何番目かを付ける（同じ名前のチェックを組にするため）。
fn numbered_checks(pull_request: &PullRequest) -> Vec<((&str, usize), &CheckRun)> {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    pull_request
        .status_checks
        .iter()
        .flat_map(|checks| &checks.checks)
        .map(|check| {
            let count = counts.entry(check.name.as_str()).or_default();
            let index = *count;
            *count += 1;
            ((check.name.as_str(), index), check)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::{Owner, PullRequestReviewer, PullRequestUser, Repository, StatusChecks};

    fn user(name: &str) -> PullRequestUser {
        PullRequestUser {
            name: name.to_owned(),
            html_url: format!("https://github.com/{name}"),
            avatar_url: String::new(),
        }
    }

    fn pull_request(id: &str) -> PullRequest {
        PullRequest {
            id: id.to_owned(),
            number: 1,
            owner: Owner {
                login: "octo".to_owned(),
                html_url: "https://github.com/octo".to_owned(),
                avatar_url: None,
            },
            repository: Repository {
                name: "tell".to_owned(),
                html_url: "https://github.com/octo/tell".to_owned(),
            },
            author: user("alice"),
            assignees: Vec::new(),
            reviewers: Vec::new(),
            title: "Add a feature".to_owned(),
            html_url: "https://github.com/octo/tell/pull/1".to_owned(),
            created_at: "2026-12-01T00:00:00Z".to_owned(),
            updated_at: "2026-12-01T00:00:00Z".to_owned(),
            source_branch: "feature".to_owned(),
            target_branch: "main".to_owned(),
            status_checks: None,
            is_draft: false,
            body: String::new(),
            review_comments: Vec::new(),
        }
    }

    fn reviewer(name: &str, status: ReviewStatus, comments: u32) -> PullRequestReviewer {
        PullRequestReviewer {
            name: name.to_owned(),
            html_url: String::new(),
            avatar_url: String::new(),
            comments,
            status,
        }
    }

    fn check(name: &str, status: &str, conclusion: Option<&str>) -> CheckRun {
        CheckRun {
            name: name.to_owned(),
            status: CheckRunStatus::from(status.to_owned()),
            conclusion: conclusion.map(|value| CheckRunConclusion::from(value.to_owned())),
        }
    }

    fn checks(state: CheckStatusState, checks: Vec<CheckRun>) -> Option<StatusChecks> {
        Some(StatusChecks { state, checks })
    }

    fn state(status: &str, conclusion: Option<&str>) -> CheckRunState {
        CheckRunState::from(&check("", status, conclusion))
    }

    #[test]
    fn first_snapshot_is_opened() {
        assert_eq!(
            changes(None, &pull_request("a")),
            [PullRequestChange::Opened]
        );
    }

    #[test]
    fn same_snapshot_has_no_changes() {
        let mut current = pull_request("a");
        current.reviewers = vec![reviewer("bob", ReviewStatus::Pending, 0)];
        current.status_checks = checks(
            CheckStatusState::Success,
            vec![check("build", "completed", Some("success"))],
        );
        assert_eq!(changes(Some(&current.clone()), &current), []);
    }

    #[test]
    fn fields_not_compared_do_not_make_changes() {
        let previous = pull_request("a");
        let mut current = previous.clone();
        current.updated_at = "2026-12-02T00:00:00Z".to_owned();
        current.assignees = vec![user("carol")];
        assert_eq!(changes(Some(&previous), &current), []);
    }

    #[test]
    fn title_and_draft_changes() {
        let mut previous = pull_request("a");
        previous.is_draft = true;
        let mut current = pull_request("a");
        current.title = "Add a better feature".to_owned();
        assert_eq!(
            changes(Some(&previous), &current),
            [
                PullRequestChange::TitleChanged {
                    from: "Add a feature".to_owned(),
                    to: "Add a better feature".to_owned(),
                },
                PullRequestChange::DraftChanged { is_draft: false },
            ]
        );
        assert_eq!(
            changes(Some(&current), &previous),
            [
                PullRequestChange::TitleChanged {
                    from: "Add a better feature".to_owned(),
                    to: "Add a feature".to_owned(),
                },
                PullRequestChange::DraftChanged { is_draft: true },
            ]
        );
    }

    #[test]
    fn reviewer_added_removed_and_changed() {
        let mut previous = pull_request("a");
        previous.reviewers = vec![
            reviewer("bob", ReviewStatus::Pending, 0),
            reviewer("carol", ReviewStatus::Commented, 1),
            reviewer("dave", ReviewStatus::Pending, 0),
        ];
        let mut current = pull_request("a");
        current.reviewers = vec![
            reviewer("erin", ReviewStatus::Pending, 0),
            reviewer("bob", ReviewStatus::Approved, 0),
            reviewer("carol", ReviewStatus::ChangesRequested, 3),
        ];
        assert_eq!(
            changes(Some(&previous), &current),
            [
                PullRequestChange::ReviewerAdded {
                    reviewer: "erin".to_owned(),
                    status: ReviewStatus::Pending,
                },
                PullRequestChange::ReviewStatusChanged {
                    reviewer: "bob".to_owned(),
                    from: ReviewStatus::Pending,
                    to: ReviewStatus::Approved,
                },
                PullRequestChange::ReviewStatusChanged {
                    reviewer: "carol".to_owned(),
                    from: ReviewStatus::Commented,
                    to: ReviewStatus::ChangesRequested,
                },
                PullRequestChange::ReviewCommentsAdded {
                    reviewer: "carol".to_owned(),
                    added: 2,
                },
                PullRequestChange::ReviewerRemoved {
                    reviewer: "dave".to_owned(),
                },
            ]
        );
    }

    #[test]
    fn fewer_review_comments_are_not_a_change() {
        let mut previous = pull_request("a");
        previous.reviewers = vec![reviewer("bob", ReviewStatus::Commented, 3)];
        let mut current = pull_request("a");
        current.reviewers = vec![reviewer("bob", ReviewStatus::Commented, 1)];
        assert_eq!(changes(Some(&previous), &current), []);
    }

    #[test]
    fn duplicate_reviewers_are_compared_once() {
        let mut previous = pull_request("a");
        previous.reviewers = vec![
            reviewer("team", ReviewStatus::Pending, 0),
            reviewer("team", ReviewStatus::Pending, 0),
            reviewer("gone", ReviewStatus::Pending, 0),
            reviewer("gone", ReviewStatus::Pending, 0),
        ];
        let mut current = pull_request("a");
        current.reviewers = vec![
            reviewer("team", ReviewStatus::Approved, 0),
            reviewer("team", ReviewStatus::Pending, 0),
            reviewer("new", ReviewStatus::Pending, 0),
            reviewer("new", ReviewStatus::Pending, 0),
        ];
        assert_eq!(
            changes(Some(&previous), &current),
            [
                PullRequestChange::ReviewStatusChanged {
                    reviewer: "team".to_owned(),
                    from: ReviewStatus::Pending,
                    to: ReviewStatus::Approved,
                },
                PullRequestChange::ReviewerAdded {
                    reviewer: "new".to_owned(),
                    status: ReviewStatus::Pending,
                },
                PullRequestChange::ReviewerRemoved {
                    reviewer: "gone".to_owned(),
                },
            ]
        );
    }

    #[test]
    fn check_state_appears_changes_and_disappears() {
        let none = pull_request("a");
        let mut pending = pull_request("a");
        pending.status_checks = checks(CheckStatusState::Pending, Vec::new());
        let mut failure = pull_request("a");
        failure.status_checks = checks(CheckStatusState::Failure, Vec::new());

        assert_eq!(
            changes(Some(&none), &pending),
            [PullRequestChange::CheckStateChanged {
                from: None,
                to: Some(CheckStatusState::Pending),
            }]
        );
        assert_eq!(
            changes(Some(&pending), &failure),
            [PullRequestChange::CheckStateChanged {
                from: Some(CheckStatusState::Pending),
                to: Some(CheckStatusState::Failure),
            }]
        );
        assert_eq!(
            changes(Some(&failure), &none),
            [PullRequestChange::CheckStateChanged {
                from: Some(CheckStatusState::Failure),
                to: None,
            }]
        );
    }

    #[test]
    fn check_runs_added_changed_and_removed() {
        let mut previous = pull_request("a");
        previous.status_checks = checks(
            CheckStatusState::Pending,
            vec![
                check("build", "in_progress", None),
                check("lint", "completed", Some("success")),
                check("old", "completed", Some("success")),
            ],
        );
        let mut current = pull_request("a");
        current.status_checks = checks(
            CheckStatusState::Pending,
            vec![
                check("test", "queued", None),
                check("build", "completed", Some("failure")),
                check("lint", "completed", Some("success")),
            ],
        );
        assert_eq!(
            changes(Some(&previous), &current),
            [
                PullRequestChange::CheckRunChanged {
                    name: "test".to_owned(),
                    from: None,
                    to: Some(state("queued", None)),
                },
                PullRequestChange::CheckRunChanged {
                    name: "build".to_owned(),
                    from: Some(state("in_progress", None)),
                    to: Some(state("completed", Some("failure"))),
                },
                PullRequestChange::CheckRunChanged {
                    name: "old".to_owned(),
                    from: Some(state("completed", Some("success"))),
                    to: None,
                },
            ]
        );
    }

    #[test]
    fn checks_with_the_same_name_are_paired_in_order() {
        let mut previous = pull_request("a");
        previous.status_checks = checks(
            CheckStatusState::Pending,
            vec![
                check("test", "completed", Some("success")),
                check("test", "in_progress", None),
            ],
        );
        let mut current = pull_request("a");
        current.status_checks = checks(
            CheckStatusState::Failure,
            vec![
                check("test", "completed", Some("success")),
                check("test", "completed", Some("failure")),
                check("test", "queued", None),
            ],
        );
        assert_eq!(
            changes(Some(&previous), &current),
            [
                PullRequestChange::CheckStateChanged {
                    from: Some(CheckStatusState::Pending),
                    to: Some(CheckStatusState::Failure),
                },
                PullRequestChange::CheckRunChanged {
                    name: "test".to_owned(),
                    from: Some(state("in_progress", None)),
                    to: Some(state("completed", Some("failure"))),
                },
                PullRequestChange::CheckRunChanged {
                    name: "test".to_owned(),
                    from: None,
                    to: Some(state("queued", None)),
                },
            ]
        );
        // 減ったときは、後ろのものが消えたことにする
        let removed = changes(Some(&current), &previous);
        assert_eq!(
            removed.last(),
            Some(&PullRequestChange::CheckRunChanged {
                name: "test".to_owned(),
                from: Some(state("queued", None)),
                to: None,
            })
        );
    }

    #[test]
    fn changes_carry_the_pull_request() {
        let mut current = pull_request("node-1");
        current.number = 42;
        let changes = PullRequestChanges::between(None, &current);
        assert_eq!(changes.pull_request_id, "node-1");
        assert_eq!(changes.owner, "octo");
        assert_eq!(changes.repository, "tell");
        assert_eq!(changes.number, 42);
        assert_eq!(changes.changes, [PullRequestChange::Opened]);
    }

    #[test]
    fn unique_pull_requests_keeps_the_first_of_each_id() {
        let mut first = pull_request("a");
        first.title = "first".to_owned();
        let mut duplicate = pull_request("a");
        duplicate.title = "duplicate".to_owned();
        let other = pull_request("b");
        let all = [first, other, duplicate];
        let unique = unique_pull_requests(&all);
        let titles: Vec<_> = unique
            .iter()
            .map(|pull_request| (pull_request.id.as_str(), pull_request.title.as_str()))
            .collect();
        assert_eq!(titles, [("a", "first"), ("b", "Add a feature")]);
        assert!(unique_pull_requests(&[]).is_empty());
    }

    #[test]
    fn retention_cutoff_is_retention_days_before_now() {
        let now = 1_800_000_000_000;
        assert_eq!(retention_cutoff(now), now - 30 * 24 * 60 * 60 * 1000);
        // 桁あふれしない
        assert_eq!(retention_cutoff(i64::MIN), i64::MIN);
    }
}
