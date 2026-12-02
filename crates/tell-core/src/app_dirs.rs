//! 設定フォルダとログフォルダの場所を決める。
//!
//! OS の基本のフォルダ（ホーム・設定・ローカルのデータ）は呼び出し側が `directories` クレートなどで
//! 取って [`BaseDirs`] で渡す。ここでは、そこから tell のフォルダを組み立てるだけにして、どの OS の
//! 場合もテストできるようにする。
//!
//! | OS      | 設定フォルダ                                       | ログフォルダ                                  |
//! | ------- | -------------------------------------------------- | --------------------------------------------- |
//! | macOS   | `~/Library/Application Support/net.noncore.tell/`  | `~/Library/Logs/net.noncore.tell/`            |
//! | Windows | `%APPDATA%\noncore\tell\config\`                   | `%LOCALAPPDATA%\noncore\tell\logs\`           |
//! | その他  | `$XDG_CONFIG_HOME/net.noncore.tell/`               | `$XDG_DATA_HOME/net.noncore.tell/logs/`       |
//!
//! 設定フォルダは、macOS と Windows では `directories::ProjectDirs::from("net", "noncore", "tell")`
//! の `config_dir()` と同じ場所になる。Electron 版の設定フォルダ（`tell/`）とは分ける。その他の OS
//! は開発用で、Electron 版と重ならないよう `net.noncore.tell` にしている。

use std::path::{Path, PathBuf};

/// macOS のバンドル ID。macOS とその他の OS のフォルダ名に使う。
pub const BUNDLE_ID: &str = "net.noncore.tell";
/// Windows のフォルダの組織名（`directories` の organization に当たる）。
pub const WINDOWS_ORGANIZATION: &str = "noncore";
/// アプリの名前。Windows のフォルダ名に使う。
pub const APPLICATION: &str = "tell";
/// Electron 版の設定フォルダの名前（electron-store の保存先。`package.json` の name）。
pub const ELECTRON_FOLDER: &str = "tell";

/// フォルダの決め方を分ける OS。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    MacOs,
    Windows,
    /// macOS と Windows 以外（Linux など）。配布はしないが、開発で動かせるようにする。
    Other,
}

impl Platform {
    /// ビルドした OS。
    pub const fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Other
        }
    }
}

/// OS の基本のフォルダ。`directories::BaseDirs` の値をそのまま入れる。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaseDirs {
    /// ホームフォルダ（`home_dir()`）
    pub home: PathBuf,
    /// 設定のフォルダ（`config_dir()`。macOS は `~/Library/Application Support`、Windows は
    /// `%APPDATA%`）
    pub config: PathBuf,
    /// ローカルのデータのフォルダ（`data_local_dir()`。macOS は `~/Library/Application Support`、
    /// Windows は `%LOCALAPPDATA%`）
    pub data_local: PathBuf,
}

/// tell が使うフォルダ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppDirs {
    /// 設定（`settings.json` など）を置くフォルダ
    pub config: PathBuf,
    /// ログを置くフォルダ
    pub logs: PathBuf,
}

impl AppDirs {
    /// OS と基本のフォルダから、tell のフォルダを決める。
    pub fn resolve(platform: Platform, base: &BaseDirs) -> Self {
        match platform {
            Platform::MacOs => Self {
                config: base.config.join(BUNDLE_ID),
                logs: base.home.join("Library").join("Logs").join(BUNDLE_ID),
            },
            Platform::Windows => {
                let local = windows_project_dir(&base.data_local);
                Self {
                    config: windows_project_dir(&base.config).join("config"),
                    logs: local.join("logs"),
                }
            }
            Platform::Other => Self {
                config: base.config.join(BUNDLE_ID),
                logs: base.data_local.join(BUNDLE_ID).join("logs"),
            },
        }
    }
}

/// Electron 版の設定フォルダ（electron-store の `config.json` がある場所）。
///
/// Electron の `app.getPath('userData')` は、どの OS でも設定のフォルダの下の `tell/` になる。
/// Electron 版の設定の取り込みで使う。
pub fn electron_config_dir(base: &BaseDirs) -> PathBuf {
    base.config.join(ELECTRON_FOLDER)
}

fn windows_project_dir(root: &Path) -> PathBuf {
    root.join(WINDOWS_ORGANIZATION).join(APPLICATION)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mac_base() -> BaseDirs {
        let home = PathBuf::from("/Users/alice");
        let support = home.join("Library").join("Application Support");
        BaseDirs {
            home,
            config: support.clone(),
            data_local: support,
        }
    }

    fn windows_base() -> BaseDirs {
        let home = PathBuf::from(r"C:\Users\alice");
        BaseDirs {
            config: home.join("AppData").join("Roaming"),
            data_local: home.join("AppData").join("Local"),
            home,
        }
    }

    fn linux_base() -> BaseDirs {
        let home = PathBuf::from("/home/alice");
        BaseDirs {
            config: home.join(".config"),
            data_local: home.join(".local").join("share"),
            home,
        }
    }

    #[test]
    fn macos_uses_application_support_and_library_logs() {
        let base = mac_base();
        let dirs = AppDirs::resolve(Platform::MacOs, &base);
        assert_eq!(
            dirs.config,
            base.home
                .join("Library")
                .join("Application Support")
                .join("net.noncore.tell")
        );
        assert_eq!(
            dirs.logs,
            base.home
                .join("Library")
                .join("Logs")
                .join("net.noncore.tell")
        );
    }

    #[test]
    fn windows_uses_roaming_for_config_and_local_for_logs() {
        let base = windows_base();
        let dirs = AppDirs::resolve(Platform::Windows, &base);
        assert_eq!(
            dirs.config,
            base.home
                .join("AppData")
                .join("Roaming")
                .join("noncore")
                .join("tell")
                .join("config")
        );
        assert_eq!(
            dirs.logs,
            base.home
                .join("AppData")
                .join("Local")
                .join("noncore")
                .join("tell")
                .join("logs")
        );
    }

    #[test]
    fn other_platforms_use_bundle_id_folders() {
        let base = linux_base();
        let dirs = AppDirs::resolve(Platform::Other, &base);
        assert_eq!(dirs.config, base.config.join("net.noncore.tell"));
        assert_eq!(
            dirs.logs,
            base.data_local.join("net.noncore.tell").join("logs")
        );
    }

    #[test]
    fn config_dir_is_separate_from_electron_config_dir() {
        for (platform, base) in [
            (Platform::MacOs, mac_base()),
            (Platform::Windows, windows_base()),
            (Platform::Other, linux_base()),
        ] {
            let dirs = AppDirs::resolve(platform, &base);
            let electron = electron_config_dir(&base);
            assert_ne!(dirs.config, electron, "{platform:?}");
            // Electron 版のフォルダの中にも置かない（Electron 版を消したときに巻き込まれないように）
            assert!(!dirs.config.starts_with(&electron), "{platform:?}");
            assert!(!dirs.logs.starts_with(&electron), "{platform:?}");
        }
    }

    #[test]
    fn electron_config_dir_is_tell_under_config_dir() {
        assert_eq!(
            electron_config_dir(&mac_base()),
            mac_base()
                .home
                .join("Library")
                .join("Application Support")
                .join("tell")
        );
        assert_eq!(
            electron_config_dir(&windows_base()),
            windows_base().config.join("tell")
        );
    }

    #[test]
    fn config_and_logs_are_different_folders() {
        for (platform, base) in [
            (Platform::MacOs, mac_base()),
            (Platform::Windows, windows_base()),
            (Platform::Other, linux_base()),
        ] {
            let dirs = AppDirs::resolve(platform, &base);
            assert_ne!(dirs.config, dirs.logs, "{platform:?}");
        }
    }

    #[test]
    fn current_platform_matches_build_target() {
        let expected = if cfg!(target_os = "macos") {
            Platform::MacOs
        } else if cfg!(target_os = "windows") {
            Platform::Windows
        } else {
            Platform::Other
        };
        assert_eq!(Platform::current(), expected);
    }
}
