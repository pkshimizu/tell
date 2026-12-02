//! 一覧に出す行を決める（絞り込み → リポジトリごとのグループ → 並べ替え → ツリー）。

use std::collections::BTreeMap;

use crate::fake_data::{FakePullRequest, ME, user_name};
use crate::tree::flatten_tree;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    CreatedAt,
    UpdatedAt,
    Author,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListOptions {
    pub only_mine: bool,
    pub sort_key: SortKey,
    pub descending: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListEntry {
    pub pr_index: usize,
    pub depth: usize,
    pub indent: usize,
    pub first_child: bool,
    /// グループの最初の行だけに入る `owner/repo`。
    pub group_title: Option<String>,
}

pub fn build_entries(items: &[FakePullRequest], options: ListOptions) -> Vec<ListEntry> {
    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (index, pr) in items.iter().enumerate() {
        if options.only_mine && !pr.involves(ME) {
            continue;
        }
        groups
            .entry(format!("{}/{}", pr.owner, pr.repository))
            .or_default()
            .push(index);
    }

    let mut entries = Vec::new();
    for (title, mut indices) in groups {
        indices.sort_by(|&a, &b| {
            let (a, b) = (&items[a], &items[b]);
            // 「新しい順」を降順とするため、分前の値は逆に比べる
            let ordering = match options.sort_key {
                SortKey::CreatedAt => b.created_minutes_ago.cmp(&a.created_minutes_ago),
                SortKey::UpdatedAt => b.updated_minutes_ago.cmp(&a.updated_minutes_ago),
                SortKey::Author => user_name(a.author).cmp(user_name(b.author)),
            };
            if options.descending {
                ordering.reverse()
            } else {
                ordering
            }
        });
        let group: Vec<FakePullRequest> = indices.iter().map(|&i| items[i].clone()).collect();
        for (position, row) in flatten_tree(&group).into_iter().enumerate() {
            entries.push(ListEntry {
                pr_index: indices[row.index],
                depth: row.depth,
                indent: row.indent,
                first_child: row.first_child,
                group_title: (position == 0).then(|| title.clone()),
            });
        }
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake_data::generate;

    fn options(only_mine: bool, sort_key: SortKey, descending: bool) -> ListOptions {
        ListOptions {
            only_mine,
            sort_key,
            descending,
        }
    }

    #[test]
    fn すべての行を一度ずつ出す() {
        let items = generate(100);
        let entries = build_entries(&items, options(false, SortKey::UpdatedAt, true));
        let mut indices: Vec<usize> = entries.iter().map(|entry| entry.pr_index).collect();
        indices.sort();
        assert_eq!(indices, (0..100).collect::<Vec<_>>());
    }

    #[test]
    fn グループの見出しはグループの最初の行にだけ付く() {
        let items = generate(100);
        let entries = build_entries(&items, options(false, SortKey::UpdatedAt, true));
        let titles: Vec<&str> = entries
            .iter()
            .filter_map(|entry| entry.group_title.as_deref())
            .collect();
        assert_eq!(
            titles,
            vec![
                "another-org/design-system",
                "example-org/api-server",
                "example-org/mobile-app",
                "example-org/web-console",
                "sample-me/dotfiles",
            ]
        );
        assert!(entries[0].group_title.is_some());
    }

    #[test]
    fn 自分のprだけに絞れる() {
        let items = generate(100);
        let entries = build_entries(&items, options(true, SortKey::UpdatedAt, true));
        assert!(!entries.is_empty());
        assert!(entries.len() < items.len());
        assert!(
            entries
                .iter()
                .all(|entry| items[entry.pr_index].involves(ME))
        );
    }

    #[test]
    fn ルートの行は並べ替えのキーの順に並ぶ() {
        let items = generate(100);
        for descending in [true, false] {
            let entries = build_entries(&items, options(false, SortKey::UpdatedAt, descending));
            let first_group: Vec<u32> = entries
                .iter()
                .take_while(|entry| {
                    entry.group_title.is_none() || std::ptr::eq(*entry, &entries[0])
                })
                .filter(|entry| entry.depth == 0)
                .map(|entry| items[entry.pr_index].updated_minutes_ago)
                .collect();
            let mut sorted = first_group.clone();
            sorted.sort();
            if !descending {
                sorted.reverse();
            }
            assert_eq!(first_group, sorted);
        }
    }
}
