//! 「Only my PRs」の絞り込み、並べ替え、オーナー / リポジトリでのグループ化。
//!
//! Electron 版の `pull-requests-panel.tsx`（`sortPullRequests`・`groupingPullRequests`・
//! `groupedPullRequests`）を移したもの。

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use crate::github::{Owner, PullRequest, Repository};
use crate::pull_request_list::time::parse_timestamp;
use crate::pull_request_list::tree::{PullRequestTreeNode, build_pull_request_tree};
use crate::pull_request_priority::{Assessment, sort_by_assessment};
use crate::settings::{SortKey, SortOrder};

/// 1 つのオーナーの PR。リポジトリは、並べ替えたあとの PR の順で最初に出てきた順に並ぶ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnerGroup {
    pub owner: Owner,
    pub repositories: Vec<RepositoryGroup>,
}

/// 1 つのリポジトリの PR のツリー。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryGroup {
    pub owner: Owner,
    pub repository: Repository,
    pub pull_requests: Vec<PullRequestTreeNode>,
}

/// 登録したアカウント（`my_logins`）が、作成者・assignee・レビュアーのどれかである PR か。
pub fn is_my_pull_request(pull_request: &PullRequest, my_logins: &HashSet<&str>) -> bool {
    my_logins.contains(pull_request.author.name.as_str())
        || pull_request
            .assignees
            .iter()
            .any(|assignee| my_logins.contains(assignee.name.as_str()))
        || pull_request
            .reviewers
            .iter()
            .any(|reviewer| my_logins.contains(reviewer.name.as_str()))
}

/// 「Only my PRs」の絞り込み。登録したアカウントのログイン名（`my_logins`）が、作成者・assignee・
/// レビュアーのどれかである PR だけを、順を保って残す。
pub fn filter_my_pull_requests<S: AsRef<str>>(
    pull_requests: Vec<PullRequest>,
    my_logins: &[S],
) -> Vec<PullRequest> {
    let my_logins: HashSet<&str> = my_logins.iter().map(AsRef::as_ref).collect();
    pull_requests
        .into_iter()
        .filter(|pull_request| is_my_pull_request(pull_request, &my_logins))
        .collect()
}

/// 並べ替える。同じ値の PR は元の順を保つ（昇順でも降順でも）。
///
/// 日時を読めない PR は、読める PR より古いものとして扱う。作成者は、大文字と小文字を区別せずに
/// 比べ、同じなら小文字を先にする（Electron 版の `localeCompare` に合わせたもの）。
pub fn sort_pull_requests(pull_requests: &mut [PullRequest], sort_by: SortKey, order: SortOrder) {
    pull_requests.sort_by(|a, b| {
        let ordering = match sort_by {
            SortKey::CreatedAt => {
                parse_timestamp(&a.created_at).cmp(&parse_timestamp(&b.created_at))
            }
            SortKey::UpdatedAt => {
                parse_timestamp(&a.updated_at).cmp(&parse_timestamp(&b.updated_at))
            }
            SortKey::Author => compare_names(&a.author.name, &b.author.name),
        };
        match order {
            SortOrder::Asc => ordering,
            SortOrder::Desc => ordering.reverse(),
        }
    });
}

/// 名前を、`localeCompare` に近い順で比べる。
///
/// まず大文字と小文字を区別せずに比べ、同じなら前から見て小文字のほうを先にする。それでも同じなら
/// 文字のコードで比べる（全順序にするため）。
fn compare_names(a: &str, b: &str) -> Ordering {
    let lower = |text: &str| {
        text.chars()
            .flat_map(char::to_lowercase)
            .collect::<Vec<_>>()
    };
    lower(a)
        .cmp(&lower(b))
        .then_with(|| {
            a.chars()
                .map(char::is_uppercase)
                .cmp(b.chars().map(char::is_uppercase))
        })
        .then_with(|| a.cmp(b))
}

/// オーナー（ログイン名）とリポジトリ（名前）でまとめ、リポジトリごとに PR のツリーを作る。
///
/// オーナーとリポジトリは、入力の順で最初に出てきた順に並べる。リポジトリの中の PR も入力の順を保つ。
/// オーナーとリポジトリの情報は、そのオーナー / リポジトリの最初の PR のものを使う。
pub fn group_pull_requests(pull_requests: Vec<PullRequest>) -> Vec<OwnerGroup> {
    type Repositories = Vec<(Repository, Vec<PullRequest>)>;
    let mut owners: Vec<(Owner, Repositories)> = Vec::new();
    for pull_request in pull_requests {
        let owner_index = match owners
            .iter()
            .position(|(owner, _)| owner.login == pull_request.owner.login)
        {
            Some(index) => index,
            None => {
                owners.push((pull_request.owner.clone(), Vec::new()));
                owners.len() - 1
            }
        };
        let repositories = &mut owners[owner_index].1;
        let repository_index = match repositories
            .iter()
            .position(|(repository, _)| repository.name == pull_request.repository.name)
        {
            Some(index) => index,
            None => {
                repositories.push((pull_request.repository.clone(), Vec::new()));
                repositories.len() - 1
            }
        };
        repositories[repository_index].1.push(pull_request);
    }

    owners
        .into_iter()
        .map(|(owner, repositories)| OwnerGroup {
            repositories: repositories
                .into_iter()
                .map(|(repository, pull_requests)| RepositoryGroup {
                    owner: owner.clone(),
                    repository,
                    pull_requests: build_pull_request_tree(pull_requests),
                })
                .collect(),
            owner,
        })
        .collect()
}

/// 画面に出す PR の一覧を作る。絞り込み（`only_mine` のとき）→ 並べ替え → AI の判定（#161。
/// `assessments` が空なら何もしない）で緊急 → 優先度の順に並べ直す → グループ化 → ツリーの順。
///
/// AI の判定が同じ PR は、並べ替え（既定は更新日時の新しい順）の順を保つ。
pub fn build_pull_request_list<S: AsRef<str>>(
    pull_requests: Vec<PullRequest>,
    only_mine: bool,
    my_logins: &[S],
    sort_by: SortKey,
    order: SortOrder,
    assessments: &HashMap<String, Assessment>,
) -> Vec<OwnerGroup> {
    let mut pull_requests = if only_mine {
        filter_my_pull_requests(pull_requests, my_logins)
    } else {
        pull_requests
    };
    sort_pull_requests(&mut pull_requests, sort_by, order);
    sort_by_assessment(&mut pull_requests, assessments);
    group_pull_requests(pull_requests)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::{PullRequestReviewer, ReviewStatus};
    use crate::pull_request_list::test_support::{ids, pull_request, user};

    fn pr(id: &str) -> PullRequest {
        pull_request(id, &format!("branch-{id}"), "main", "repository")
    }

    fn reviewer(name: &str) -> PullRequestReviewer {
        PullRequestReviewer {
            name: name.to_owned(),
            html_url: String::new(),
            avatar_url: String::new(),
            comments: 0,
            status: ReviewStatus::Pending,
        }
    }

    fn with_author(mut pull_request: PullRequest, author: &str) -> PullRequest {
        pull_request.author = user(author);
        pull_request
    }

    fn with_dates(mut pull_request: PullRequest, created: &str, updated: &str) -> PullRequest {
        pull_request.created_at = created.to_owned();
        pull_request.updated_at = updated.to_owned();
        pull_request
    }

    fn in_repository(mut pull_request: PullRequest, owner: &str, repository: &str) -> PullRequest {
        pull_request.owner.login = owner.to_owned();
        pull_request.repository.name = repository.to_owned();
        pull_request
    }

    // --- 絞り込み ---

    #[test]
    fn filter_keeps_pull_requests_where_i_am_author_assignee_or_reviewer() {
        let authored = with_author(pr("1"), "me");
        let mut assigned = pr("2");
        assigned.assignees = vec![user("someone"), user("me")];
        let mut reviewing = pr("3");
        reviewing.reviewers = vec![reviewer("me")];
        let mut unrelated = pr("4");
        unrelated.assignees = vec![user("someone")];
        unrelated.reviewers = vec![reviewer("other")];

        let result =
            filter_my_pull_requests(vec![authored, unrelated, assigned, reviewing], &["me"]);
        assert_eq!(ids(&result), vec!["1", "2", "3"]);
    }

    #[test]
    fn filter_matches_any_of_the_registered_accounts() {
        let result = filter_my_pull_requests(
            vec![
                with_author(pr("1"), "work"),
                with_author(pr("2"), "home"),
                with_author(pr("3"), "other"),
            ],
            &["home".to_owned(), "work".to_owned()],
        );
        assert_eq!(ids(&result), vec!["1", "2"]);
    }

    #[test]
    fn filter_without_accounts_keeps_nothing() {
        let result = filter_my_pull_requests(vec![pr("1")], &[] as &[&str]);
        assert!(result.is_empty());
    }

    #[test]
    fn filter_compares_login_names_exactly() {
        // Electron 版と同じく、大文字と小文字を区別する
        let result = filter_my_pull_requests(vec![with_author(pr("1"), "Me")], &["me"]);
        assert!(result.is_empty());
    }

    #[test]
    fn filter_without_assignees_and_reviewers_checks_only_the_author() {
        let result = filter_my_pull_requests(
            vec![with_author(pr("1"), "author"), with_author(pr("2"), "me")],
            &["me"],
        );
        assert_eq!(ids(&result), vec!["2"]);
    }

    // --- 並べ替え ---

    fn dated() -> Vec<PullRequest> {
        vec![
            with_dates(pr("a"), "2026-01-02T00:00:00Z", "2026-01-05T00:00:00Z"),
            with_dates(pr("b"), "2026-01-01T00:00:00Z", "2026-01-06T00:00:00Z"),
            with_dates(pr("c"), "2026-01-03T00:00:00Z", "2026-01-04T00:00:00Z"),
        ]
    }

    #[test]
    fn sorts_by_created_at() {
        let mut list = dated();
        sort_pull_requests(&mut list, SortKey::CreatedAt, SortOrder::Asc);
        assert_eq!(ids(&list), vec!["b", "a", "c"]);
        sort_pull_requests(&mut list, SortKey::CreatedAt, SortOrder::Desc);
        assert_eq!(ids(&list), vec!["c", "a", "b"]);
    }

    #[test]
    fn sorts_by_updated_at() {
        let mut list = dated();
        sort_pull_requests(&mut list, SortKey::UpdatedAt, SortOrder::Asc);
        assert_eq!(ids(&list), vec!["c", "a", "b"]);
        sort_pull_requests(&mut list, SortKey::UpdatedAt, SortOrder::Desc);
        assert_eq!(ids(&list), vec!["b", "a", "c"]);
    }

    #[test]
    fn sorts_dates_by_instant_not_by_text() {
        // 文字列の順と時刻の順が違う（オフセット・ミリ秒つき）
        let mut list = vec![
            with_dates(pr("1"), "2026-01-01T09:00:00+09:00", "2026-01-01T00:00:00Z"),
            with_dates(pr("2"), "2026-01-01T00:30:00.000Z", "2026-01-01T00:00:00Z"),
            with_dates(pr("3"), "2026-01-01T00:00:00.500Z", "2026-01-01T00:00:00Z"),
        ];
        sort_pull_requests(&mut list, SortKey::CreatedAt, SortOrder::Asc);
        assert_eq!(ids(&list), vec!["1", "3", "2"]);
    }

    #[test]
    fn sort_keeps_input_order_for_equal_values_in_both_orders() {
        let mut list = vec![
            with_dates(pr("1"), "2026-01-01T00:00:00Z", "2026-01-01T00:00:00Z"),
            with_dates(pr("2"), "2026-01-02T00:00:00Z", "2026-01-01T00:00:00Z"),
            with_dates(pr("3"), "2026-01-01T00:00:00Z", "2026-01-01T00:00:00Z"),
        ];
        sort_pull_requests(&mut list, SortKey::CreatedAt, SortOrder::Asc);
        assert_eq!(ids(&list), vec!["1", "3", "2"]);
        sort_pull_requests(&mut list, SortKey::CreatedAt, SortOrder::Desc);
        assert_eq!(ids(&list), vec!["2", "1", "3"]);
        sort_pull_requests(&mut list, SortKey::UpdatedAt, SortOrder::Desc);
        assert_eq!(ids(&list), vec!["2", "1", "3"]);
    }

    #[test]
    fn sort_puts_unreadable_dates_first_in_ascending_order() {
        let mut list = vec![
            with_dates(pr("1"), "2026-01-01T00:00:00Z", "2026-01-01T00:00:00Z"),
            with_dates(pr("2"), "", "broken"),
        ];
        sort_pull_requests(&mut list, SortKey::UpdatedAt, SortOrder::Asc);
        assert_eq!(ids(&list), vec!["2", "1"]);
        sort_pull_requests(&mut list, SortKey::CreatedAt, SortOrder::Desc);
        assert_eq!(ids(&list), vec!["1", "2"]);
    }

    #[test]
    fn sorts_by_author_like_locale_compare() {
        // Electron（ICU）の localeCompare の順: -y 1 a A a-b a1 ab aB Ab b B
        let names = ["b", "Ab", "a", "B", "aB", "-y", "a1", "A", "1", "ab", "a-b"];
        let mut list: Vec<PullRequest> = names
            .iter()
            .map(|name| with_author(pr(name), name))
            .collect();
        sort_pull_requests(&mut list, SortKey::Author, SortOrder::Asc);
        assert_eq!(
            ids(&list),
            vec!["-y", "1", "a", "A", "a-b", "a1", "ab", "aB", "Ab", "b", "B"]
        );
        sort_pull_requests(&mut list, SortKey::Author, SortOrder::Desc);
        assert_eq!(
            ids(&list),
            vec!["B", "b", "Ab", "aB", "ab", "a1", "a-b", "A", "a", "1", "-y"]
        );
    }

    #[test]
    fn sort_by_author_keeps_input_order_for_the_same_author() {
        let mut list = vec![
            with_author(pr("1"), "bob"),
            with_author(pr("2"), "alice"),
            with_author(pr("3"), "bob"),
        ];
        sort_pull_requests(&mut list, SortKey::Author, SortOrder::Desc);
        assert_eq!(ids(&list), vec!["1", "3", "2"]);
    }

    // --- グループ化 ---

    /// （オーナー, [（リポジトリ, 根の PR の ID）]）
    type Shape = Vec<(String, Vec<(String, Vec<String>)>)>;

    fn shape(groups: &[OwnerGroup]) -> Shape {
        groups
            .iter()
            .map(|owner| {
                (
                    owner.owner.login.clone(),
                    owner
                        .repositories
                        .iter()
                        .map(|repository| {
                            assert_eq!(repository.owner, owner.owner);
                            (
                                repository.repository.name.clone(),
                                repository
                                    .pull_requests
                                    .iter()
                                    .map(|node| node.pull_request.id.clone())
                                    .collect(),
                            )
                        })
                        .collect(),
                )
            })
            .collect()
    }

    fn s(text: &str) -> String {
        text.to_owned()
    }

    #[test]
    fn groups_by_owner_and_repository_in_order_of_first_appearance() {
        let groups = group_pull_requests(vec![
            in_repository(pr("1"), "beta", "x"),
            in_repository(pr("2"), "alpha", "y"),
            in_repository(pr("3"), "beta", "z"),
            in_repository(pr("4"), "beta", "x"),
            in_repository(pr("5"), "alpha", "y"),
        ]);
        assert_eq!(
            shape(&groups),
            vec![
                (
                    s("beta"),
                    vec![(s("x"), vec![s("1"), s("4")]), (s("z"), vec![s("3")])]
                ),
                (s("alpha"), vec![(s("y"), vec![s("2"), s("5")])]),
            ]
        );
    }

    #[test]
    fn same_repository_name_under_different_owners_is_separate() {
        let groups = group_pull_requests(vec![
            in_repository(pr("1"), "one", "app"),
            in_repository(pr("2"), "two", "app"),
        ]);
        assert_eq!(
            shape(&groups),
            vec![
                (s("one"), vec![(s("app"), vec![s("1")])]),
                (s("two"), vec![(s("app"), vec![s("2")])]),
            ]
        );
    }

    #[test]
    fn group_uses_owner_and_repository_of_the_first_pull_request() {
        let mut first = in_repository(pr("1"), "owner", "repo");
        first.owner.html_url = "https://github.com/owner".to_owned();
        first.repository.html_url = "https://github.com/owner/repo".to_owned();
        let second = in_repository(pr("2"), "owner", "repo");
        let groups = group_pull_requests(vec![first.clone(), second]);
        assert_eq!(groups[0].owner, first.owner);
        assert_eq!(groups[0].repositories[0].owner, first.owner);
        assert_eq!(groups[0].repositories[0].repository, first.repository);
    }

    #[test]
    fn grouping_empty_list_is_empty() {
        assert!(group_pull_requests(Vec::new()).is_empty());
    }

    #[test]
    fn group_builds_a_tree_per_repository() {
        let groups = group_pull_requests(vec![
            pull_request("1", "one", "main", "repo"),
            pull_request("2", "two", "one", "repo"),
            pull_request("3", "three", "one", "other"),
        ]);
        let repo = &groups[0].repositories[0];
        assert_eq!(repo.repository.name, "repo");
        assert_eq!(repo.pull_requests.len(), 1);
        assert_eq!(repo.pull_requests[0].children[0].pull_request.id, "2");
        let other = &groups[0].repositories[1];
        assert_eq!(other.pull_requests[0].pull_request.id, "3");
        assert!(other.pull_requests[0].children.is_empty());
    }

    // --- まとめ ---

    #[test]
    fn build_list_filters_sorts_groups_and_builds_trees() {
        let pull_requests = vec![
            with_dates(
                with_author(pull_request("1", "one", "main", "repo"), "me"),
                "2026-01-01T00:00:00Z",
                "2026-01-01T00:00:00Z",
            ),
            with_dates(
                with_author(pull_request("2", "two", "one", "repo"), "me"),
                "2026-01-02T00:00:00Z",
                "2026-01-03T00:00:00Z",
            ),
            with_dates(
                with_author(pull_request("3", "three", "main", "repo"), "other"),
                "2026-01-03T00:00:00Z",
                "2026-01-02T00:00:00Z",
            ),
        ];

        let mine = build_pull_request_list(
            pull_requests.clone(),
            true,
            &["me"],
            SortKey::UpdatedAt,
            SortOrder::Desc,
            &HashMap::new(),
        );
        // 2 の親の 1 は、並べ替えで 2 より後ろでも親になる
        assert_eq!(mine[0].repositories[0].pull_requests.len(), 1);
        let root = &mine[0].repositories[0].pull_requests[0];
        assert_eq!(root.pull_request.id, "1");
        assert_eq!(root.children[0].pull_request.id, "2");

        let all = build_pull_request_list(
            pull_requests,
            false,
            &["me"],
            SortKey::UpdatedAt,
            SortOrder::Desc,
            &HashMap::new(),
        );
        let roots: Vec<&str> = all[0].repositories[0]
            .pull_requests
            .iter()
            .map(|node| node.pull_request.id.as_str())
            .collect();
        // 並べ替えの順（2, 3, 1）で、2 は 1 の子になるので根は 3, 1
        assert_eq!(roots, vec!["3", "1"]);
    }

    #[test]
    fn build_list_without_my_pull_requests_is_empty() {
        let groups = build_pull_request_list(
            vec![with_author(pr("1"), "other")],
            true,
            &["me"],
            SortKey::CreatedAt,
            SortOrder::Asc,
            &HashMap::new(),
        );
        assert!(groups.is_empty());
    }

    #[test]
    fn build_list_puts_urgent_and_high_priority_first() {
        use crate::pull_request_priority::{Priority, Urgency};
        let assessed = |urgency, priority| Assessment {
            urgency,
            priority,
            reason: String::new(),
        };
        let pull_requests = vec![
            with_dates(pr("1"), "2026-01-01T00:00:00Z", "2026-01-04T00:00:00Z"),
            with_dates(pr("2"), "2026-01-01T00:00:00Z", "2026-01-03T00:00:00Z"),
            with_dates(pr("3"), "2026-01-01T00:00:00Z", "2026-01-02T00:00:00Z"),
            with_dates(pr("4"), "2026-01-01T00:00:00Z", "2026-01-01T00:00:00Z"),
        ];
        let assessments = HashMap::from([
            ("1".to_owned(), assessed(Urgency::Normal, Priority::Low)),
            ("2".to_owned(), assessed(Urgency::Normal, Priority::High)),
            ("3".to_owned(), assessed(Urgency::Urgent, Priority::Low)),
            ("4".to_owned(), assessed(Urgency::Normal, Priority::High)),
        ]);
        let roots = |assessments: &HashMap<String, Assessment>| -> Vec<String> {
            build_pull_request_list(
                pull_requests.clone(),
                false,
                &["me"],
                SortKey::UpdatedAt,
                SortOrder::Desc,
                assessments,
            )[0]
            .repositories[0]
                .pull_requests
                .iter()
                .map(|node| node.pull_request.id.clone())
                .collect()
        };
        // 緊急 → 優先度 → 更新日時（新しい順）
        assert_eq!(roots(&assessments), ["3", "2", "4", "1"]);
        // 判定が無ければ今までどおり（更新日時の新しい順）
        assert_eq!(roots(&HashMap::new()), ["1", "2", "3", "4"]);
    }
}
