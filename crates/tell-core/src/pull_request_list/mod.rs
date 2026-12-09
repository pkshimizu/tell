//! PR の一覧のロジック（スタックした PR のツリー、絞り込み、並べ替え、グループ化、時刻の表示、
//! 複数アカウントの結果のまとめ）。
//!
//! Electron 版の `src/renderer/features/github/pull-request-tree.ts`、
//! `pull-requests-panel.tsx`、`pull-request-view.tsx`、`src/renderer/hooks/text.ts`、
//! `src/main/services/github-service.ts` の `getPullRequests` を移したもの。画面（#218）がこれを使う。
//! 画面の状態と遷移は [`screen`]、画面に並べる行は [`view`] にある。
//!
//! 今の時刻やタイムゾーンは引数で受け取り、テストで固定できるようにしている。

pub mod fetch;
pub mod list;
pub mod screen;
pub mod time;
pub mod tree;
pub mod view;

pub use fetch::{AuthFailed, merge_account_results};
pub use list::{
    OwnerGroup, RepositoryGroup, build_pull_request_list, filter_my_pull_requests,
    group_pull_requests, is_my_pull_request, sort_pull_requests,
};
pub use screen::{AutoReload, Content, FetchNotice, FetchTicket, PullRequestScreen};
pub use time::{
    RelativeTime, RelativeTimeKind, Timestamp, UpdateTimeColor, format_date_time, parse_timestamp,
    relative_time, update_time_color,
};
pub use tree::{PullRequestTreeNode, build_pull_request_tree};

#[cfg(test)]
pub(crate) mod test_support {
    use crate::github::{Owner, PullRequest, PullRequestUser, Repository};

    /// テスト用の PR。Electron 版の `pull-request-tree.test.ts` の `createPullRequest` と同じ形。
    pub fn pull_request(
        id: &str,
        source_branch: &str,
        target_branch: &str,
        repository_name: &str,
    ) -> PullRequest {
        PullRequest {
            id: id.to_owned(),
            number: id.parse().unwrap_or(0),
            owner: Owner {
                login: "owner".to_owned(),
                html_url: String::new(),
                avatar_url: None,
            },
            repository: Repository {
                name: repository_name.to_owned(),
                html_url: String::new(),
            },
            author: user("author"),
            assignees: Vec::new(),
            reviewers: Vec::new(),
            title: id.to_owned(),
            html_url: String::new(),
            created_at: "2026-01-01T00:00:00Z".to_owned(),
            updated_at: "2026-01-01T00:00:00Z".to_owned(),
            source_branch: source_branch.to_owned(),
            target_branch: target_branch.to_owned(),
            status_checks: None,
            is_draft: false,
            body: String::new(),
            review_comments: Vec::new(),
        }
    }

    pub fn user(name: &str) -> PullRequestUser {
        PullRequestUser {
            name: name.to_owned(),
            html_url: String::new(),
            avatar_url: String::new(),
        }
    }

    pub fn ids(pull_requests: &[PullRequest]) -> Vec<&str> {
        pull_requests.iter().map(|pr| pr.id.as_str()).collect()
    }
}
