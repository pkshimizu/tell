//! 架空の PR のデータ。個人の情報は含まない（名前もアバターも架空のもの）。

use crate::tree::TreeItem;

/// アバターの URL の型。`{seed}` を利用者の名前に置き換える。
/// 環境変数 `TELL_SPIKE_AVATAR_URL` で差し替えられる（README を参照）。
pub const DEFAULT_AVATAR_URL_TEMPLATE: &str =
    "https://api.dicebear.com/9.x/identicon/png?seed={seed}&size=64";

/// 「自分」として扱う利用者（Only my PRs の絞り込みに使う）。
pub const ME: usize = 0;

const USER_NAMES: [&str; 14] = [
    "sample-me",
    "sample-aoi",
    "sample-ren",
    "sample-haru",
    "sample-mio",
    "sample-sora",
    "sample-yuki",
    "sample-kai",
    "sample-nao",
    "sample-rin",
    "sample-taku",
    "sample-emi",
    "sample-bot",
    "sample-team",
];

const REPOSITORIES: [(&str, &str); 5] = [
    ("example-org", "web-console"),
    ("example-org", "api-server"),
    ("example-org", "mobile-app"),
    ("sample-me", "dotfiles"),
    ("another-org", "design-system"),
];

const TITLES: [&str; 16] = [
    "Add pagination to the repository list",
    "Fix crash when the token has expired",
    "Refactor the GraphQL client for better error handling",
    "Update dependencies",
    "アカウントの設定画面に有効期限を表示する",
    "日本語の長いタイトルが折り返されて表示されるかを確かめるための、とても長いタイトルのプルリクエスト",
    "Improve scroll performance of the pull request list with many avatars",
    "Remove unused feature flags",
    "Support dark mode in the settings screen",
    "レビュアーの状態アイコンを見直す",
    "Add retry for rate limited requests",
    "Use the system font on Windows",
    "Speed up the initial loading",
    "テストを追加する",
    "Show CI results for each check run",
    "Introduce stacked pull requests support in the tree view",
];

const CHECK_NAMES: [&str; 6] = [
    "build",
    "lint",
    "test (macos)",
    "test (windows)",
    "typecheck",
    "e2e",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Review {
    Approved,
    ChangesRequested,
    Commented,
    Pending,
    Dismissed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckState {
    Success,
    Failure,
    InProgress,
    Skipped,
    Pending,
}

#[derive(Debug, Clone)]
pub struct FakePullRequest {
    pub id: String,
    pub number: u32,
    pub title: String,
    pub owner: String,
    pub repository: String,
    pub source_branch: String,
    pub target_branch: String,
    pub author: usize,
    pub assignees: Vec<usize>,
    /// (利用者, 状態, コメント数)
    pub reviewers: Vec<(usize, Review, u32)>,
    pub checks: Vec<(String, CheckState)>,
    pub created_minutes_ago: u32,
    pub updated_minutes_ago: u32,
}

impl FakePullRequest {
    pub fn html_url(&self) -> String {
        format!(
            "https://github.com/{}/{}/pull/{}",
            self.owner, self.repository, self.number
        )
    }

    pub fn involves(&self, user: usize) -> bool {
        self.author == user
            || self.assignees.contains(&user)
            || self
                .reviewers
                .iter()
                .any(|(reviewer, _, _)| *reviewer == user)
    }

    pub fn users(&self) -> impl Iterator<Item = usize> + '_ {
        std::iter::once(self.author)
            .chain(self.assignees.iter().copied())
            .chain(self.reviewers.iter().map(|(user, _, _)| *user))
    }
}

impl TreeItem for FakePullRequest {
    fn id(&self) -> &str {
        &self.id
    }
    fn repository_key(&self) -> String {
        format!("{}/{}", self.owner, self.repository)
    }
    fn source_branch(&self) -> &str {
        &self.source_branch
    }
    fn target_branch(&self) -> &str {
        &self.target_branch
    }
}

pub fn user_name(user: usize) -> &'static str {
    USER_NAMES[user % USER_NAMES.len()]
}

pub fn user_url(user: usize) -> String {
    format!("https://github.com/{}", user_name(user))
}

pub fn avatar_url(template: &str, user: usize) -> String {
    template.replace("{seed}", user_name(user))
}

/// 決まった順に値を出す簡単な乱数（毎回同じデータにするため）。
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, max: u64) -> usize {
        (self.next() % max) as usize
    }
}

/// 架空の PR を `count` 件作る。各リポジトリにスタックした PR の列（最も深いもので 7 段）を含める。
pub fn generate(count: usize) -> Vec<FakePullRequest> {
    let mut random = Random(0x5eed_1234_abcd_0001);
    let mut pull_requests = Vec::with_capacity(count);
    // 各リポジトリで、直前の PR の source ブランチを target にする「スタック」の長さ
    let stack_lengths = [8usize, 3, 2, 1, 4, 1, 1, 2];

    let mut number = 100;
    let mut stack_index = 0;
    while pull_requests.len() < count {
        let (owner, repository) = REPOSITORIES[pull_requests.len() % REPOSITORIES.len()];
        let length = stack_lengths[stack_index % stack_lengths.len()];
        stack_index += 1;
        let mut target = "main".to_string();
        for _ in 0..length {
            if pull_requests.len() >= count {
                break;
            }
            number += 1;
            let source = format!("feature/{number}-change");
            let author = 1 + random.below(USER_NAMES.len() as u64 - 3);
            let author = if random.below(5) == 0 { ME } else { author };
            let mut assignees: Vec<usize> = (0..random.below(3))
                .map(|_| random.below(USER_NAMES.len() as u64 - 1))
                .filter(|user| *user != author)
                .collect();
            assignees.sort();
            assignees.dedup();
            let mut reviewers = Vec::new();
            for _ in 0..random.below(5) {
                let user = random.below(USER_NAMES.len() as u64);
                if user == author || reviewers.iter().any(|(u, _, _)| *u == user) {
                    continue;
                }
                let review = match random.below(5) {
                    0 => Review::Approved,
                    1 => Review::ChangesRequested,
                    2 => Review::Commented,
                    3 => Review::Pending,
                    _ => Review::Dismissed,
                };
                reviewers.push((user, review, random.below(6) as u32));
            }
            let checks = CHECK_NAMES
                .iter()
                .take(random.below(CHECK_NAMES.len() as u64 + 1))
                .map(|name| {
                    let state = match random.below(8) {
                        0 => CheckState::Failure,
                        1 => CheckState::InProgress,
                        2 => CheckState::Skipped,
                        3 => CheckState::Pending,
                        _ => CheckState::Success,
                    };
                    (name.to_string(), state)
                })
                .collect();
            let updated = [5u32, 30, 120, 600, 2000, 5000, 20000][random.below(7)];
            pull_requests.push(FakePullRequest {
                id: format!("PR_{owner}_{repository}_{number}"),
                number,
                title: TITLES[random.below(TITLES.len() as u64)].to_string(),
                owner: owner.to_string(),
                repository: repository.to_string(),
                source_branch: source.clone(),
                target_branch: target,
                author,
                assignees,
                reviewers,
                checks,
                created_minutes_ago: updated + random.below(30000) as u32,
                updated_minutes_ago: updated,
            });
            target = source;
        }
    }
    pull_requests
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{MAX_INDENT_DEPTH, flatten_tree};

    #[test]
    fn 指定した件数を作る() {
        assert_eq!(generate(100).len(), 100);
        assert_eq!(generate(3).len(), 3);
    }

    #[test]
    fn 番号とidは重ならない() {
        let items = generate(100);
        let mut ids: Vec<&str> = items.iter().map(|pr| pr.id.as_str()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), items.len());
    }

    #[test]
    fn インデントの上限を超えるスタックを含む() {
        let items = generate(100);
        let rows = flatten_tree(&items);
        assert!(rows.iter().any(|row| row.depth > MAX_INDENT_DEPTH));
    }

    #[test]
    fn assigneesは重ならない() {
        for pr in generate(100) {
            let mut assignees = pr.assignees.clone();
            assignees.dedup();
            assert_eq!(assignees, pr.assignees);
        }
    }

    #[test]
    fn 作成者自身はレビュアーに入れない() {
        for pr in generate(100) {
            assert!(pr.reviewers.iter().all(|(user, _, _)| *user != pr.author));
        }
    }
}
