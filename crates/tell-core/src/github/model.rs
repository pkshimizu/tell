//! GitHub のデータのモデル。
//!
//! Electron 版の `src/main/models/github.ts` と同じ項目にしている。JSON にするときの名前も同じ
//! （項目は camelCase、状態は snake_case）にして、変換の結果を Electron 版と比べられるようにする。
//! 日時は GitHub の応答の文字列（ISO 8601）のまま持つ。

use serde::{Deserialize, Serialize};

/// トークンの持ち主のアカウント（`GitHubApiAccount`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub login: String,
    pub name: Option<String>,
    pub html_url: String,
    pub avatar_url: String,
}

/// リポジトリのオーナー（`GitHubApiOwner`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Owner {
    pub login: String,
    pub html_url: String,
    /// Electron 版の型は `string | null` だが、変換では無いときに空の文字列を入れている。
    pub avatar_url: Option<String>,
}

/// リポジトリ（`GitHubApiRepository`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Repository {
    pub name: String,
    pub html_url: String,
}

/// PR の作成者・担当者（`GitHubApiPullRequestAuthor` / `GitHubApiPullRequestAssignee`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullRequestUser {
    pub name: String,
    pub html_url: String,
    pub avatar_url: String,
}

/// PR の作成者（`GitHubApiPullRequestAuthor`）。
pub type PullRequestAuthor = PullRequestUser;
/// PR の担当者（`GitHubApiPullRequestAssignee`）。
pub type PullRequestAssignee = PullRequestUser;

/// レビュアーの状態（`GitHubApiPullRequestStatus`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewStatus {
    Approved,
    ChangesRequested,
    Commented,
    Pending,
    Dismissed,
}

/// PR のレビュアー（`GitHubApiPullRequestReviewer`）。チームのレビュー依頼も入る。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullRequestReviewer {
    /// ユーザーはログイン名、チームはチームの名前
    pub name: String,
    pub html_url: String,
    pub avatar_url: String,
    /// 本文のあるレビューの数
    pub comments: u32,
    pub status: ReviewStatus,
}

/// 取る PR の状態（`GitHubPullRequestState`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PullRequestState {
    Open,
    Closed,
}

/// チェックの集約の状態（`GitHubApiCheckStatusState`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatusState {
    Success,
    Failure,
    Pending,
    /// Electron 版の型にあるのでそろえている。今の変換では作らない。
    InProgress,
}

/// チェックの進み具合（`GitHubApiCheckRunStatus`）。
///
/// Electron 版の型は `queued` / `in_progress` / `completed` の 3 つだが、変換では GitHub の値を
/// 小文字にしてそのまま渡しているので、ほかの値（`waiting` など）もそのまま持てるようにする。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum CheckRunStatus {
    Queued,
    InProgress,
    Completed,
    /// 上の 3 つ以外（GitHub の値を小文字にしたもの）
    Other(String),
}

impl From<String> for CheckRunStatus {
    fn from(value: String) -> Self {
        match value.as_str() {
            "queued" => Self::Queued,
            "in_progress" => Self::InProgress,
            "completed" => Self::Completed,
            _ => Self::Other(value),
        }
    }
}

impl From<CheckRunStatus> for String {
    fn from(value: CheckRunStatus) -> Self {
        match value {
            CheckRunStatus::Queued => "queued".to_owned(),
            CheckRunStatus::InProgress => "in_progress".to_owned(),
            CheckRunStatus::Completed => "completed".to_owned(),
            CheckRunStatus::Other(other) => other,
        }
    }
}

/// チェックの結果（`GitHubApiCheckRunConclusion`。`null` は [`Option::None`] で表す）。
///
/// [`CheckRunStatus`] と同じ理由で、型に無い値（`startup_failure` など）もそのまま持てるようにする。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum CheckRunConclusion {
    Success,
    Failure,
    Neutral,
    Cancelled,
    Skipped,
    TimedOut,
    ActionRequired,
    /// 上の値以外（GitHub の値を小文字にしたもの）
    Other(String),
}

impl From<String> for CheckRunConclusion {
    fn from(value: String) -> Self {
        match value.as_str() {
            "success" => Self::Success,
            "failure" => Self::Failure,
            "neutral" => Self::Neutral,
            "cancelled" => Self::Cancelled,
            "skipped" => Self::Skipped,
            "timed_out" => Self::TimedOut,
            "action_required" => Self::ActionRequired,
            _ => Self::Other(value),
        }
    }
}

impl From<CheckRunConclusion> for String {
    fn from(value: CheckRunConclusion) -> Self {
        let text = match value {
            CheckRunConclusion::Success => "success",
            CheckRunConclusion::Failure => "failure",
            CheckRunConclusion::Neutral => "neutral",
            CheckRunConclusion::Cancelled => "cancelled",
            CheckRunConclusion::Skipped => "skipped",
            CheckRunConclusion::TimedOut => "timed_out",
            CheckRunConclusion::ActionRequired => "action_required",
            CheckRunConclusion::Other(other) => return other,
        };
        text.to_owned()
    }
}

/// 本文のあるレビュー（#161。AI に PR の状況を渡すため）。Electron 版には無い。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewComment {
    /// レビューした人のログイン名
    pub author: String,
    /// GitHub のレビューの状態（`APPROVED`・`CHANGES_REQUESTED`・`COMMENTED` など。そのまま持つ）
    pub state: String,
    pub body: String,
}

/// 1 つのチェック（`GitHubApiCheckRun`）。CheckRun も StatusContext もこの形にする。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckRun {
    pub name: String,
    pub status: CheckRunStatus,
    #[serde(default)]
    pub conclusion: Option<CheckRunConclusion>,
}

/// 最新のコミットのチェックの集約（`GitHubApiStatusChecks`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusChecks {
    pub state: CheckStatusState,
    pub checks: Vec<CheckRun>,
}

/// PR（`GitHubApiPullRequest`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullRequest {
    /// GitHub の node ID
    pub id: String,
    pub number: u64,
    pub owner: Owner,
    pub repository: Repository,
    pub author: PullRequestAuthor,
    pub assignees: Vec<PullRequestAssignee>,
    pub reviewers: Vec<PullRequestReviewer>,
    pub title: String,
    pub html_url: String,
    pub created_at: String,
    pub updated_at: String,
    pub source_branch: String,
    pub target_branch: String,
    pub status_checks: Option<StatusChecks>,
    /// Draft の PR か（#179。Electron 版には無い項目なので、無いときは `false` にする）
    #[serde(default)]
    pub is_draft: bool,
    /// PR の説明（#161。Electron 版には無い項目なので、無いときは空にする。空なら JSON に出さない）
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub body: String,
    /// 本文のあるレビュー（古い順。#161。無ければ JSON に出さない）
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub review_comments: Vec<ReviewComment>,
}
