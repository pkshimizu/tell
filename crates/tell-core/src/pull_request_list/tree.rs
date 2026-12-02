//! スタックした PR のツリー（Electron 版の `pull-request-tree.ts`）。

use std::collections::HashMap;

use crate::github::PullRequest;

/// ツリーの 1 つの節。子は入力の順に並ぶ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequestTreeNode {
    pub pull_request: PullRequest,
    pub children: Vec<PullRequestTreeNode>,
}

/// 同じリポジトリのブランチを表すキー（`owner/repository:branch`）。
fn repository_branch_key<'a>(
    pull_request: &'a PullRequest,
    branch: &'a str,
) -> (&'a str, &'a str, &'a str) {
    (
        pull_request.owner.login.as_str(),
        pull_request.repository.name.as_str(),
        branch,
    )
}

/// `child` の親を `parent` にすると循環するか。`parent` から親をたどって `child` に着けば循環する。
fn creates_cycle(child: usize, parent: usize, parent_of: &[Option<usize>]) -> bool {
    let mut current = Some(parent);
    let mut visited = vec![false; parent_of.len()];
    while let Some(index) = current {
        if index == child || visited[index] {
            return true;
        }
        visited[index] = true;
        current = parent_of[index];
    }
    false
}

/// PR の一覧からツリーを作る。根と兄弟は入力の順のまま並べる。
///
/// target ブランチが、同じリポジトリ（オーナーとリポジトリの名前が同じ）のほかの PR の source
/// ブランチなら、その PR の子にする。親の候補が複数あるときは、入力の順で最初の候補にする。
/// 自分自身（同じ ID の PR）は親にしない。親にすると循環する候補は飛ばす。
pub fn build_pull_request_tree(pull_requests: Vec<PullRequest>) -> Vec<PullRequestTreeNode> {
    let mut candidates_by_branch: HashMap<(&str, &str, &str), Vec<usize>> = HashMap::new();
    for (index, pull_request) in pull_requests.iter().enumerate() {
        candidates_by_branch
            .entry(repository_branch_key(
                pull_request,
                &pull_request.source_branch,
            ))
            .or_default()
            .push(index);
    }

    let mut parent_of: Vec<Option<usize>> = vec![None; pull_requests.len()];
    for (index, pull_request) in pull_requests.iter().enumerate() {
        let key = repository_branch_key(pull_request, &pull_request.target_branch);
        let Some(candidates) = candidates_by_branch.get(&key) else {
            continue;
        };
        parent_of[index] = candidates.iter().copied().find(|&candidate| {
            pull_requests[candidate].id != pull_request.id
                && !creates_cycle(index, candidate, &parent_of)
        });
    }

    let mut children_of: Vec<Vec<usize>> = vec![Vec::new(); pull_requests.len()];
    let mut roots = Vec::new();
    for (index, parent) in parent_of.iter().enumerate() {
        match parent {
            Some(parent) => children_of[*parent].push(index),
            None => roots.push(index),
        }
    }

    let mut slots: Vec<Option<PullRequest>> = pull_requests.into_iter().map(Some).collect();
    roots
        .into_iter()
        .map(|root| build_node(root, &children_of, &mut slots))
        .collect()
}

fn build_node(
    index: usize,
    children_of: &[Vec<usize>],
    slots: &mut [Option<PullRequest>],
) -> PullRequestTreeNode {
    // 循環を作らないので、どの PR もちょうど 1 回だけ取り出される
    let pull_request = slots[index]
        .take()
        .expect("each pull request is placed once");
    let children = children_of[index]
        .iter()
        .map(|&child| build_node(child, children_of, slots))
        .collect();
    PullRequestTreeNode {
        pull_request,
        children,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pull_request_list::test_support::pull_request;

    /// テストで比べやすい形（ID と子）。
    #[derive(Debug, PartialEq, Eq)]
    struct Simple {
        id: String,
        children: Vec<Simple>,
    }

    fn node(id: &str, children: Vec<Simple>) -> Simple {
        Simple {
            id: id.to_owned(),
            children,
        }
    }

    fn simplify(nodes: &[PullRequestTreeNode]) -> Vec<Simple> {
        nodes
            .iter()
            .map(|node| Simple {
                id: node.pull_request.id.clone(),
                children: simplify(&node.children),
            })
            .collect()
    }

    fn pr(id: &str, source: &str, target: &str) -> PullRequest {
        pull_request(id, source, target, "repository")
    }

    // --- pull-request-tree.test.ts のケース ---

    #[test]
    fn builds_a_three_level_stack() {
        let result = build_pull_request_tree(vec![
            pr("1", "one", "main"),
            pr("2", "two", "one"),
            pr("3", "three", "two"),
        ]);
        assert_eq!(
            simplify(&result),
            vec![node("1", vec![node("2", vec![node("3", vec![])])])]
        );
    }

    #[test]
    fn does_not_connect_matching_branches_across_repositories() {
        let result = build_pull_request_tree(vec![
            pull_request("1", "one", "main", "first"),
            pull_request("2", "two", "one", "second"),
        ]);
        assert_eq!(
            simplify(&result),
            vec![node("1", vec![]), node("2", vec![])]
        );
    }

    #[test]
    fn keeps_a_pull_request_at_the_root_when_its_parent_is_absent() {
        let result = build_pull_request_tree(vec![pr("1", "one", "missing")]);
        assert_eq!(simplify(&result), vec![node("1", vec![])]);
    }

    #[test]
    fn uses_the_first_parent_candidate_in_input_order() {
        let result = build_pull_request_tree(vec![
            pr("1", "shared", "main"),
            pr("2", "shared", "main"),
            pr("3", "child", "shared"),
        ]);
        assert_eq!(
            simplify(&result),
            vec![node("1", vec![node("3", vec![])]), node("2", vec![])]
        );
    }

    #[test]
    fn does_not_make_a_pull_request_its_own_parent() {
        let result = build_pull_request_tree(vec![pr("1", "one", "one")]);
        assert_eq!(simplify(&result), vec![node("1", vec![])]);
    }

    #[test]
    fn breaks_cycles_and_includes_every_pull_request_once() {
        let result = build_pull_request_tree(vec![pr("1", "one", "two"), pr("2", "two", "one")]);
        assert_eq!(simplify(&result), vec![node("2", vec![node("1", vec![])])]);
    }

    #[test]
    fn preserves_input_order_between_siblings() {
        let result = build_pull_request_tree(vec![
            pr("1", "one", "main"),
            pr("3", "three", "one"),
            pr("2", "two", "one"),
        ]);
        assert_eq!(
            simplify(&result),
            vec![node("1", vec![node("3", vec![]), node("2", vec![])])]
        );
    }

    // --- Rust 版で足したケース ---

    #[test]
    fn empty_input_makes_empty_tree() {
        assert!(build_pull_request_tree(Vec::new()).is_empty());
    }

    #[test]
    fn child_before_parent_in_input_is_still_connected() {
        // 子が親より先に来ても親の下に入る。根の順は入力の順
        let result = build_pull_request_tree(vec![
            pr("2", "two", "one"),
            pr("9", "nine", "main"),
            pr("1", "one", "main"),
        ]);
        assert_eq!(
            simplify(&result),
            vec![node("9", vec![]), node("1", vec![node("2", vec![])])]
        );
    }

    #[test]
    fn does_not_connect_same_repository_name_of_different_owners() {
        let mut other_owner = pr("2", "two", "one");
        other_owner.owner.login = "other".to_owned();
        let result = build_pull_request_tree(vec![pr("1", "one", "main"), other_owner]);
        assert_eq!(
            simplify(&result),
            vec![node("1", vec![]), node("2", vec![])]
        );
    }

    #[test]
    fn breaks_a_three_node_cycle() {
        // 1 → 2 → 3 → 1 の循環。3 の親を 1 にすると循環するので、3 が根になる
        let result = build_pull_request_tree(vec![
            pr("1", "one", "two"),
            pr("2", "two", "three"),
            pr("3", "three", "one"),
        ]);
        assert_eq!(
            simplify(&result),
            vec![node("3", vec![node("2", vec![node("1", vec![])])])]
        );
    }

    #[test]
    fn skips_a_candidate_that_makes_a_cycle_and_uses_the_next_one() {
        // 2 の親の候補は 1 と 3（どちらも source が shared）。1 は 2 の子なので飛ばし、3 にする
        let result = build_pull_request_tree(vec![
            pr("1", "shared", "two"),
            pr("2", "two", "shared"),
            pr("3", "shared", "main"),
        ]);
        assert_eq!(
            simplify(&result),
            vec![node("3", vec![node("2", vec![node("1", vec![])])])]
        );
    }

    #[test]
    fn pull_requests_with_the_same_id_are_not_parents_of_each_other() {
        // 同じ PR が 2 回入ったとき（同じリポジトリを 2 つのアカウントで登録したときなど）。
        // 同じ ID の PR は親にせず、どちらも 1 回ずつ出す
        let result = build_pull_request_tree(vec![pr("1", "one", "one"), pr("1", "one", "one")]);
        assert_eq!(
            simplify(&result),
            vec![node("1", vec![]), node("1", vec![])]
        );
    }

    #[test]
    fn keeps_the_pull_request_itself_in_the_node() {
        let input = pr("1", "one", "main");
        let result = build_pull_request_tree(vec![input.clone()]);
        assert_eq!(result[0].pull_request, input);
    }
}
