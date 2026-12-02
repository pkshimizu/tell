//! 更新の取得元の設定。
//!
//! 取得元はビルドのときに環境変数で決める（`.app` を Finder から起動すると、実行時の環境変数を
//! 渡しにくいため）。
//! - `TELL_UPDATE_REPO`: 更新を取る GitHub のリポジトリ（`owner/name`）。既定は `pkshimizu/tell`
//! - `TELL_UPDATE_SOURCE`: `http`（`releases/latest/download/` を見る）か `github`（GitHub の API で
//!   Release を一覧する）。既定は `http`

/// Velopack の更新の取得元の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    /// `https://github.com/{repo}/releases/latest/download/` を HTTP で読む（`HttpSource`）。
    Http,
    /// GitHub の API で最近の Release を一覧して読む（`GithubSource`）。
    Github,
}

/// 更新の取得元の設定。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateConfig {
    pub kind: SourceKind,
    pub repo: String,
}

pub const DEFAULT_REPO: &str = "pkshimizu/tell";

impl UpdateConfig {
    /// ビルドのときの環境変数から設定を作る。
    pub fn from_build_env() -> Result<UpdateConfig, String> {
        UpdateConfig::parse(
            option_env!("TELL_UPDATE_SOURCE"),
            option_env!("TELL_UPDATE_REPO"),
        )
    }

    /// 取得元の種類とリポジトリの文字列から設定を作る。空や未設定は既定の値にする。
    pub fn parse(source: Option<&str>, repo: Option<&str>) -> Result<UpdateConfig, String> {
        let kind = parse_source_kind(source)?;
        let repo = match repo.map(str::trim) {
            None | Some("") => DEFAULT_REPO,
            Some(value) => value,
        };
        validate_repo(repo)?;
        Ok(UpdateConfig {
            kind,
            repo: repo.to_string(),
        })
    }

    /// `HttpSource` に渡す URL（最新の Release の資産を置く場所）。
    pub fn http_feed_url(&self) -> String {
        format!("https://github.com/{}/releases/latest/download", self.repo)
    }

    /// `GithubSource` に渡すリポジトリの URL。
    pub fn github_repo_url(&self) -> String {
        format!("https://github.com/{}", self.repo)
    }

    /// 画面に出す取得元の説明。
    pub fn describe(&self) -> String {
        match self.kind {
            SourceKind::Http => format!("HTTP: {}/", self.http_feed_url()),
            SourceKind::Github => format!("GitHub API: {}", self.github_repo_url()),
        }
    }
}

fn parse_source_kind(source: Option<&str>) -> Result<SourceKind, String> {
    match source.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        None | Some("") | Some("http") => Ok(SourceKind::Http),
        Some("github") => Ok(SourceKind::Github),
        Some(other) => Err(format!(
            "TELL_UPDATE_SOURCE は http か github にしてください（指定: {other}）"
        )),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_to_http_and_main_repository() {
        let config = UpdateConfig::parse(None, None).unwrap();
        assert_eq!(config.kind, SourceKind::Http);
        assert_eq!(config.repo, "pkshimizu/tell");
        assert_eq!(
            config.http_feed_url(),
            "https://github.com/pkshimizu/tell/releases/latest/download"
        );
    }

    #[test]
    fn treats_empty_values_as_defaults() {
        let config = UpdateConfig::parse(Some(""), Some("  ")).unwrap();
        assert_eq!(config, UpdateConfig::parse(None, None).unwrap());
    }

    #[test]
    fn accepts_github_source_case_insensitively() {
        let config = UpdateConfig::parse(Some(" GitHub "), Some("someone/tell-test")).unwrap();
        assert_eq!(config.kind, SourceKind::Github);
        assert_eq!(
            config.github_repo_url(),
            "https://github.com/someone/tell-test"
        );
        assert_eq!(
            config.describe(),
            "GitHub API: https://github.com/someone/tell-test"
        );
    }

    #[test]
    fn describes_http_source_with_trailing_slash() {
        let config = UpdateConfig::parse(Some("http"), Some("a/b")).unwrap();
        assert_eq!(
            config.describe(),
            "HTTP: https://github.com/a/b/releases/latest/download/"
        );
    }

    #[test]
    fn rejects_unknown_source() {
        assert!(UpdateConfig::parse(Some("s3"), None).is_err());
    }

    #[test]
    fn rejects_malformed_repositories() {
        for repo in [
            "tell", "/tell", "owner/", "a/b/c", "a b/c", "a/b?x=1", "../b", "a/..",
        ] {
            assert!(
                UpdateConfig::parse(None, Some(repo)).is_err(),
                "{repo} は受け付けない"
            );
        }
    }
}
