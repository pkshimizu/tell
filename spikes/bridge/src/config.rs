//! ブリッジの試作の設定と、画面に出す情報の組み立て（Slint や Velopack に依存しない部分）。
//!
//! 更新の取得元はビルドのときに環境変数で決める（`.app` を Finder から起動すると、実行時の環境変数を
//! 渡しにくいため）。
//! - `TELL_UPDATE_REPO`: 更新を取る GitHub のリポジトリ（`owner/name`）。既定は `pkshimizu/tell`

use std::path::PathBuf;

/// 本番のリポジトリ。試験では `TELL_UPDATE_REPO` で試験用のリポジトリに向ける。
pub const DEFAULT_REPO: &str = "pkshimizu/tell";

/// Electron 版の設定フォルダの名前（Electron の `app.getPath('userData')` の末尾。`productName`）。
pub const SETTINGS_DIR_NAME: &str = "tell";

/// Velopack の更新を取るリポジトリ（`owner/name`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateRepo(String);

impl UpdateRepo {
    /// ビルドのときの環境変数から作る。
    pub fn from_build_env() -> Result<UpdateRepo, String> {
        UpdateRepo::parse(option_env!("TELL_UPDATE_REPO"))
    }

    /// `owner/name` の文字列から作る。空や未設定は本番のリポジトリにする。
    pub fn parse(repo: Option<&str>) -> Result<UpdateRepo, String> {
        let repo = match repo.map(str::trim) {
            None | Some("") => DEFAULT_REPO,
            Some(value) => value,
        };
        validate_repo(repo)?;
        Ok(UpdateRepo(repo.to_string()))
    }

    /// Velopack の `HttpSource` に渡す URL（最新の Release の資産を置く場所）。
    /// Electron 版の electron-updater が `latest*.yml` を取りに行くのと同じ Release を見る。
    pub fn feed_url(&self) -> String {
        format!("https://github.com/{}/releases/latest/download", self.0)
    }
}

/// `owner/name` の形かを確かめる。URL に埋め込むので、区切りや空白を含むものは受け付けない。
fn validate_repo(repo: &str) -> Result<(), String> {
    let valid_part = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    match repo.split_once('/') {
        Some((owner, name)) if valid_part(owner) && valid_part(name) => Ok(()),
        _ => Err(format!(
            "TELL_UPDATE_REPO は owner/name の形にしてください（指定: {repo}）"
        )),
    }
}

/// Electron 版の設定フォルダ（`app.getPath('userData')`）の場所。
///
/// - macOS: `~/Library/Application Support/tell`
/// - Windows: `%APPDATA%\tell`
///
/// 入れ替わったあとも残っているかを、画面で確かめるために使う。`home` / `appdata` は環境変数の
/// `HOME` / `APPDATA` の値。分からなければ `None`。
pub fn electron_settings_dir(
    os: &str,
    home: Option<&str>,
    appdata: Option<&str>,
) -> Option<PathBuf> {
    let non_empty = |value: Option<&str>| value.filter(|v| !v.trim().is_empty()).map(PathBuf::from);
    match os {
        "macos" => non_empty(home).map(|home| {
            home.join("Library")
                .join("Application Support")
                .join(SETTINGS_DIR_NAME)
        }),
        "windows" => non_empty(appdata).map(|appdata| appdata.join(SETTINGS_DIR_NAME)),
        _ => None,
    }
}

/// 設定フォルダの様子を画面に出す文にする。
pub fn describe_settings_dir(dir: Option<&PathBuf>, exists: bool, entries: usize) -> String {
    match dir {
        None => "（この OS では確かめられません）".to_string(),
        Some(dir) if exists => format!("{}（あり・{entries} 件）", dir.display()),
        Some(dir) => format!("{}（ありません）", dir.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_to_main_repository() {
        let repo = UpdateRepo::parse(None).unwrap();
        assert_eq!(
            repo.feed_url(),
            "https://github.com/pkshimizu/tell/releases/latest/download"
        );
        assert_eq!(UpdateRepo::parse(Some("  ")).unwrap(), repo);
    }

    #[test]
    fn uses_the_given_repository() {
        let repo = UpdateRepo::parse(Some(" someone/tell-bridge-test ")).unwrap();
        assert_eq!(
            repo.feed_url(),
            "https://github.com/someone/tell-bridge-test/releases/latest/download"
        );
    }

    #[test]
    fn rejects_malformed_repositories() {
        for repo in [
            "tell", "/tell", "owner/", "a/b/c", "a b/c", "a/b?x=1", "../b", "a/..",
        ] {
            assert!(
                UpdateRepo::parse(Some(repo)).is_err(),
                "{repo} は受け付けない"
            );
        }
    }

    #[test]
    fn settings_dir_on_macos() {
        assert_eq!(
            electron_settings_dir("macos", Some("/Users/someone"), None),
            Some(PathBuf::from(
                "/Users/someone/Library/Application Support/tell"
            ))
        );
        assert_eq!(electron_settings_dir("macos", None, Some("x")), None);
        assert_eq!(electron_settings_dir("macos", Some(""), None), None);
    }

    #[test]
    fn settings_dir_on_windows() {
        assert_eq!(
            electron_settings_dir("windows", None, Some("C:/Users/someone/AppData/Roaming")),
            Some(PathBuf::from("C:/Users/someone/AppData/Roaming").join("tell"))
        );
        assert_eq!(electron_settings_dir("windows", Some("/home"), None), None);
    }

    #[test]
    fn settings_dir_on_other_os() {
        assert_eq!(
            electron_settings_dir("linux", Some("/home/a"), Some("x")),
            None
        );
    }

    #[test]
    fn describes_settings_dir() {
        let dir = PathBuf::from("/a/tell");
        assert_eq!(
            describe_settings_dir(Some(&dir), true, 3),
            "/a/tell（あり・3 件）"
        );
        assert_eq!(
            describe_settings_dir(Some(&dir), false, 0),
            "/a/tell（ありません）"
        );
        assert_eq!(
            describe_settings_dir(None, false, 0),
            "（この OS では確かめられません）"
        );
    }
}
