//! PR のスナップショットのファイル（SQLite）を開けなかったときの扱い（#160）。
//!
//! 開く・移す処理は tell-app の `snapshot_store` が行う。ここでは、開けなかった理由ごとの扱いと、
//! 壊れたファイルを移す先の名前だけを決める。
//!
//! - SQLite のファイルでない・壊れている: 元のファイルを `{名前}.broken-{日時}` に移して作り直す
//!   （人がファイルを消さなくても、履歴を貯め直せるようにする）
//! - 今のアプリより新しい版のスキーマ（新しい版のアプリが書いた）: 壊れたものとして扱わない。
//!   移したり消したりせず、このアプリでは保存をやめる（アプリを新しくすれば、また貯まる）
//! - そのほか（権限・ディスクの空き・ロックなど）: 元のファイルに触らず、次の保存のときに開き直す

/// スナップショットのファイルを開けなかった（または保存できなかった）理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapshotFileFailure {
    /// SQLite のファイルでない（`SQLITE_NOTADB`）
    NotADatabase,
    /// SQLite のファイルだが壊れている（`SQLITE_CORRUPT`）
    Corrupt,
    /// スキーマの版が、今のアプリが知っている版より先に進んでいる
    NewerSchema,
    /// そのほか
    Other,
}

/// 開けなかったときの扱い。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapshotFileRecovery {
    /// 元のファイルを `{名前}.broken-{日時}` に移して、作り直す
    MoveAsideAndRecreate,
    /// 元のファイルを残し、このアプリでは保存をやめる（開き直さない）
    KeepAndStop,
    /// 元のファイルを残し、次の保存のときに開き直す
    Retry,
}

/// 開けなかった理由ごとの扱い。
pub fn recovery(failure: SnapshotFileFailure) -> SnapshotFileRecovery {
    match failure {
        SnapshotFileFailure::NotADatabase | SnapshotFileFailure::Corrupt => {
            SnapshotFileRecovery::MoveAsideAndRecreate
        }
        SnapshotFileFailure::NewerSchema => SnapshotFileRecovery::KeepAndStop,
        SnapshotFileFailure::Other => SnapshotFileRecovery::Retry,
    }
}

/// SQLite が本体のファイルと一緒に作るファイルの、名前の後ろに付くもの。本体と一緒に移す
/// （古い WAL を新しいファイルに当てないため）。
pub const COMPANION_SUFFIXES: [&str; 2] = ["-wal", "-shm"];

/// 壊れたファイル `file_name` を移す先の名前（`{file_name}.broken-{timestamp}`）。
///
/// `exists` が `true` を返す名前（同じフォルダに既にあるもの）は避け、`-1`・`-2` … を付ける。
/// 一緒に移すファイル（[`COMPANION_SUFFIXES`] を付けた名前）が既にある名前も避ける。
pub fn broken_file_name(file_name: &str, timestamp: &str, exists: impl Fn(&str) -> bool) -> String {
    let base = format!("{file_name}.broken-{timestamp}");
    let taken = |name: &str| {
        exists(name)
            || COMPANION_SUFFIXES
                .iter()
                .any(|suffix| exists(&format!("{name}{suffix}")))
    };
    let mut name = base.clone();
    let mut number = 1;
    while taken(&name) {
        name = format!("{base}-{number}");
        number += 1;
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_or_non_sqlite_files_are_moved_aside() {
        assert_eq!(
            recovery(SnapshotFileFailure::NotADatabase),
            SnapshotFileRecovery::MoveAsideAndRecreate
        );
        assert_eq!(
            recovery(SnapshotFileFailure::Corrupt),
            SnapshotFileRecovery::MoveAsideAndRecreate
        );
    }

    #[test]
    fn files_of_a_newer_app_are_kept() {
        assert_eq!(
            recovery(SnapshotFileFailure::NewerSchema),
            SnapshotFileRecovery::KeepAndStop
        );
    }

    #[test]
    fn other_failures_are_retried_without_touching_the_file() {
        assert_eq!(
            recovery(SnapshotFileFailure::Other),
            SnapshotFileRecovery::Retry
        );
    }

    #[test]
    fn broken_file_name_adds_the_timestamp() {
        assert_eq!(
            broken_file_name("pull_requests.sqlite3", "20261210T000000Z", |_| false),
            "pull_requests.sqlite3.broken-20261210T000000Z"
        );
    }

    #[test]
    fn broken_file_name_avoids_existing_names() {
        let existing = [
            "pull_requests.sqlite3.broken-T1",
            "pull_requests.sqlite3.broken-T1-1",
        ];
        assert_eq!(
            broken_file_name("pull_requests.sqlite3", "T1", |name| existing
                .contains(&name)),
            "pull_requests.sqlite3.broken-T1-2"
        );
    }

    #[test]
    fn broken_file_name_avoids_names_whose_companions_exist() {
        let existing = ["pull_requests.sqlite3.broken-T1-wal"];
        assert_eq!(
            broken_file_name("pull_requests.sqlite3", "T1", |name| existing
                .contains(&name)),
            "pull_requests.sqlite3.broken-T1-1"
        );
    }
}
