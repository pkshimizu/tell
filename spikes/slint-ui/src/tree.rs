//! スタックした PR のツリー。
//!
//! 今の `src/renderer/features/github/pull-request-tree.ts` と同じ規則で親子を決め、
//! Slint の `ListView` に渡せるよう、深さ付きの 1 列に並べ直す（Slint は再帰する
//! コンポーネントを書けないため）。

use std::collections::{HashMap, HashSet};

/// 表示でインデントする深さの上限。これより深い子は、親と同じ位置に並べる。
pub const MAX_INDENT_DEPTH: usize = 5;

/// ツリーを作るのに要る PR の情報。
pub trait TreeItem {
    fn id(&self) -> &str;
    /// 同じリポジトリかどうかを見分けるキー（`owner/repo`）。
    fn repository_key(&self) -> String;
    fn source_branch(&self) -> &str;
    fn target_branch(&self) -> &str;
}

/// 1 列に並べ直したときの 1 行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlatRow {
    /// 入力の中での位置。
    pub index: usize,
    /// ツリーの中の本当の深さ（ルートは 0）。
    pub depth: usize,
    /// 表示のインデントの段数（`MAX_INDENT_DEPTH` まで）。
    pub indent: usize,
    /// 親の最初の子かどうか。一番内側の左の線を、この行の上の余白から始めないために使う。
    pub first_child: bool,
}

fn branch_key(item: &impl TreeItem, branch: &str) -> String {
    format!("{}:{}", item.repository_key(), branch)
}

fn creates_cycle(child: usize, parent: usize, parent_of: &HashMap<usize, usize>) -> bool {
    let mut current = Some(parent);
    let mut visited = HashSet::new();
    while let Some(id) = current {
        if id == child || !visited.insert(id) {
            return true;
        }
        current = parent_of.get(&id).copied();
    }
    false
}

/// 入力の順を保ったまま、親子を決めて深さ優先の順に並べる。
///
/// target ブランチが、同じリポジトリの他の PR の source ブランチなら、その PR の子にする。
/// 候補が複数あれば入力の順で最初のものを選び、循環になる親は選ばない。
pub fn flatten_tree<T: TreeItem>(items: &[T]) -> Vec<FlatRow> {
    let mut candidates: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, item) in items.iter().enumerate() {
        candidates
            .entry(branch_key(item, item.source_branch()))
            .or_default()
            .push(index);
    }

    let mut parent_of: HashMap<usize, usize> = HashMap::new();
    for (index, item) in items.iter().enumerate() {
        let Some(list) = candidates.get(&branch_key(item, item.target_branch())) else {
            continue;
        };
        let parent = list.iter().copied().find(|&candidate| {
            items[candidate].id() != item.id() && !creates_cycle(index, candidate, &parent_of)
        });
        if let Some(parent) = parent {
            parent_of.insert(index, parent);
        }
    }

    let mut children: Vec<Vec<usize>> = vec![Vec::new(); items.len()];
    let mut roots = Vec::new();
    for index in 0..items.len() {
        match parent_of.get(&index) {
            Some(&parent) => children[parent].push(index),
            None => roots.push(index),
        }
    }

    let mut rows = Vec::with_capacity(items.len());
    // (index, depth, first_child) を積み、入力の順に取り出せるよう逆順に積む
    let mut stack: Vec<(usize, usize, bool)> =
        roots.iter().rev().map(|&index| (index, 0, false)).collect();
    while let Some((index, depth, first_child)) = stack.pop() {
        rows.push(FlatRow {
            index,
            depth,
            indent: depth.min(MAX_INDENT_DEPTH),
            first_child,
        });
        for (position, &child) in children[index].iter().enumerate().rev() {
            stack.push((child, depth + 1, position == 0));
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Pr {
        id: &'static str,
        repo: &'static str,
        source: &'static str,
        target: &'static str,
    }

    impl TreeItem for Pr {
        fn id(&self) -> &str {
            self.id
        }
        fn repository_key(&self) -> String {
            self.repo.to_string()
        }
        fn source_branch(&self) -> &str {
            self.source
        }
        fn target_branch(&self) -> &str {
            self.target
        }
    }

    fn pr(id: &'static str, source: &'static str, target: &'static str) -> Pr {
        Pr {
            id,
            repo: "acme/app",
            source,
            target,
        }
    }

    fn summary(items: &[Pr]) -> Vec<(&'static str, usize, usize, bool)> {
        flatten_tree(items)
            .into_iter()
            .map(|row| (items[row.index].id, row.depth, row.indent, row.first_child))
            .collect()
    }

    #[test]
    fn 子は親の直後に深さを付けて並ぶ() {
        let items = [
            pr("a", "feature-a", "main"),
            pr("b", "feature-b", "feature-a"),
            pr("c", "feature-c", "main"),
            pr("d", "feature-d", "feature-a"),
        ];
        assert_eq!(
            summary(&items),
            vec![
                ("a", 0, 0, false),
                ("b", 1, 1, true),
                ("d", 1, 1, false),
                ("c", 0, 0, false),
            ]
        );
    }

    #[test]
    fn 子が親より先に来ても入力の順を保ってツリーにする() {
        let items = [
            pr("b", "feature-b", "feature-a"),
            pr("a", "feature-a", "main"),
        ];
        assert_eq!(summary(&items), vec![("a", 0, 0, false), ("b", 1, 1, true)]);
    }

    #[test]
    fn 別のリポジトリの同じ名前のブランチは親にしない() {
        let items = [
            pr("a", "feature-a", "main"),
            Pr {
                id: "b",
                repo: "acme/other",
                source: "feature-b",
                target: "feature-a",
            },
        ];
        assert_eq!(
            summary(&items),
            vec![("a", 0, 0, false), ("b", 0, 0, false)]
        );
    }

    #[test]
    fn 自分自身は親にしない() {
        let items = [pr("a", "same", "same")];
        assert_eq!(summary(&items), vec![("a", 0, 0, false)]);
    }

    #[test]
    fn 循環は断ち切ってすべての行を出す() {
        let items = [pr("a", "x", "y"), pr("b", "y", "x")];
        assert_eq!(summary(&items), vec![("b", 0, 0, false), ("a", 1, 1, true)]);
    }

    #[test]
    fn 親の候補が複数あれば入力の順で最初のものを選ぶ() {
        let items = [
            pr("a1", "shared", "main"),
            pr("a2", "shared", "main"),
            pr("b", "feature-b", "shared"),
        ];
        assert_eq!(
            summary(&items),
            vec![("a1", 0, 0, false), ("b", 1, 1, true), ("a2", 0, 0, false)]
        );
    }

    #[test]
    fn インデントは5段で止まる() {
        let items = [
            pr("d0", "b0", "main"),
            pr("d1", "b1", "b0"),
            pr("d2", "b2", "b1"),
            pr("d3", "b3", "b2"),
            pr("d4", "b4", "b3"),
            pr("d5", "b5", "b4"),
            pr("d6", "b6", "b5"),
            pr("d7", "b7", "b6"),
        ];
        let indents: Vec<(usize, usize)> = flatten_tree(&items)
            .into_iter()
            .map(|row| (row.depth, row.indent))
            .collect();
        assert_eq!(
            indents,
            vec![
                (0, 0),
                (1, 1),
                (2, 2),
                (3, 3),
                (4, 4),
                (5, 5),
                (6, 5),
                (7, 5)
            ]
        );
    }

    #[test]
    fn 空の入力は空の行になる() {
        let items: [Pr; 0] = [];
        assert!(flatten_tree(&items).is_empty());
    }
}
