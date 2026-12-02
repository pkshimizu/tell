//! ログ（`tracing` + `tracing-appender`）。
//!
//! ログフォルダ（`tell_core::app_dirs`）の `tell.log` に書く。Electron 版（electron-log）と同じく、
//! 10 MB を超えたら `tell.old.log` に移して新しく書き始める。`tracing-appender` の切り替えは日時でしか
//! できないため、大きさで切り替える書き込み先（[`SizeRotatingFile`]）を作り、`tracing-appender` の
//! `non_blocking` で別スレッドから書く。
//!
//! PAT・API キーはログに出さない（値は `credentials::Secret` で受け渡し、`Debug` でも伏せる）。

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use tracing::level_filters::LevelFilter;
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::filter::Targets;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// ログのファイル名。
pub const LOG_FILE: &str = "tell.log";
/// 切り替えたあとの、前のログのファイル名。
pub const OLD_LOG_FILE: &str = "tell.old.log";
/// これを超えたら切り替える大きさ（10 MB。Electron 版と同じ）。
pub const MAX_LOG_SIZE: u64 = 10 * 1024 * 1024;

/// ログを始める。返す [`WorkerGuard`] は `main` の終わりまで持っておく（捨てると、書きかけのログが
/// 失われる）。
pub fn init(logs_dir: &Path) -> io::Result<WorkerGuard> {
    let file = SizeRotatingFile::open(logs_dir, MAX_LOG_SIZE)?;
    let (writer, guard) = tracing_appender::non_blocking(file);
    let file_layer = tracing_subscriber::fmt::layer()
        .with_writer(writer)
        .with_ansi(false);
    // 開発のビルドでは、端末にも出す
    let stderr_layer = cfg!(debug_assertions).then(|| {
        tracing_subscriber::fmt::layer()
            .with_writer(io::stderr)
            .with_ansi(false)
    });
    tracing_subscriber::registry()
        .with(filter())
        .with(file_layer)
        .with(stderr_layer)
        .try_init()
        .map_err(io::Error::other)?;
    Ok(guard)
}

/// 出すログ。tell のログは debug から、ほかのクレート（reqwest など）は info から出す。
fn filter() -> Targets {
    Targets::new()
        .with_default(LevelFilter::INFO)
        .with_target("tell", LevelFilter::DEBUG)
        .with_target("tell_core", LevelFilter::DEBUG)
        .with_target(crate::github_client::LOG_TARGET, LevelFilter::DEBUG)
}

/// 大きさで切り替えるログのファイル。
///
/// 書き込むと `max_size` を超えるときは、今のファイルを [`OLD_LOG_FILE`] に移して（前のものは
/// 消える）、新しいファイルに書く。1 回の書き込みが `max_size` より大きいときは、空のファイルに
/// そのまま書く（ログの行を分けない）。
#[derive(Debug)]
pub struct SizeRotatingFile {
    path: PathBuf,
    old_path: PathBuf,
    max_size: u64,
    /// 切り替えの途中で閉じているときは無い
    file: Option<File>,
    size: u64,
}

impl SizeRotatingFile {
    /// フォルダが無ければ作り、ログのファイルに追記で開く。
    pub fn open(dir: &Path, max_size: u64) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        let path = dir.join(LOG_FILE);
        let file = open_append(&path)?;
        let size = file.metadata()?.len();
        Ok(Self {
            old_path: dir.join(OLD_LOG_FILE),
            path,
            max_size,
            file: Some(file),
            size,
        })
    }

    fn rotate(&mut self) -> io::Result<()> {
        // Windows では、開いたままのファイルは移せないので、先に閉じる
        if let Some(mut file) = self.file.take() {
            file.flush()?;
        }
        if self.old_path.exists() {
            fs::remove_file(&self.old_path)?;
        }
        fs::rename(&self.path, &self.old_path)?;
        self.size = 0;
        Ok(())
    }

    fn file(&mut self) -> io::Result<&mut File> {
        if self.file.is_none() {
            let file = open_append(&self.path)?;
            self.size = file.metadata()?.len();
            self.file = Some(file);
        }
        Ok(self.file.as_mut().expect("opened above"))
    }
}

impl Write for SizeRotatingFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.size > 0 && self.size + buf.len() as u64 > self.max_size {
            self.rotate()?;
        }
        let written = self.file()?.write(buf)?;
        self.size += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        match &mut self.file {
            Some(file) => file.flush(),
            None => Ok(()),
        }
    }
}

fn open_append(path: &Path) -> io::Result<File> {
    OpenOptions::new().create(true).append(true).open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap_or_default()
    }

    #[test]
    fn creates_the_folder_and_appends_to_the_existing_log() {
        let dir = tempfile::tempdir().unwrap();
        let logs = dir.path().join("logs");
        {
            let mut file = SizeRotatingFile::open(&logs, 100).unwrap();
            file.write_all(b"first\n").unwrap();
        }
        let mut file = SizeRotatingFile::open(&logs, 100).unwrap();
        file.write_all(b"second\n").unwrap();
        assert_eq!(read(&logs.join(LOG_FILE)), "first\nsecond\n");
        assert!(!logs.join(OLD_LOG_FILE).exists());
    }

    #[test]
    fn rotates_when_the_next_write_exceeds_the_size() {
        let dir = tempfile::tempdir().unwrap();
        let mut file = SizeRotatingFile::open(dir.path(), 10).unwrap();
        file.write_all(b"12345\n").unwrap(); // 6
        file.write_all(b"678\n").unwrap(); // 10（ちょうどなら切り替えない）
        assert_eq!(read(&dir.path().join(LOG_FILE)), "12345\n678\n");
        file.write_all(b"a\n").unwrap(); // 12 になるので切り替える
        assert_eq!(read(&dir.path().join(LOG_FILE)), "a\n");
        assert_eq!(read(&dir.path().join(OLD_LOG_FILE)), "12345\n678\n");
    }

    #[test]
    fn replaces_the_old_log_on_the_next_rotation() {
        let dir = tempfile::tempdir().unwrap();
        let mut file = SizeRotatingFile::open(dir.path(), 4).unwrap();
        for line in [b"one\n", b"two\n", b"333\n"] {
            file.write_all(line).unwrap();
        }
        assert_eq!(read(&dir.path().join(LOG_FILE)), "333\n");
        assert_eq!(read(&dir.path().join(OLD_LOG_FILE)), "two\n");
        // 作業用のファイルは残さない
        let names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names.len(), 2, "{names:?}");
    }

    #[test]
    fn writes_a_large_line_into_an_empty_file_without_rotating() {
        let dir = tempfile::tempdir().unwrap();
        let mut file = SizeRotatingFile::open(dir.path(), 4).unwrap();
        file.write_all(b"too long\n").unwrap();
        assert_eq!(read(&dir.path().join(LOG_FILE)), "too long\n");
        assert!(!dir.path().join(OLD_LOG_FILE).exists());
    }

    #[test]
    fn counts_the_existing_size_when_reopened() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(LOG_FILE), "12345678").unwrap();
        let mut file = SizeRotatingFile::open(dir.path(), 10).unwrap();
        file.write_all(b"abc").unwrap();
        assert_eq!(read(&dir.path().join(LOG_FILE)), "abc");
        assert_eq!(read(&dir.path().join(OLD_LOG_FILE)), "12345678");
    }

    #[test]
    fn filter_shows_debug_logs_of_tell_and_the_api() {
        use tracing::Level;
        let targets = filter();
        assert!(targets.would_enable("tell::github_client", &Level::DEBUG));
        assert!(targets.would_enable(crate::github_client::LOG_TARGET, &Level::DEBUG));
        assert!(!targets.would_enable("reqwest", &Level::DEBUG));
        assert!(targets.would_enable("reqwest", &Level::INFO));
    }
}
