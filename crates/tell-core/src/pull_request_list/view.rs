//! PR の一覧を、画面に並べる行にする（表示の決め方）。
//!
//! Electron 版の `pull-requests-panel.tsx`（リポジトリの見出し）、`pull-request-tree-view.tsx`
//! （5 段までのインデントと左の線）、`pull-request-view.tsx`（PR のカードのアイコン・色・相対時刻・
//! レビュアーの絞り込み）を移したもの。Slint は部品を入れ子に繰り返せないため、ツリーを深さ付きの
//! 行の並びにする。文言は画面の側で作るので、ここでは種類と値を返す。

use std::collections::HashMap;

use crate::github::{
    CheckRun, CheckRunConclusion, CheckRunStatus, PullRequest, PullRequestUser, ReviewStatus,
};
use crate::pull_request_list::list::OwnerGroup;
use crate::pull_request_list::time::{
    RelativeTime, Timestamp, UpdateTimeColor, parse_timestamp, relative_time, update_time_color,
};
use crate::pull_request_list::tree::PullRequestTreeNode;
use crate::pull_request_priority::Assessment;

/// インデントする深さの上限（Electron 版の `MAX_INDENT_DEPTH`）。それより深い PR は同じ位置に並べる。
pub const MAX_INDENT_DEPTH: usize = 5;

/// 画面の 1 行。
#[derive(Debug, Clone, PartialEq)]
pub enum ListRow {
    /// オーナー / リポジトリの見出し
    Repository(RepositoryHeading),
    /// PR のカード
    PullRequest(Box<PullRequestCard>),
}

/// オーナー / リポジトリの見出し。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryHeading {
    pub owner_login: String,
    /// 無ければ空
    pub owner_avatar_url: String,
    pub repository_name: String,
}

/// チェックのアイコン（Electron 版の `CheckRunStatusIcon`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckIcon {
    /// 実行中・待ち（info の色の回るアイコン）
    Running,
    /// 成功（success の色のチェック）
    Success,
    /// 失敗（error の色の ×）
    Failure,
    /// スキップ・neutral（色の無い ×）
    Skipped,
    /// それ以外（warning の色の …）
    Pending,
}

/// チェックの名前とアイコン。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckView {
    pub name: String,
    pub icon: CheckIcon,
}

/// レビュアーと状態。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewerView {
    pub user: PullRequestUser,
    pub status: ReviewStatus,
    pub comments: u32,
}

/// PR のカード。
#[derive(Debug, Clone, PartialEq)]
pub struct PullRequestCard {
    pub number: u64,
    pub title: String,
    pub html_url: String,
    pub source_branch: String,
    pub target_branch: String,
    pub checks: Vec<CheckView>,
    /// 作成の相対時刻。日時を読めなければ `None`
    pub created: Option<RelativeTime>,
    /// 更新の相対時刻。日時を読めなければ `None`
    pub updated: Option<RelativeTime>,
    pub update_color: UpdateTimeColor,
    pub author: PullRequestUser,
    pub assignees: Vec<PullRequestUser>,
    /// 作成者自身を除いたレビュアー
    pub reviewers: Vec<ReviewerView>,
    /// インデントの段数（0〜[`MAX_INDENT_DEPTH`]）。段ごとに左の線を引く
    pub indent: usize,
    /// 上の行との間まで線をつなぐ段数（`indent` 以下）。それより深い段の線は、この行の上端から引く
    /// （その段の最初の子のため）
    pub connected_levels: usize,
    /// Draft の PR か（#179。カードに Draft のバッジを出す）
    pub is_draft: bool,
    /// AI の判定（#161。緊急度・優先度のバッジと、理由のツールチップを出す）。無ければ `None`
    pub assessment: Option<Assessment>,
}

/// チェックのアイコンを決める。
pub fn check_icon(check: &CheckRun) -> CheckIcon {
    if matches!(
        check.status,
        CheckRunStatus::InProgress | CheckRunStatus::Queued
    ) {
        return CheckIcon::Running;
    }
    match check.conclusion {
        Some(CheckRunConclusion::Success) => CheckIcon::Success,
        Some(CheckRunConclusion::Failure) => CheckIcon::Failure,
        Some(CheckRunConclusion::Skipped | CheckRunConclusion::Neutral) => CheckIcon::Skipped,
        _ => CheckIcon::Pending,
    }
}

/// PR のカードの中身を作る（インデントは 0）。
pub fn pull_request_card(
    pull_request: &PullRequest,
    now: Timestamp,
    utc_offset_seconds: i32,
) -> PullRequestCard {
    let relative =
        |text: &str| parse_timestamp(text).map(|time| relative_time(time, now, utc_offset_seconds));
    PullRequestCard {
        number: pull_request.number,
        title: pull_request.title.clone(),
        html_url: pull_request.html_url.clone(),
        source_branch: pull_request.source_branch.clone(),
        target_branch: pull_request.target_branch.clone(),
        checks: pull_request
            .status_checks
            .iter()
            .flat_map(|checks| &checks.checks)
            .map(|check| CheckView {
                name: check.name.clone(),
                icon: check_icon(check),
            })
            .collect(),
        created: relative(&pull_request.created_at),
        updated: relative(&pull_request.updated_at),
        update_color: update_time_color(&pull_request.updated_at, now),
        author: pull_request.author.clone(),
        assignees: pull_request.assignees.clone(),
        reviewers: pull_request
            .reviewers
            .iter()
            .filter(|reviewer| reviewer.name != pull_request.author.name)
            .map(|reviewer| ReviewerView {
                user: PullRequestUser {
                    name: reviewer.name.clone(),
                    html_url: reviewer.html_url.clone(),
                    avatar_url: reviewer.avatar_url.clone(),
                },
                status: reviewer.status,
                comments: reviewer.comments,
            })
            .collect(),
        indent: 0,
        connected_levels: 0,
        is_draft: pull_request.is_draft,
        assessment: None,
    }
}

/// グループ化した PR を、見出しと PR の行の並びにする。PR はツリーを深さ優先でたどった順に並べる。
pub fn build_rows(groups: &[OwnerGroup], now: Timestamp, utc_offset_seconds: i32) -> Vec<ListRow> {
    build_rows_with_assessments(groups, &HashMap::new(), now, utc_offset_seconds)
}

/// [`build_rows`] に、PR ごとの AI の判定（#161。PR の node ID ごと）を添えたもの。
pub fn build_rows_with_assessments(
    groups: &[OwnerGroup],
    assessments: &HashMap<String, Assessment>,
    now: Timestamp,
    utc_offset_seconds: i32,
) -> Vec<ListRow> {
    let context = RowContext {
        assessments,
        now,
        utc_offset_seconds,
    };
    let mut rows = Vec::new();
    for owner in groups {
        for repository in &owner.repositories {
            rows.push(ListRow::Repository(RepositoryHeading {
                owner_login: owner.owner.login.clone(),
                owner_avatar_url: owner.owner.avatar_url.clone().unwrap_or_default(),
                repository_name: repository.repository.name.clone(),
            }));
            let mut previous_depth = 0;
            for node in &repository.pull_requests {
                push_node(&mut rows, node, 0, &mut previous_depth, &context);
            }
        }
    }
    rows
}

/// 行を作るときに、どの行にも使う値。
struct RowContext<'a> {
    assessments: &'a HashMap<String, Assessment>,
    now: Timestamp,
    utc_offset_seconds: i32,
}

fn push_node(
    rows: &mut Vec<ListRow>,
    node: &PullRequestTreeNode,
    depth: usize,
    previous_depth: &mut usize,
    context: &RowContext<'_>,
) {
    let mut card = pull_request_card(&node.pull_request, context.now, context.utc_offset_seconds);
    card.assessment = context.assessments.get(&node.pull_request.id).cloned();
    card.indent = depth.min(MAX_INDENT_DEPTH);
    // 深さ k の段の線は、k-1 の深さの PR の子の並びの左にある。上の行がその並びの中（深さ k 以上）
    // なら、線を上の行までつなぐ
    card.connected_levels = (*previous_depth).min(card.indent);
    rows.push(ListRow::PullRequest(Box::new(card)));
    *previous_depth = depth;
    for child in &node.children {
        push_node(rows, child, depth + 1, previous_depth, context);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::{PullRequestReviewer, StatusChecks};
    use crate::pull_request_list::list::group_pull_requests;
    use crate::pull_request_list::test_support::{pull_request, user};
    use crate::pull_request_list::time::RelativeTimeKind;

    fn check(status: &str, conclusion: Option<&str>) -> CheckRun {
        CheckRun {
            name: "ci".into(),
            status: CheckRunStatus::from(status.to_owned()),
            conclusion: conclusion.map(|value| CheckRunConclusion::from(value.to_owned())),
        }
    }

    #[test]
    fn check_icons_follow_status_then_conclusion() {
        assert_eq!(check_icon(&check("in_progress", None)), CheckIcon::Running);
        assert_eq!(check_icon(&check("queued", None)), CheckIcon::Running);
        // 実行中なら結果より先に見る
        assert_eq!(
            check_icon(&check("in_progress", Some("failure"))),
            CheckIcon::Running
        );
        assert_eq!(
            check_icon(&check("completed", Some("success"))),
            CheckIcon::Success
        );
        assert_eq!(
            check_icon(&check("completed", Some("failure"))),
            CheckIcon::Failure
        );
        assert_eq!(
            check_icon(&check("completed", Some("skipped"))),
            CheckIcon::Skipped
        );
        assert_eq!(
            check_icon(&check("completed", Some("neutral"))),
            CheckIcon::Skipped
        );
        assert_eq!(
            check_icon(&check("completed", Some("cancelled"))),
            CheckIcon::Pending
        );
        assert_eq!(
            check_icon(&check("completed", Some("timed_out"))),
            CheckIcon::Pending
        );
        assert_eq!(check_icon(&check("completed", None)), CheckIcon::Pending);
        assert_eq!(check_icon(&check("waiting", None)), CheckIcon::Pending);
    }

    fn reviewer(name: &str, status: ReviewStatus, comments: u32) -> PullRequestReviewer {
        PullRequestReviewer {
            name: name.into(),
            html_url: format!("https://github.com/{name}"),
            avatar_url: String::new(),
            comments,
            status,
        }
    }

    #[test]
    fn card_hides_the_author_from_reviewers() {
        let mut pr = pull_request("1", "feature", "main", "app");
        pr.author = user("alice");
        pr.reviewers = vec![
            reviewer("alice", ReviewStatus::Commented, 3),
            reviewer("bob", ReviewStatus::Approved, 1),
        ];
        let card = pull_request_card(&pr, 0, 0);
        assert_eq!(card.reviewers.len(), 1);
        assert_eq!(card.reviewers[0].user.name, "bob");
        assert_eq!(card.reviewers[0].status, ReviewStatus::Approved);
        assert_eq!(card.reviewers[0].comments, 1);
    }

    #[test]
    fn card_tells_whether_the_pull_request_is_a_draft() {
        let ready = pull_request("1", "feature", "main", "app");
        assert!(!pull_request_card(&ready, 0, 0).is_draft);
        let mut draft = pull_request("2", "feature", "main", "app");
        draft.is_draft = true;
        assert!(pull_request_card(&draft, 0, 0).is_draft);
    }

    #[test]
    fn cards_carry_their_assessment_including_children() {
        use crate::pull_request_priority::{Priority, Urgency};
        // main ← 1 ← 2、3 は判定が無い
        let groups = group_pull_requests(vec![
            pull_request("1", "b1", "main", "app"),
            pull_request("2", "b2", "b1", "app"),
            pull_request("3", "b3", "main", "app"),
        ]);
        let urgent = Assessment {
            urgency: Urgency::Urgent,
            priority: Priority::High,
            reason: "Hotfix".to_owned(),
        };
        let low = Assessment {
            urgency: Urgency::Normal,
            priority: Priority::Low,
            reason: "Draft".to_owned(),
        };
        let assessments = HashMap::from([
            ("1".to_owned(), low.clone()),
            ("2".to_owned(), urgent.clone()),
        ]);
        let cards: Vec<(String, Option<Assessment>)> =
            build_rows_with_assessments(&groups, &assessments, 0, 0)
                .into_iter()
                .filter_map(|row| match row {
                    ListRow::PullRequest(card) => Some((card.title, card.assessment)),
                    ListRow::Repository(_) => None,
                })
                .collect();
        assert_eq!(
            cards,
            [
                ("1".to_owned(), Some(low)),
                ("2".to_owned(), Some(urgent)),
                ("3".to_owned(), None),
            ]
        );
        // 判定を渡さなければ、どのカードにも無い
        assert!(build_rows(&groups, 0, 0).iter().all(|row| match row {
            ListRow::PullRequest(card) => card.assessment.is_none(),
            ListRow::Repository(_) => true,
        }));
    }

    #[test]
    fn stacked_draft_pull_requests_stay_drafts_in_the_tree() {
        // main ← 1（Draft ではない）← 2（Draft）
        let mut child = pull_request("2", "b2", "b1", "app");
        child.is_draft = true;
        let groups = group_pull_requests(vec![pull_request("1", "b1", "main", "app"), child]);
        let drafts: Vec<(String, usize, bool)> = build_rows(&groups, 0, 0)
            .iter()
            .filter_map(|row| match row {
                ListRow::PullRequest(card) => {
                    Some((card.title.clone(), card.indent, card.is_draft))
                }
                ListRow::Repository(_) => None,
            })
            .collect();
        assert_eq!(
            drafts,
            [("1".to_owned(), 0, false), ("2".to_owned(), 1, true)]
        );
    }

    #[test]
    fn card_has_relative_times_and_update_color() {
        let mut pr = pull_request("7", "feature", "main", "app");
        pr.created_at = "2026-01-01T00:00:00Z".into();
        pr.updated_at = "2026-01-03T00:00:00Z".into();
        let now = parse_timestamp("2026-01-03T00:30:00Z").unwrap();
        let card = pull_request_card(&pr, now, 0);
        assert_eq!(card.number, 7);
        assert_eq!(card.created.unwrap().to_english(), "2 days ago");
        assert_eq!(card.updated.unwrap().kind, RelativeTimeKind::Minutes);
        assert_eq!(card.update_color, UpdateTimeColor::Success);
    }

    #[test]
    fn card_with_unreadable_dates_has_no_relative_time() {
        let mut pr = pull_request("1", "feature", "main", "app");
        pr.created_at = "unknown".into();
        pr.updated_at = String::new();
        let card = pull_request_card(&pr, 0, 0);
        assert_eq!(card.created, None);
        assert_eq!(card.updated, None);
        assert_eq!(card.update_color, UpdateTimeColor::Critical);
    }

    #[test]
    fn card_lists_checks_in_order() {
        let mut pr = pull_request("1", "feature", "main", "app");
        let card = pull_request_card(&pr, 0, 0);
        assert!(card.checks.is_empty());
        pr.status_checks = Some(StatusChecks {
            state: crate::github::CheckStatusState::Pending,
            checks: vec![
                CheckRun {
                    name: "build".into(),
                    ..check("completed", Some("success"))
                },
                CheckRun {
                    name: "test".into(),
                    ..check("in_progress", None)
                },
            ],
        });
        let card = pull_request_card(&pr, 0, 0);
        assert_eq!(
            card.checks,
            vec![
                CheckView {
                    name: "build".into(),
                    icon: CheckIcon::Success
                },
                CheckView {
                    name: "test".into(),
                    icon: CheckIcon::Running
                },
            ]
        );
    }

    /// 行を（見出しは "owner/repo"、PR は "id:indent:connected"）の文字にする。
    fn describe(rows: &[ListRow]) -> Vec<String> {
        rows.iter()
            .map(|row| match row {
                ListRow::Repository(heading) => {
                    format!("{}/{}", heading.owner_login, heading.repository_name)
                }
                ListRow::PullRequest(card) => {
                    format!("{}:{}:{}", card.title, card.indent, card.connected_levels)
                }
            })
            .collect()
    }

    #[test]
    fn rows_have_a_heading_per_repository() {
        let mut other = pull_request("3", "c", "main", "api");
        other.owner.login = "org".into();
        let groups = group_pull_requests(vec![
            pull_request("1", "a", "main", "app"),
            other,
            pull_request("2", "b", "main", "app"),
        ]);
        let rows = build_rows(&groups, 0, 0);
        assert_eq!(
            describe(&rows),
            ["owner/app", "1:0:0", "2:0:0", "org/api", "3:0:0"]
        );
    }

    #[test]
    fn stacked_pull_requests_are_indented_with_connected_lines() {
        // main ← 1 ← 2 ← 3、1 ← 4、main ← 5
        let groups = group_pull_requests(vec![
            pull_request("1", "b1", "main", "app"),
            pull_request("2", "b2", "b1", "app"),
            pull_request("3", "b3", "b2", "app"),
            pull_request("4", "b4", "b1", "app"),
            pull_request("5", "b5", "main", "app"),
        ]);
        let rows = build_rows(&groups, 0, 0);
        assert_eq!(
            describe(&rows),
            [
                "owner/app",
                "1:0:0",
                // 1 の最初の子: 1 段目の線はこの行から始まる
                "2:1:0",
                // 2 の最初の子: 1 段目は上とつなぎ、2 段目はこの行から
                "3:2:1",
                // 1 の 2 番目の子: 1 段目を上とつなぐ
                "4:1:1",
                "5:0:0",
            ]
        );
    }

    #[test]
    fn indentation_stops_at_the_maximum_depth() {
        let mut prs = vec![pull_request("0", "b0", "main", "app")];
        for depth in 1..=7 {
            prs.push(pull_request(
                &depth.to_string(),
                &format!("b{depth}"),
                &format!("b{}", depth - 1),
                "app",
            ));
        }
        let rows = build_rows(&group_pull_requests(prs), 0, 0);
        assert_eq!(
            describe(&rows),
            [
                "owner/app",
                "0:0:0",
                "1:1:0",
                "2:2:1",
                "3:3:2",
                "4:4:3",
                "5:5:4",
                // 5 段より深い PR は 5 段目に並べ、線は上とつなぐ
                "6:5:5",
                "7:5:5",
            ]
        );
    }

    #[test]
    fn heading_uses_an_empty_avatar_when_missing() {
        let rows = build_rows(
            &group_pull_requests(vec![pull_request("1", "a", "main", "app")]),
            0,
            0,
        );
        let ListRow::Repository(heading) = &rows[0] else {
            panic!("{rows:?}");
        };
        assert_eq!(heading.owner_avatar_url, "");
    }
}
