//! この OS での tell のフォルダ。決め方は `tell_core::app_dirs` にある。

use std::path::PathBuf;

use tell_core::app_dirs::{AppDirs, BaseDirs, Platform, electron_config_dir};

/// この OS での tell のフォルダ。ホームフォルダが分からないときは `None`。
pub fn resolve() -> Option<AppDirs> {
    Some(AppDirs::resolve(Platform::current(), &base_dirs()?))
}

/// Electron 版の設定フォルダ（`config.json` がある場所）。ホームフォルダが分からないときは `None`。
pub fn electron_dir() -> Option<PathBuf> {
    Some(electron_config_dir(&base_dirs()?))
}

fn base_dirs() -> Option<BaseDirs> {
    let base = directories::BaseDirs::new()?;
    Some(BaseDirs {
        home: base.home_dir().to_path_buf(),
        config: base.config_dir().to_path_buf(),
        data_local: base.data_local_dir().to_path_buf(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// macOS と Windows では、設定フォルダが directories の ProjectDirs と同じ場所になる。
    #[test]
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    fn config_dir_matches_project_dirs() {
        let project = directories::ProjectDirs::from("net", "noncore", "tell")
            .expect("ホームフォルダが分かる環境で動かす");
        let dirs = resolve().expect("ホームフォルダが分かる環境で動かす");
        assert_eq!(dirs.config, project.config_dir());
    }

    #[test]
    fn resolves_absolute_folders() {
        let dirs = resolve().expect("ホームフォルダが分かる環境で動かす");
        assert!(dirs.config.is_absolute());
        assert!(dirs.logs.is_absolute());
    }
}
