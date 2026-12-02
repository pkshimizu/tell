//! アプリ内アップデートの状態と遷移。
//!
//! Electron 版の `src/main/services/update-state.ts` を移したもの。Velopack のイベントをここに通して
//! 状態を決める。Velopack を呼ぶ部分（`Updater`）は tell-app に置く。

use std::time::Duration;

/// アップデートを確認しない理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnsupportedReason {
    /// 開発ビルド（`cargo run` など）
    Development,
    /// Mac App Store 版（更新は App Store が行う）
    Mas,
    /// Velopack でインストールされていない（ポータブル版の展開前や、ビルドしたものを直接動かしたとき）
    NotInstalled,
}

/// アプリ内アップデートの状態。
#[derive(Debug, Clone, PartialEq)]
pub enum UpdateStatus {
    /// アップデートを確認しない
    Unsupported {
        reason: UnsupportedReason,
    },
    Idle,
    Checking,
    UpToDate,
    Downloading {
        version: String,
        percent: f64,
    },
    /// 再起動すれば更新できる
    Ready {
        version: String,
    },
    Error {
        message: String,
    },
}

/// 更新の処理から届く出来事。
#[derive(Debug, Clone, PartialEq)]
pub enum UpdateEvent {
    CheckStarted,
    UpdateAvailable {
        version: String,
    },
    UpdateNotAvailable,
    DownloadProgress {
        percent: f64,
    },
    UpdateDownloaded {
        version: String,
    },
    /// `quiet`: 自動の確認の、確認の段階のエラー。一時的な失敗（通信断、Release の公開途中など）を
    /// 次の確認まで表示に残さないよう、確認中なら [`UpdateStatus::Idle`] に戻す
    Error {
        message: String,
        quiet: bool,
    },
}

/// 確認中のまま応答が無いとき、失敗とみなすまでの時間。
pub const CHECK_TIMEOUT: Duration = Duration::from_secs(2 * 60);
/// ダウンロードの進捗が止まったとき、失敗とみなすまでの時間。
pub const DOWNLOAD_STALL_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// 更新の処理の出来事から次の状態を決める。
///
/// - [`UpdateStatus::Unsupported`] は、以後どの出来事でも変わらない
/// - [`UpdateStatus::Ready`] は、別の版の準備完了でだけ置き換わる。Ready の間は確認しない
///   （[`should_check`]）ので、保留中にさらに新しい版が出ても次の起動まで見つけない
pub fn reduce_update(status: UpdateStatus, event: UpdateEvent) -> UpdateStatus {
    if matches!(status, UpdateStatus::Unsupported { .. }) {
        return status;
    }
    if matches!(status, UpdateStatus::Ready { .. })
        && !matches!(event, UpdateEvent::UpdateDownloaded { .. })
    {
        return status;
    }

    match event {
        UpdateEvent::CheckStarted => match status {
            UpdateStatus::Downloading { .. } => status,
            _ => UpdateStatus::Checking,
        },
        UpdateEvent::UpdateAvailable { version } => match status {
            UpdateStatus::Downloading {
                version: ref current,
                ..
            } if *current == version => status,
            _ => UpdateStatus::Downloading {
                version,
                percent: 0.0,
            },
        },
        UpdateEvent::UpdateNotAvailable => match status {
            UpdateStatus::Checking => UpdateStatus::UpToDate,
            _ => status,
        },
        UpdateEvent::DownloadProgress { percent } => match status {
            UpdateStatus::Downloading { version, .. } => UpdateStatus::Downloading {
                version,
                percent: clamp_percent(percent),
            },
            _ => status,
        },
        UpdateEvent::UpdateDownloaded { version } => match status {
            UpdateStatus::Ready {
                version: ref current,
            } if *current == version => status,
            _ => UpdateStatus::Ready { version },
        },
        UpdateEvent::Error { message, quiet } => {
            if quiet && status == UpdateStatus::Checking {
                UpdateStatus::Idle
            } else {
                UpdateStatus::Error { message }
            }
        }
    }
}

fn clamp_percent(percent: f64) -> f64 {
    if percent.is_nan() {
        return 0.0;
    }
    percent.clamp(0.0, 100.0)
}

/// 定期・手動の確認を始めてよいか。確認中・ダウンロード中・ダウンロード済み・対象外では確認しない。
pub fn should_check(status: &UpdateStatus) -> bool {
    matches!(
        status,
        UpdateStatus::Idle | UpdateStatus::UpToDate | UpdateStatus::Error { .. }
    )
}

/// 設定の画面の Release notes のリンクで開く版。新しい版をダウンロード中・ダウンロード済みならその版、
/// それ以外は今の版（Electron 版の `update-card.tsx` と同じ）。
pub fn release_notes_version<'a>(status: &'a UpdateStatus, current_version: &'a str) -> &'a str {
    match status {
        UpdateStatus::Downloading { version, .. } | UpdateStatus::Ready { version } => version,
        _ => current_version,
    }
}

/// 準備できた版について、まだ「後で」を選んでいなければ再起動を促す。
pub fn should_prompt_restart(status: &UpdateStatus, dismissed_version: Option<&str>) -> bool {
    match status {
        UpdateStatus::Ready { version } => dismissed_version != Some(version.as_str()),
        _ => false,
    }
}

/// 状態ごとの監視時間。確認中とダウンロード中（進捗が止まった時間）だけを見る。
///
/// 通信はスリープ明けなどで応答が返らないまま止まることがある。確認中・ダウンロード中のまま
/// 固まらないよう、この時間が過ぎたら失敗とみなす。
pub fn watchdog_timeout(status: &UpdateStatus) -> Option<Duration> {
    match status {
        UpdateStatus::Checking => Some(CHECK_TIMEOUT),
        UpdateStatus::Downloading { .. } => Some(DOWNLOAD_STALL_TIMEOUT),
        _ => None,
    }
}

/// アップデートを確認するかどうかを決める、動いている環境。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpdateEnvironment {
    /// 開発ビルドか（`debug_assertions` など）
    pub is_dev: bool,
    /// Mac App Store 版か（`mas` のフィーチャー）
    pub is_mas: bool,
    /// Velopack でインストールされているか（`UpdateManager` を作れたか）
    pub is_installed: bool,
}

/// アップデートを確認しない理由を、優先度の高い順に判定する。確認してよければ `None`。
pub fn resolve_unsupported_reason(environment: UpdateEnvironment) -> Option<UnsupportedReason> {
    if environment.is_dev {
        Some(UnsupportedReason::Development)
    } else if environment.is_mas {
        Some(UnsupportedReason::Mas)
    } else if !environment.is_installed {
        Some(UnsupportedReason::NotInstalled)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn downloading() -> UpdateStatus {
        UpdateStatus::Downloading {
            version: "0.2.0".into(),
            percent: 40.0,
        }
    }

    fn ready() -> UpdateStatus {
        UpdateStatus::Ready {
            version: "0.2.0".into(),
        }
    }

    fn available(version: &str) -> UpdateEvent {
        UpdateEvent::UpdateAvailable {
            version: version.into(),
        }
    }

    fn downloaded(version: &str) -> UpdateEvent {
        UpdateEvent::UpdateDownloaded {
            version: version.into(),
        }
    }

    fn error(message: &str, quiet: bool) -> UpdateEvent {
        UpdateEvent::Error {
            message: message.into(),
            quiet,
        }
    }

    fn error_status(message: &str) -> UpdateStatus {
        UpdateStatus::Error {
            message: message.into(),
        }
    }

    fn progress(percent: f64) -> UpdateEvent {
        UpdateEvent::DownloadProgress { percent }
    }

    fn percent_of(status: &UpdateStatus) -> f64 {
        match status {
            UpdateStatus::Downloading { percent, .. } => *percent,
            other => panic!("not downloading: {other:?}"),
        }
    }

    // reduce_update

    #[test]
    fn goes_through_checking_downloading_and_ready_for_a_new_version() {
        let mut status = UpdateStatus::Idle;
        status = reduce_update(status, UpdateEvent::CheckStarted);
        assert_eq!(status, UpdateStatus::Checking);
        status = reduce_update(status, available("0.2.0"));
        assert_eq!(
            status,
            UpdateStatus::Downloading {
                version: "0.2.0".into(),
                percent: 0.0
            }
        );
        status = reduce_update(status, progress(55.5));
        assert_eq!(
            status,
            UpdateStatus::Downloading {
                version: "0.2.0".into(),
                percent: 55.5
            }
        );
        status = reduce_update(status, downloaded("0.2.0"));
        assert_eq!(status, ready());
    }

    #[test]
    fn becomes_up_to_date_when_no_update_is_available() {
        assert_eq!(
            reduce_update(UpdateStatus::Checking, UpdateEvent::UpdateNotAvailable),
            UpdateStatus::UpToDate
        );
    }

    #[test]
    fn can_check_again_after_an_error() {
        let status = reduce_update(UpdateStatus::Checking, error("offline", false));
        assert_eq!(status, error_status("offline"));
        assert!(should_check(&status));
        assert_eq!(
            reduce_update(status, UpdateEvent::CheckStarted),
            UpdateStatus::Checking
        );
    }

    #[test]
    fn returns_to_idle_on_a_quiet_error_from_an_automatic_check() {
        assert_eq!(
            reduce_update(UpdateStatus::Checking, error("offline", true)),
            UpdateStatus::Idle
        );
    }

    #[test]
    fn reports_a_quiet_error_that_happens_while_downloading() {
        assert_eq!(
            reduce_update(downloading(), error("checksum mismatch", true)),
            error_status("checksum mismatch")
        );
    }

    #[test]
    fn reports_an_error_that_happens_while_downloading() {
        assert_eq!(
            reduce_update(downloading(), error("checksum mismatch", false)),
            error_status("checksum mismatch")
        );
    }

    #[test]
    fn keeps_the_download_progress_when_a_check_starts_or_the_same_version_is_announced_again() {
        assert_eq!(
            reduce_update(downloading(), UpdateEvent::CheckStarted),
            downloading()
        );
        assert_eq!(
            reduce_update(downloading(), available("0.2.0")),
            downloading()
        );
    }

    #[test]
    fn restarts_the_download_for_another_version_announced_while_downloading() {
        assert_eq!(
            reduce_update(downloading(), available("0.2.1")),
            UpdateStatus::Downloading {
                version: "0.2.1".into(),
                percent: 0.0
            }
        );
    }

    #[test]
    fn reports_a_quiet_error_outside_of_a_running_check() {
        for status in [UpdateStatus::Idle, UpdateStatus::UpToDate] {
            assert_eq!(
                reduce_update(status.clone(), error("offline", true)),
                error_status("offline"),
                "{status:?}"
            );
        }
    }

    #[test]
    fn ignores_progress_outside_of_downloading_and_clamps_it_to_0_100() {
        assert_eq!(
            reduce_update(UpdateStatus::Checking, progress(10.0)),
            UpdateStatus::Checking
        );
        assert_eq!(
            percent_of(&reduce_update(downloading(), progress(120.0))),
            100.0
        );
        assert_eq!(
            percent_of(&reduce_update(downloading(), progress(f64::NAN))),
            0.0
        );
        assert_eq!(
            percent_of(&reduce_update(downloading(), progress(-5.0))),
            0.0
        );
        assert_eq!(
            percent_of(&reduce_update(downloading(), progress(f64::INFINITY))),
            100.0
        );
    }

    #[test]
    fn ignores_update_not_available_unless_a_check_is_running() {
        assert_eq!(
            reduce_update(downloading(), UpdateEvent::UpdateNotAvailable),
            downloading()
        );
    }

    #[test]
    fn keeps_a_downloaded_update_through_later_checks_and_errors() {
        for event in [
            UpdateEvent::CheckStarted,
            UpdateEvent::UpdateNotAvailable,
            available("0.2.1"),
            progress(10.0),
            error("offline", false),
            error("offline", true),
        ] {
            assert_eq!(reduce_update(ready(), event.clone()), ready(), "{event:?}");
        }
    }

    #[test]
    fn keeps_a_downloaded_update_when_the_same_version_is_downloaded_again() {
        assert_eq!(reduce_update(ready(), downloaded("0.2.0")), ready());
    }

    #[test]
    fn replaces_a_downloaded_update_with_a_newer_downloaded_one() {
        assert_eq!(
            reduce_update(ready(), downloaded("0.2.1")),
            UpdateStatus::Ready {
                version: "0.2.1".into()
            }
        );
    }

    #[test]
    fn never_leaves_the_unsupported_state() {
        let unsupported = UpdateStatus::Unsupported {
            reason: UnsupportedReason::Mas,
        };
        for event in [
            UpdateEvent::CheckStarted,
            available("0.2.0"),
            downloaded("0.2.0"),
            error("offline", false),
        ] {
            assert_eq!(
                reduce_update(unsupported.clone(), event.clone()),
                unsupported,
                "{event:?}"
            );
        }
    }

    // should_check

    #[test]
    fn checks_only_from_idle_up_to_date_and_error() {
        let cases = [
            (UpdateStatus::Idle, true),
            (UpdateStatus::UpToDate, true),
            (error_status("offline"), true),
            (UpdateStatus::Checking, false),
            (downloading(), false),
            (ready(), false),
            (
                UpdateStatus::Unsupported {
                    reason: UnsupportedReason::Development,
                },
                false,
            ),
        ];
        for (status, expected) in cases {
            assert_eq!(should_check(&status), expected, "{status:?}");
        }
    }

    // should_prompt_restart

    #[test]
    fn prompts_for_a_ready_version_until_it_is_dismissed() {
        assert!(should_prompt_restart(&ready(), None));
        assert!(!should_prompt_restart(&ready(), Some("0.2.0")));
        assert!(should_prompt_restart(
            &UpdateStatus::Ready {
                version: "0.2.1".into()
            },
            Some("0.2.0")
        ));
    }

    #[test]
    fn does_not_prompt_unless_an_update_is_ready() {
        assert!(!should_prompt_restart(&downloading(), None));
        assert!(!should_prompt_restart(&UpdateStatus::Idle, None));
    }

    // watchdog_timeout

    #[test]
    fn watches_checking_and_downloading_only() {
        assert_eq!(
            watchdog_timeout(&UpdateStatus::Checking),
            Some(Duration::from_secs(2 * 60))
        );
        assert_eq!(
            watchdog_timeout(&downloading()),
            Some(Duration::from_secs(10 * 60))
        );
        for status in [
            UpdateStatus::Idle,
            UpdateStatus::UpToDate,
            ready(),
            error_status("offline"),
            UpdateStatus::Unsupported {
                reason: UnsupportedReason::Mas,
            },
        ] {
            assert_eq!(watchdog_timeout(&status), None, "{status:?}");
        }
    }

    // resolve_unsupported_reason

    const SUPPORTED: UpdateEnvironment = UpdateEnvironment {
        is_dev: false,
        is_mas: false,
        is_installed: true,
    };

    #[test]
    fn returns_none_when_updates_can_be_applied() {
        assert_eq!(resolve_unsupported_reason(SUPPORTED), None);
    }

    #[test]
    fn reports_each_reason_in_priority_order() {
        assert_eq!(
            resolve_unsupported_reason(UpdateEnvironment {
                is_dev: true,
                is_mas: true,
                is_installed: false,
            }),
            Some(UnsupportedReason::Development)
        );
        assert_eq!(
            resolve_unsupported_reason(UpdateEnvironment {
                is_mas: true,
                is_installed: false,
                ..SUPPORTED
            }),
            Some(UnsupportedReason::Mas)
        );
        assert_eq!(
            resolve_unsupported_reason(UpdateEnvironment {
                is_installed: false,
                ..SUPPORTED
            }),
            Some(UnsupportedReason::NotInstalled)
        );
    }

    #[test]
    fn release_notes_point_to_the_new_version_while_updating() {
        assert_eq!(release_notes_version(&downloading(), "0.1.0"), "0.2.0");
        assert_eq!(release_notes_version(&ready(), "0.1.0"), "0.2.0");
        for status in [
            UpdateStatus::Idle,
            UpdateStatus::Checking,
            UpdateStatus::UpToDate,
            UpdateStatus::Error {
                message: "x".into(),
            },
            UpdateStatus::Unsupported {
                reason: UnsupportedReason::Development,
            },
        ] {
            assert_eq!(
                release_notes_version(&status, "0.1.0"),
                "0.1.0",
                "{status:?}"
            );
        }
    }
}
