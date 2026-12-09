//! 取得した PR のスナップショットを、設定フォルダの SQLite（`pull_requests.sqlite3`）に保存する（#160）。
//!
//! - スキーマの版は `rusqlite_migration` で管理する（SQLite の `user_version`）。版を上げるときは
//!   [`migrations`] の末尾に足す（既にある手順は書き換えない）
//! - 1 つの PR について、内容が前回のスナップショットと同じなら行を増やさず、最後に確かめた日時
//!   （`last_seen_at`）だけを進める。変わったときだけ行を足し、前回と比べた変化を返す
//!   （比べる処理は `tell_core::pull_request_history`）。比べない項目（updated_at・担当者・アバターの
//!   URL など）だけが変わったときは、行は足すが変化には入れない
//! - 古い履歴は、保存のたびに `tell_core::pull_request_history` の上限（期間と件数）で消す
//! - 書き込みは [`SnapshotWriter`] の専用のスレッドで行い、画面のスレッドを止めない。失敗はログに
//!   残すだけにして、PR の一覧の表示には影響させない
//! - ファイルが SQLite でない・壊れているときは、元のファイルを `pull_requests.sqlite3.broken-{日時}`
//!   に移して作り直す。新しい版のアプリが書いたもの（スキーマの版が先に進んでいる）は移さず、この
//!   アプリでは保存をやめる（扱いは `tell_core::snapshot_file`）

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use chrono::Utc;
use rusqlite::{Connection, ErrorCode, OptionalExtension, params};
use rusqlite_migration::{M, MigrationDefinitionError, Migrations};
use tell_core::github::{CheckStatusState, PullRequest};
use tell_core::pull_request_history::{
    MAX_SNAPSHOTS_PER_PULL_REQUEST, PullRequestChanges, retention_cutoff, unique_pull_requests,
};
use tell_core::pull_request_list::Timestamp;
use tell_core::snapshot_file::{
    COMPANION_SUFFIXES, SnapshotFileFailure, SnapshotFileRecovery, broken_file_name, recovery,
};

/// 設定フォルダの中の、スナップショットのファイルの名前。
pub const FILE_NAME: &str = "pull_requests.sqlite3";

/// スキーマの版ごとの手順。
fn migrations() -> Migrations<'static> {
    Migrations::new(vec![M::up(
        // 版 1（#160）。data に PR の全体（JSON。tell_core::github::PullRequest）を入れ、
        // 一覧や絞り込みに使う項目を列にも持つ
        "CREATE TABLE pull_request_snapshots (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            pull_request_id TEXT NOT NULL,
            owner TEXT NOT NULL,
            repository TEXT NOT NULL,
            number INTEGER NOT NULL,
            title TEXT NOT NULL,
            author TEXT NOT NULL,
            html_url TEXT NOT NULL,
            source_branch TEXT NOT NULL,
            target_branch TEXT NOT NULL,
            is_draft INTEGER NOT NULL,
            check_state TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            fetched_at INTEGER NOT NULL,
            last_seen_at INTEGER NOT NULL,
            data TEXT NOT NULL
        );
        CREATE INDEX pull_request_snapshots_by_pull_request
            ON pull_request_snapshots (pull_request_id, id);
        CREATE INDEX pull_request_snapshots_by_last_seen
            ON pull_request_snapshots (last_seen_at);",
    )])
}

/// 保存できなかった理由。
#[derive(Debug)]
pub enum SnapshotStoreError {
    Io(std::io::Error),
    Sqlite(rusqlite::Error),
    Migration(rusqlite_migration::Error),
    Json(serde_json::Error),
}

impl std::fmt::Display for SnapshotStoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "io: {error}"),
            Self::Sqlite(error) => write!(f, "sqlite: {error}"),
            Self::Migration(error) => write!(f, "migration: {error}"),
            Self::Json(error) => write!(f, "json: {error}"),
        }
    }
}

impl std::error::Error for SnapshotStoreError {}

impl SnapshotStoreError {
    /// 開けなかった・保存できなかった理由の種類（扱いは `tell_core::snapshot_file::recovery`）。
    fn failure(&self) -> SnapshotFileFailure {
        let sqlite = match self {
            Self::Sqlite(error) => Some(error),
            Self::Migration(rusqlite_migration::Error::RusqliteError { err, .. }) => Some(err),
            Self::Migration(rusqlite_migration::Error::MigrationDefinition(
                MigrationDefinitionError::DatabaseTooFarAhead,
            )) => return SnapshotFileFailure::NewerSchema,
            _ => None,
        };
        match sqlite.and_then(rusqlite::Error::sqlite_error_code) {
            Some(ErrorCode::NotADatabase) => SnapshotFileFailure::NotADatabase,
            Some(ErrorCode::DatabaseCorrupt) => SnapshotFileFailure::Corrupt,
            _ => SnapshotFileFailure::Other,
        }
    }

    fn recovery(&self) -> SnapshotFileRecovery {
        recovery(self.failure())
    }
}

impl From<std::io::Error> for SnapshotStoreError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<rusqlite::Error> for SnapshotStoreError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error)
    }
}

impl From<rusqlite_migration::Error> for SnapshotStoreError {
    fn from(error: rusqlite_migration::Error) -> Self {
        Self::Migration(error)
    }
}

impl From<serde_json::Error> for SnapshotStoreError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}

/// 保存した 1 つのスナップショット。
///
/// 読み出し（[`SnapshotStore::history`]）は、今はテストだけが使う。経緯をたどる #161 で画面から使う。
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub pull_request: PullRequest,
    /// この内容を初めて取得した日時（UNIX 時間のミリ秒）
    pub fetched_at: Timestamp,
    /// この内容を最後に取得で確かめた日時（UNIX 時間のミリ秒）
    pub last_seen_at: Timestamp,
}

/// 1 回の保存の結果。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SaveOutcome {
    /// 前回から変わった（または初めての）PR の変化。比べる項目（タイトル・Draft・レビュー・CI）が
    /// 変わらなかった PR は入れない（updated_at などだけが変わった PR も入れない）
    pub changed: Vec<PullRequestChanges>,
    /// 内容が前回と同じだった PR の数
    pub unchanged: usize,
    /// 古い履歴として消したスナップショットの数
    pub pruned: usize,
}

/// スナップショットの SQLite のファイル。
pub struct SnapshotStore {
    connection: Connection,
}

impl SnapshotStore {
    /// `path` のファイルを開く（無ければフォルダごと作る）。スキーマを今の版まで上げる。
    pub fn open(path: &Path) -> Result<Self, SnapshotStoreError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut connection = Connection::open(path)?;
        // ほかの接続が書き込み中なら、すぐに失敗せず少し待つ
        connection.busy_timeout(std::time::Duration::from_secs(5))?;
        // 書き込みの途中で終わっても壊れないよう、WAL にする
        connection.pragma_update(None, "journal_mode", "WAL")?;
        migrations().to_latest(&mut connection)?;
        Ok(Self { connection })
    }

    /// 1 回の取得で届いた PR を保存し、前回と比べた変化を返す。古い履歴もここで消す。
    pub fn save(
        &mut self,
        pull_requests: &[PullRequest],
        now: Timestamp,
    ) -> Result<SaveOutcome, SnapshotStoreError> {
        let transaction = self.connection.transaction()?;
        let mut outcome = SaveOutcome::default();
        for pull_request in unique_pull_requests(pull_requests) {
            let latest = latest_row(&transaction, &pull_request.id)?;
            let previous = match &latest {
                Some((_, data)) => match serde_json::from_str::<PullRequest>(data) {
                    Ok(previous) => Some(previous),
                    Err(error) => {
                        // モデルが変わって読めない。比べずに新しいスナップショットを足す
                        tracing::warn!(
                            "Failed to read the previous snapshot of {}: {error}",
                            pull_request.id
                        );
                        None
                    }
                },
                None => None,
            };
            match (&latest, &previous) {
                (Some((id, _)), Some(previous)) if previous == pull_request => {
                    transaction.execute(
                        "UPDATE pull_request_snapshots SET last_seen_at = ?1 WHERE id = ?2",
                        params![now, id],
                    )?;
                    outcome.unchanged += 1;
                }
                _ => {
                    insert(&transaction, pull_request, now)?;
                    if latest.is_none() || previous.is_some() {
                        let changes = PullRequestChanges::between(previous.as_ref(), pull_request);
                        // 比べない項目（updated_at など）だけが変わったときは、行は足すが変化には入れない
                        if !changes.changes.is_empty() {
                            outcome.changed.push(changes);
                        }
                    }
                }
            }
        }
        outcome.pruned = prune(&transaction, now)?;
        transaction.commit()?;
        Ok(outcome)
    }

    /// `pull_request_id` の PR のスナップショット（古い順）。今はテストだけが使う（#161 で使う）。
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn history(&self, pull_request_id: &str) -> Result<Vec<Snapshot>, SnapshotStoreError> {
        let mut statement = self.connection.prepare(
            "SELECT data, fetched_at, last_seen_at FROM pull_request_snapshots
             WHERE pull_request_id = ?1 ORDER BY id",
        )?;
        let rows = statement.query_map(params![pull_request_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Timestamp>(1)?,
                row.get::<_, Timestamp>(2)?,
            ))
        })?;
        let mut snapshots = Vec::new();
        for row in rows {
            let (data, fetched_at, last_seen_at) = row?;
            snapshots.push(Snapshot {
                pull_request: serde_json::from_str(&data)?,
                fetched_at,
                last_seen_at,
            });
        }
        Ok(snapshots)
    }
}

/// `path` を開く。SQLite のファイルでない・壊れているときは、元のファイルを
/// `{名前}.broken-{timestamp}` に移して作り直す。新しい版のアプリが書いたものは移さずに失敗する。
fn open_or_recreate(path: &Path, timestamp: &str) -> Result<SnapshotStore, SnapshotStoreError> {
    match SnapshotStore::open(path) {
        Err(error) if error.recovery() == SnapshotFileRecovery::MoveAsideAndRecreate => {
            move_aside(path, timestamp, &error)?;
            SnapshotStore::open(path)
        }
        result => result,
    }
}

/// 壊れた `path` を `{名前}.broken-{timestamp}` に移し、移したことをログに出す。SQLite が一緒に
/// 作るファイル（`-wal`・`-shm`）も同じ名前の後ろに付けて移す（古い WAL を新しいファイルに当てない
/// よう、本体より先に移す）。接続を閉じてから呼ぶ。
fn move_aside(
    path: &Path,
    timestamp: &str,
    reason: &SnapshotStoreError,
) -> Result<PathBuf, SnapshotStoreError> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(FILE_NAME);
    let broken = dir.join(broken_file_name(file_name, timestamp, |name| {
        dir.join(name).exists()
    }));
    for suffix in COMPANION_SUFFIXES {
        match std::fs::rename(with_suffix(path, suffix), with_suffix(&broken, suffix)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
    }
    std::fs::rename(path, &broken)?;
    tracing::warn!(
        "The snapshot store {} could not be read ({reason}). Moved it to {} and started a new one.",
        path.display(),
        broken.display()
    );
    Ok(broken)
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(path.as_os_str());
    name.push(suffix);
    PathBuf::from(name)
}

/// 壊れたファイルを移す先の名前に付ける日時。
fn timestamp() -> String {
    Utc::now().format("%Y%m%dT%H%M%SZ").to_string()
}

/// `pull_request_id` の最新のスナップショットの ID と JSON。
fn latest_row(
    connection: &Connection,
    pull_request_id: &str,
) -> Result<Option<(i64, String)>, rusqlite::Error> {
    connection
        .query_row(
            "SELECT id, data FROM pull_request_snapshots
             WHERE pull_request_id = ?1 ORDER BY id DESC LIMIT 1",
            params![pull_request_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
}

fn insert(
    connection: &Connection,
    pull_request: &PullRequest,
    now: Timestamp,
) -> Result<(), SnapshotStoreError> {
    let data = serde_json::to_string(pull_request)?;
    let check_state = pull_request
        .status_checks
        .as_ref()
        .map(|checks| check_state_text(checks.state));
    let number = i64::try_from(pull_request.number).unwrap_or(i64::MAX);
    connection.execute(
        "INSERT INTO pull_request_snapshots (
            pull_request_id, owner, repository, number, title, author, html_url,
            source_branch, target_branch, is_draft, check_state, created_at, updated_at,
            fetched_at, last_seen_at, data
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?14, ?15)",
        params![
            pull_request.id,
            pull_request.owner.login,
            pull_request.repository.name,
            number,
            pull_request.title,
            pull_request.author.name,
            pull_request.html_url,
            pull_request.source_branch,
            pull_request.target_branch,
            pull_request.is_draft,
            check_state,
            pull_request.created_at,
            pull_request.updated_at,
            now,
            data,
        ],
    )?;
    Ok(())
}

fn check_state_text(state: CheckStatusState) -> &'static str {
    match state {
        CheckStatusState::Success => "success",
        CheckStatusState::Failure => "failure",
        CheckStatusState::Pending => "pending",
        CheckStatusState::InProgress => "in_progress",
    }
}

/// 期間と件数の上限を超えたスナップショットを消し、消した数を返す。
fn prune(connection: &Connection, now: Timestamp) -> Result<usize, rusqlite::Error> {
    let expired = connection.execute(
        "DELETE FROM pull_request_snapshots WHERE last_seen_at < ?1",
        params![retention_cutoff(now)],
    )?;
    let limit = i64::try_from(MAX_SNAPSHOTS_PER_PULL_REQUEST).unwrap_or(i64::MAX);
    let overflow = connection.execute(
        "DELETE FROM pull_request_snapshots WHERE id IN (
            SELECT id FROM (
                SELECT id, ROW_NUMBER() OVER (
                    PARTITION BY pull_request_id ORDER BY id DESC
                ) AS position
                FROM pull_request_snapshots
            ) WHERE position > ?1
        )",
        params![limit],
    )?;
    Ok(expired + overflow)
}

/// 保存の頼み。
struct SaveJob {
    pull_requests: Vec<PullRequest>,
    now: Timestamp,
}

/// スナップショットを専用のスレッドで書き込む口。複製して持てる。
#[derive(Clone)]
pub struct SnapshotWriter {
    sender: Option<mpsc::Sender<SaveJob>>,
}

impl SnapshotWriter {
    /// `path` に書き込むスレッドを始める。`path` が `None`（設定フォルダが分からない）なら何もしない。
    pub fn start(path: Option<PathBuf>) -> Self {
        let Some(path) = path else {
            return Self { sender: None };
        };
        let (sender, receiver) = mpsc::channel::<SaveJob>();
        let spawned = std::thread::Builder::new()
            .name("tell-snapshots".to_owned())
            .spawn(move || run_writer(&path, &receiver));
        match spawned {
            Ok(_) => Self {
                sender: Some(sender),
            },
            Err(error) => {
                tracing::error!("Failed to start the snapshot writer: {error}");
                Self { sender: None }
            }
        }
    }

    /// 1 回の取得で届いた PR の保存を頼む（待たない）。
    pub fn save(&self, pull_requests: Vec<PullRequest>, now: Timestamp) {
        let Some(sender) = &self.sender else {
            return;
        };
        if sender.send(SaveJob { pull_requests, now }).is_err() {
            tracing::error!("The snapshot writer has stopped");
        }
    }
}

/// 頼みを順に保存する。ファイルを開けないときは、次の頼みのときに開き直す。
///
/// 壊れたファイルは移して作り直す（[`open_or_recreate`]。保存の途中で壊れていると分かったときも、
/// 閉じて移し、次の頼みのときに作り直す）。新しい版のアプリが書いたファイルなら、ログを 1 回だけ
/// 出して、このアプリでは保存をやめる。
fn run_writer(path: &Path, receiver: &mpsc::Receiver<SaveJob>) {
    let mut store: Option<SnapshotStore> = None;
    let mut stopped = false;
    for job in receiver {
        if stopped {
            continue;
        }
        if store.is_none() {
            match open_or_recreate(path, &timestamp()) {
                Ok(opened) => store = Some(opened),
                Err(error) if error.recovery() == SnapshotFileRecovery::KeepAndStop => {
                    tracing::warn!(
                        "The snapshot store {} was written by a newer version of tell ({error}). \
                         Snapshots are not saved until tell is updated.",
                        path.display()
                    );
                    stopped = true;
                    continue;
                }
                Err(error) => {
                    tracing::error!(
                        "Failed to open the snapshot store {}: {error}",
                        path.display()
                    );
                    continue;
                }
            }
        }
        let Some(opened) = store.as_mut() else {
            continue;
        };
        match opened.save(&job.pull_requests, job.now) {
            Ok(outcome) => log_outcome(&outcome),
            Err(error) => {
                tracing::error!("Failed to save the pull request snapshots: {error}");
                if error.recovery() == SnapshotFileRecovery::MoveAsideAndRecreate {
                    // 閉じてから移す。次の頼みのときに作り直す
                    store = None;
                    if let Err(move_error) = move_aside(path, &timestamp(), &error) {
                        tracing::error!(
                            "Failed to move the broken snapshot store {}: {move_error}",
                            path.display()
                        );
                    }
                }
            }
        }
    }
}

fn log_outcome(outcome: &SaveOutcome) {
    tracing::info!(
        "Saved pull request snapshots: {} changed, {} unchanged, {} pruned",
        outcome.changed.len(),
        outcome.unchanged,
        outcome.pruned
    );
    for changes in &outcome.changed {
        tracing::debug!(
            "Changes of {}/{}#{}: {:?}",
            changes.owner,
            changes.repository,
            changes.number,
            changes.changes
        );
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use tell_core::github::{
        CheckRun, CheckRunConclusion, CheckRunStatus, Owner, PullRequestReviewer, PullRequestUser,
        Repository, ReviewStatus, StatusChecks,
    };
    use tell_core::pull_request_history::{PullRequestChange, RETENTION_DAYS};

    use super::*;
    use crate::test_logs::Logs;

    const DAY: Timestamp = 24 * 60 * 60 * 1000;
    const NOW: Timestamp = 1_800_000_000_000;

    fn pull_request(id: &str, number: u64) -> PullRequest {
        let user = PullRequestUser {
            name: "alice".to_owned(),
            html_url: "https://github.com/alice".to_owned(),
            avatar_url: String::new(),
        };
        PullRequest {
            id: id.to_owned(),
            number,
            owner: Owner {
                login: "octo".to_owned(),
                html_url: "https://github.com/octo".to_owned(),
                avatar_url: None,
            },
            repository: Repository {
                name: "tell".to_owned(),
                html_url: "https://github.com/octo/tell".to_owned(),
            },
            author: user,
            assignees: Vec::new(),
            reviewers: vec![PullRequestReviewer {
                name: "bob".to_owned(),
                html_url: String::new(),
                avatar_url: String::new(),
                comments: 0,
                status: ReviewStatus::Pending,
            }],
            title: "Add a feature".to_owned(),
            html_url: format!("https://github.com/octo/tell/pull/{number}"),
            created_at: "2026-12-01T00:00:00Z".to_owned(),
            updated_at: "2026-12-01T00:00:00Z".to_owned(),
            source_branch: "feature".to_owned(),
            target_branch: "main".to_owned(),
            status_checks: Some(StatusChecks {
                state: CheckStatusState::Pending,
                checks: vec![CheckRun {
                    name: "build".to_owned(),
                    status: CheckRunStatus::InProgress,
                    conclusion: None,
                }],
            }),
            is_draft: true,
        }
    }

    fn open(dir: &tempfile::TempDir) -> SnapshotStore {
        SnapshotStore::open(&dir.path().join("config").join(FILE_NAME)).unwrap()
    }

    fn count(store: &SnapshotStore) -> i64 {
        store
            .connection
            .query_row("SELECT COUNT(*) FROM pull_request_snapshots", [], |row| {
                row.get(0)
            })
            .unwrap()
    }

    #[test]
    fn first_save_stores_every_pull_request_as_opened() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let outcome = store
            .save(&[pull_request("a", 1), pull_request("b", 2)], NOW)
            .unwrap();
        assert_eq!(outcome.changed.len(), 2);
        assert!(
            outcome
                .changed
                .iter()
                .all(|changes| changes.changes == [PullRequestChange::Opened])
        );
        assert_eq!(outcome.unchanged, 0);
        let history = store.history("a").unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].pull_request, pull_request("a", 1));
        assert!(history[0].pull_request.is_draft);
        assert_eq!(history[0].fetched_at, NOW);
        assert_eq!(history[0].last_seen_at, NOW);
    }

    #[test]
    fn unchanged_pull_request_only_advances_last_seen() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        store.save(&[pull_request("a", 1)], NOW).unwrap();
        let outcome = store.save(&[pull_request("a", 1)], NOW + 60_000).unwrap();
        assert_eq!(outcome.changed, []);
        assert_eq!(outcome.unchanged, 1);
        let history = store.history("a").unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].fetched_at, NOW);
        assert_eq!(history[0].last_seen_at, NOW + 60_000);
    }

    #[test]
    fn changed_pull_request_adds_a_snapshot_and_reports_changes() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        store.save(&[pull_request("a", 1)], NOW).unwrap();
        let mut changed = pull_request("a", 1);
        changed.reviewers[0].status = ReviewStatus::Approved;
        let checks = changed.status_checks.as_mut().unwrap();
        checks.state = CheckStatusState::Success;
        checks.checks[0].status = CheckRunStatus::Completed;
        checks.checks[0].conclusion = Some(CheckRunConclusion::Success);

        let outcome = store.save(&[changed.clone()], NOW + 60_000).unwrap();
        assert_eq!(outcome.changed.len(), 1);
        let kinds: Vec<_> = outcome.changed[0]
            .changes
            .iter()
            .map(std::mem::discriminant)
            .collect();
        assert_eq!(
            kinds,
            [
                std::mem::discriminant(&PullRequestChange::ReviewStatusChanged {
                    reviewer: String::new(),
                    from: ReviewStatus::Pending,
                    to: ReviewStatus::Pending,
                }),
                std::mem::discriminant(&PullRequestChange::CheckStateChanged {
                    from: None,
                    to: None,
                }),
                std::mem::discriminant(&PullRequestChange::CheckRunChanged {
                    name: String::new(),
                    from: None,
                    to: None,
                }),
            ]
        );
        let history = store.history("a").unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[1].pull_request, changed);
        assert_eq!(history[1].fetched_at, NOW + 60_000);
    }

    #[test]
    fn uncompared_fields_add_a_snapshot_without_changes() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        store.save(&[pull_request("a", 1)], NOW).unwrap();
        let mut touched = pull_request("a", 1);
        touched.updated_at = "2026-12-02T00:00:00Z".to_owned();
        touched.author.avatar_url = "https://avatars.example/alice".to_owned();

        let outcome = store.save(&[touched.clone()], NOW + 60_000).unwrap();
        assert_eq!(outcome.changed, []);
        assert_eq!(outcome.unchanged, 0);
        let history = store.history("a").unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[1].pull_request, touched);
    }

    #[test]
    fn duplicates_in_one_fetch_are_saved_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        let outcome = store
            .save(&[pull_request("a", 1), pull_request("a", 1)], NOW)
            .unwrap();
        assert_eq!(outcome.changed.len(), 1);
        assert_eq!(count(&store), 1);
    }

    #[test]
    fn pull_requests_missing_from_a_fetch_keep_their_history() {
        // 失敗したアカウントの PR は届かないので、消えたことにはしない
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        store
            .save(&[pull_request("a", 1), pull_request("b", 2)], NOW)
            .unwrap();
        store.save(&[pull_request("a", 1)], NOW + DAY).unwrap();
        assert_eq!(store.history("b").unwrap()[0].last_seen_at, NOW);
    }

    #[test]
    fn snapshots_survive_reopening() {
        let dir = tempfile::tempdir().unwrap();
        open(&dir).save(&[pull_request("a", 1)], NOW).unwrap();
        let mut reopened = open(&dir);
        assert_eq!(reopened.history("a").unwrap().len(), 1);
        let outcome = reopened.save(&[pull_request("a", 1)], NOW + 1).unwrap();
        assert_eq!(outcome.unchanged, 1);
    }

    #[test]
    fn snapshots_not_seen_within_retention_are_pruned() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        store
            .save(&[pull_request("old", 1), pull_request("kept", 2)], NOW)
            .unwrap();
        let later = NOW + RETENTION_DAYS * DAY;
        // ちょうど境目のものは残す
        let outcome = store.save(&[pull_request("kept", 2)], later).unwrap();
        assert_eq!(outcome.pruned, 0);
        let outcome = store.save(&[pull_request("kept", 2)], later + 1).unwrap();
        assert_eq!(outcome.pruned, 1);
        assert!(store.history("old").unwrap().is_empty());
        assert_eq!(store.history("kept").unwrap().len(), 1);
    }

    #[test]
    fn snapshots_over_the_limit_are_pruned_from_the_oldest() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        store.save(&[pull_request("other", 9)], NOW).unwrap();
        let extra = 3;
        for index in 0..MAX_SNAPSHOTS_PER_PULL_REQUEST + extra {
            let mut changed = pull_request("a", 1);
            changed.title = format!("title {index}");
            store.save(&[changed], NOW + 1).unwrap();
        }
        let history = store.history("a").unwrap();
        assert_eq!(history.len(), MAX_SNAPSHOTS_PER_PULL_REQUEST);
        assert_eq!(history[0].pull_request.title, format!("title {extra}"));
        assert_eq!(
            history.last().unwrap().pull_request.title,
            format!("title {}", MAX_SNAPSHOTS_PER_PULL_REQUEST + extra - 1)
        );
        // ほかの PR は巻き込まない
        assert_eq!(store.history("other").unwrap().len(), 1);
    }

    #[test]
    fn unreadable_previous_snapshot_is_replaced_without_changes() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = open(&dir);
        store.save(&[pull_request("a", 1)], NOW).unwrap();
        store
            .connection
            .execute("UPDATE pull_request_snapshots SET data = '{}'", [])
            .unwrap();
        let outcome = store.save(&[pull_request("a", 1)], NOW + 1).unwrap();
        assert_eq!(outcome.changed, []);
        assert_eq!(outcome.unchanged, 0);
        assert_eq!(count(&store), 2);
    }

    #[test]
    fn schema_version_is_managed() {
        let dir = tempfile::tempdir().unwrap();
        let store = open(&dir);
        let version: i64 = store
            .connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, 1);
        migrations().validate().unwrap();
    }

    #[test]
    fn open_fails_when_the_folder_cannot_be_created() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        std::fs::write(&file, "").unwrap();
        assert!(SnapshotStore::open(&file.join(FILE_NAME)).is_err());
    }

    #[test]
    fn writer_saves_in_the_background() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let writer = SnapshotWriter::start(Some(path.clone()));
        writer.save(vec![pull_request("a", 1)], NOW);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            // 読むだけで開く（SnapshotStore::open はスキーマを上げるので、書き込みのスレッドと競う）
            let saved =
                Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                    .and_then(|connection| {
                        connection.query_row(
                        "SELECT COUNT(*) FROM pull_request_snapshots WHERE pull_request_id = 'a'",
                        [],
                        |row| row.get::<_, i64>(0),
                    )
                    })
                    .unwrap_or(0);
            if saved == 1 {
                break;
            }
            assert!(Instant::now() < deadline, "the snapshot was not saved");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// フォルダの中のファイルの名前（並べたもの）。
    fn names_in(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// 新しい版のアプリが書いた（スキーマの版が先に進んでいる）ファイルを作る。
    fn write_newer_schema(path: &Path) {
        let connection = Connection::open(path).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE future (value TEXT);
                 INSERT INTO future VALUES ('kept');
                 PRAGMA user_version = 99;",
            )
            .unwrap();
    }

    fn assert_newer_schema_is_kept(path: &Path) {
        let connection = Connection::open(path).unwrap();
        let version: i64 = connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, 99);
        let value: String = connection
            .query_row("SELECT value FROM future", [], |row| row.get(0))
            .unwrap();
        assert_eq!(value, "kept");
    }

    /// 1 つの PR を保存したファイルの、スキーマの表（1 ページ目の見出しより後ろ）を壊す。
    fn write_corrupt(path: &Path) {
        SnapshotStore::open(path)
            .unwrap()
            .save(&[pull_request("a", 1)], NOW)
            .unwrap();
        let mut bytes = std::fs::read(path).unwrap();
        bytes[100..4096].fill(0xFF);
        std::fs::write(path, bytes).unwrap();
    }

    fn run_jobs(path: &Path, count: usize) -> String {
        let logs = Logs::default();
        logs.capture();
        let (sender, receiver) = mpsc::channel();
        for index in 0..count {
            sender
                .send(SaveJob {
                    pull_requests: vec![pull_request("a", 1)],
                    now: NOW + i64::try_from(index).unwrap(),
                })
                .unwrap();
        }
        drop(sender);
        run_writer(path, &receiver);
        logs.text()
    }

    #[test]
    fn failures_are_classified() {
        let dir = tempfile::tempdir().unwrap();
        let garbage = dir.path().join("garbage");
        std::fs::write(&garbage, "not a database, but long enough to have a header").unwrap();
        let corrupt = dir.path().join("corrupt");
        write_corrupt(&corrupt);
        let newer = dir.path().join("newer");
        write_newer_schema(&newer);
        let failure = |path: &Path| SnapshotStore::open(path).err().unwrap().failure();
        assert_eq!(failure(&garbage), SnapshotFileFailure::NotADatabase);
        assert_eq!(failure(&corrupt), SnapshotFileFailure::Corrupt);
        assert_eq!(failure(&newer), SnapshotFileFailure::NewerSchema);
        assert_eq!(
            SnapshotStoreError::Io(std::io::Error::other("disk full")).failure(),
            SnapshotFileFailure::Other
        );
    }

    #[test]
    fn non_sqlite_file_is_moved_aside_and_recreated() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        std::fs::write(&path, "not a database, but long enough to have a header").unwrap();

        let mut store = open_or_recreate(&path, "T1").unwrap();
        let outcome = store.save(&[pull_request("a", 1)], NOW).unwrap();
        assert_eq!(outcome.changed.len(), 1);
        drop(store);

        let broken = dir.path().join(format!("{FILE_NAME}.broken-T1"));
        assert_eq!(
            std::fs::read_to_string(&broken).unwrap(),
            "not a database, but long enough to have a header"
        );
        assert_eq!(
            names_in(dir.path()),
            [FILE_NAME.to_owned(), format!("{FILE_NAME}.broken-T1")]
        );
        assert_eq!(
            open_or_recreate(&path, "T2")
                .unwrap()
                .history("a")
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn move_aside_moves_the_companion_files_and_avoids_existing_names() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        std::fs::write(&path, "main").unwrap();
        std::fs::write(with_suffix(&path, "-wal"), "wal").unwrap();
        std::fs::write(with_suffix(&path, "-shm"), "shm").unwrap();
        std::fs::write(dir.path().join(format!("{FILE_NAME}.broken-T1")), "old").unwrap();

        let reason = SnapshotStoreError::Io(std::io::Error::other("broken"));
        let broken = move_aside(&path, "T1", &reason).unwrap();
        assert_eq!(broken, dir.path().join(format!("{FILE_NAME}.broken-T1-1")));
        assert_eq!(std::fs::read_to_string(&broken).unwrap(), "main");
        assert_eq!(
            std::fs::read_to_string(with_suffix(&broken, "-wal")).unwrap(),
            "wal"
        );
        assert_eq!(
            std::fs::read_to_string(with_suffix(&broken, "-shm")).unwrap(),
            "shm"
        );
        assert_eq!(
            names_in(dir.path()),
            [
                format!("{FILE_NAME}.broken-T1"),
                format!("{FILE_NAME}.broken-T1-1"),
                format!("{FILE_NAME}.broken-T1-1-shm"),
                format!("{FILE_NAME}.broken-T1-1-wal"),
            ]
        );
    }

    #[test]
    fn corrupt_file_is_moved_aside_and_recreated() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        write_corrupt(&path);
        let corrupted = std::fs::read(&path).unwrap();

        let store = open_or_recreate(&path, "T1").unwrap();
        assert_eq!(count(&store), 0);
        drop(store);
        assert_eq!(
            std::fs::read(dir.path().join(format!("{FILE_NAME}.broken-T1"))).unwrap(),
            corrupted
        );
    }

    #[test]
    fn newer_schema_is_kept_and_not_moved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        write_newer_schema(&path);

        let error = open_or_recreate(&path, "T1").err().unwrap();
        assert_eq!(error.recovery(), SnapshotFileRecovery::KeepAndStop);
        assert_eq!(names_in(dir.path()), [FILE_NAME]);
        assert_newer_schema_is_kept(&path);
    }

    #[test]
    fn readable_file_is_opened_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        SnapshotStore::open(&path)
            .unwrap()
            .save(&[pull_request("a", 1)], NOW)
            .unwrap();
        let store = open_or_recreate(&path, "T1").unwrap();
        assert_eq!(store.history("a").unwrap().len(), 1);
        drop(store);
        assert_eq!(names_in(dir.path()), [FILE_NAME]);
    }

    #[test]
    fn writer_moves_a_broken_file_once_and_keeps_saving() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        std::fs::write(&path, "not a database, but long enough to have a header").unwrap();

        let logs = run_jobs(&path, 3);
        assert_eq!(logs.matches("Moved it to").count(), 1, "{logs}");
        assert!(!logs.contains("ERROR"), "{logs}");
        let history = SnapshotStore::open(&path).unwrap().history("a").unwrap();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].last_seen_at, NOW + 2);
        let broken = names_in(dir.path())
            .into_iter()
            .filter(|name| name.contains(".broken-"))
            .count();
        assert_eq!(broken, 1);
    }

    #[test]
    fn writer_keeps_a_newer_file_and_logs_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        write_newer_schema(&path);

        let logs = run_jobs(&path, 3);
        assert_eq!(logs.matches("newer version of tell").count(), 1, "{logs}");
        assert!(!logs.contains("ERROR"), "{logs}");
        assert_eq!(names_in(dir.path()), [FILE_NAME]);
        assert_newer_schema_is_kept(&path);
    }

    #[test]
    fn writer_without_a_folder_does_nothing() {
        SnapshotWriter::start(None).save(vec![pull_request("a", 1)], NOW);
    }
}
