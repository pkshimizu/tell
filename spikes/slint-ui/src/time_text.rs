//! 相対時刻の文言と、更新時刻の色の段階。
//!
//! 試作用の簡単なもの。本番では dayjs の relativeTime と同じ区切りの関数を `tell-core` に作る。

/// 更新時刻の色の段階（今の `getUpdateTimeColor` と同じ区切り）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freshness {
    /// 1 時間以内
    Success,
    /// 1 日以内
    Warning,
    /// 3 日以内
    Error,
    /// それより古い
    Critical,
}

pub fn freshness(minutes_ago: u32) -> Freshness {
    if minutes_ago <= 60 {
        Freshness::Success
    } else if minutes_ago <= 24 * 60 {
        Freshness::Warning
    } else if minutes_ago <= 3 * 24 * 60 {
        Freshness::Error
    } else {
        Freshness::Critical
    }
}

/// 「n 分前」などの英語の文言（今の画面の文言に合わせて英語にする）。
pub fn from_now(minutes_ago: u32) -> String {
    match minutes_ago {
        0 => "a few seconds ago".to_string(),
        1 => "a minute ago".to_string(),
        2..=44 => format!("{minutes_ago} minutes ago"),
        45..=89 => "an hour ago".to_string(),
        90..=1259 => format!("{} hours ago", (minutes_ago + 30) / 60),
        1260..=2159 => "a day ago".to_string(),
        _ => format!("{} days ago", (minutes_ago + 720) / 1440),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 更新時刻の色は区切りの値を含む側に入る() {
        assert_eq!(freshness(0), Freshness::Success);
        assert_eq!(freshness(60), Freshness::Success);
        assert_eq!(freshness(61), Freshness::Warning);
        assert_eq!(freshness(1440), Freshness::Warning);
        assert_eq!(freshness(1441), Freshness::Error);
        assert_eq!(freshness(4320), Freshness::Error);
        assert_eq!(freshness(4321), Freshness::Critical);
    }

    #[test]
    fn 相対時刻の文言() {
        assert_eq!(from_now(0), "a few seconds ago");
        assert_eq!(from_now(1), "a minute ago");
        assert_eq!(from_now(44), "44 minutes ago");
        assert_eq!(from_now(45), "an hour ago");
        assert_eq!(from_now(90), "2 hours ago");
        assert_eq!(from_now(1260), "a day ago");
        assert_eq!(from_now(2160), "2 days ago");
    }
}
