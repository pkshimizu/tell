//! 時刻の表示（相対時刻、日時の書式、更新時刻の色の区分）。
//!
//! Electron 版の `src/renderer/hooks/text.ts`（dayjs の `fromNow` / `format`）と
//! `pull-request-view.tsx` の `getUpdateTimeColor` を移したもの。今の時刻やタイムゾーンは引数で
//! 受け取る。

/// 時刻（UNIX 時間のミリ秒）。
pub type Timestamp = i64;

use crate::language::Language;

const SECOND: i64 = 1000;
const MINUTE: i64 = 60 * SECOND;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// ISO 8601 の日時（`2026-01-01T00:00:00Z`、`2026-01-01T00:00:00.000Z`、
/// `2026-01-01T09:00:00+09:00` など）を読む。
///
/// GitHub の応答と、Electron 版が保存した日時（`toISOString()`）の形を読む。タイムゾーンの無い日時や、
/// 形の違う文字列は読めない（`None`）。
pub fn parse_timestamp(text: &str) -> Option<Timestamp> {
    let mut parser = Parser {
        bytes: text.as_bytes(),
        position: 0,
    };
    let year = parser.number(4)?;
    parser.expect(b'-')?;
    let month = parser.number(2)?;
    parser.expect(b'-')?;
    let day = parser.number(2)?;
    match parser.next()? {
        b'T' | b't' | b' ' => {}
        _ => return None,
    }
    let hour = parser.number(2)?;
    parser.expect(b':')?;
    let minute = parser.number(2)?;
    let mut second = 0;
    let mut millisecond = 0;
    if parser.peek() == Some(b':') {
        parser.position += 1;
        second = parser.number(2)?;
        if parser.peek() == Some(b'.') {
            parser.position += 1;
            let digits = parser.digits();
            if digits.is_empty() {
                return None;
            }
            // ミリ秒より細かい桁は切り捨てる
            for index in 0..3 {
                millisecond =
                    millisecond * 10 + digits.get(index).map_or(0, |d| i64::from(d - b'0'));
            }
        }
    }
    let offset_minutes = match parser.next()? {
        b'Z' | b'z' => 0,
        sign @ (b'+' | b'-') => {
            let hours = parser.number(2)?;
            if parser.peek() == Some(b':') {
                parser.position += 1;
            }
            let minutes = parser.number(2)?;
            if hours > 23 || minutes > 59 {
                return None;
            }
            let offset = hours * 60 + minutes;
            if sign == b'+' { offset } else { -offset }
        }
        _ => return None,
    };
    if parser.position != parser.bytes.len() {
        return None;
    }
    if !(1..=12).contains(&month)
        || day < 1
        || day > days_in_month(year, month)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    let days = days_from_civil(year, month, day);
    Some(
        days * DAY + hour * HOUR + minute * MINUTE + second * SECOND + millisecond
            - offset_minutes * MINUTE,
    )
}

struct Parser<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.position).copied()
    }

    fn next(&mut self) -> Option<u8> {
        let byte = self.peek()?;
        self.position += 1;
        Some(byte)
    }

    fn expect(&mut self, expected: u8) -> Option<()> {
        (self.next()? == expected).then_some(())
    }

    /// ちょうど `length` 桁の数字。
    fn number(&mut self, length: usize) -> Option<i64> {
        let digits = self.bytes.get(self.position..self.position + length)?;
        if !digits.iter().all(u8::is_ascii_digit) {
            return None;
        }
        self.position += length;
        Some(
            digits
                .iter()
                .fold(0, |value, digit| value * 10 + i64::from(digit - b'0')),
        )
    }

    /// 続く数字のすべて。
    fn digits(&mut self) -> &[u8] {
        let start = self.position;
        while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            self.position += 1;
        }
        &self.bytes[start..self.position]
    }
}

fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 if is_leap_year(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// 1970-01-01 からの日数（グレゴリオ暦）。
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month_from_march = (month + 9) % 12;
    let day_of_year = (153 * month_from_march + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// 1970-01-01 からの日数を、年・月・日にする。
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let month = if month_from_march < 10 {
        month_from_march + 3
    } else {
        month_from_march - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// 英語の日時の書式で使う月の名前。
const MONTH_NAMES: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// 日時の書式。言語ごとに次の形にする（時刻はどちらも 24 時間）。
///
/// - 日本語: `YYYY/MM/DD HH:mm:ss`（Electron 版の `formatDateTime`）
/// - 英語: `MMM D, YYYY HH:mm:ss`（例: `Jan 2, 2026 03:04:05`）
///
/// `utc_offset_seconds` は、その時刻のローカルのタイムゾーンの UTC からの差（秒。日本なら
/// `9 * 3600`）。呼び出し側（tell-app）が OS から取って渡す。
pub fn format_date_time(
    timestamp: Timestamp,
    utc_offset_seconds: i32,
    language: Language,
) -> String {
    let local = timestamp + i64::from(utc_offset_seconds) * SECOND;
    let (year, month, day) = civil_from_days(local.div_euclid(DAY));
    let time = local.rem_euclid(DAY);
    let clock = format!(
        "{:02}:{:02}:{:02}",
        time / HOUR,
        time % HOUR / MINUTE,
        time % MINUTE / SECOND
    );
    match language {
        Language::Japanese => format!("{year:04}/{month:02}/{day:02} {clock}"),
        Language::English => {
            // month は 1〜12（civil_from_days が返す範囲）
            let name = MONTH_NAMES[usize::try_from(month - 1).unwrap_or(0)];
            format!("{name} {day}, {year:04} {clock}")
        }
    }
}

/// 更新時刻の色の区分（Electron 版の `getUpdateTimeColor`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateTimeColor {
    /// 1 時間以内（未来の時刻も含む）
    Success,
    /// 1 日以内
    Warning,
    /// 3 日以内
    Error,
    /// それより古い、または日時を読めない
    Critical,
}

/// 更新時刻（`updated_at`）の色の区分。区切りの時刻ちょうどは、新しいほうの区分に入る。
pub fn update_time_color(updated_at: &str, now: Timestamp) -> UpdateTimeColor {
    let Some(updated_at) = parse_timestamp(updated_at) else {
        return UpdateTimeColor::Critical;
    };
    let elapsed = now - updated_at;
    if elapsed <= HOUR {
        UpdateTimeColor::Success
    } else if elapsed <= DAY {
        UpdateTimeColor::Warning
    } else if elapsed <= 3 * DAY {
        UpdateTimeColor::Error
    } else {
        UpdateTimeColor::Critical
    }
}

/// 相対時刻の種類。dayjs の relativeTime の区分（`s`、`m`、`mm`、…、`yy`）に当たる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelativeTimeKind {
    /// 数秒（`a few seconds`）
    FewSeconds,
    /// 1 分（`a minute`）
    Minute,
    /// n 分（`%d minutes`）
    Minutes,
    /// 1 時間（`an hour`）
    Hour,
    /// n 時間（`%d hours`）
    Hours,
    /// 1 日（`a day`）
    Day,
    /// n 日（`%d days`）
    Days,
    /// 1 か月（`a month`）
    Month,
    /// n か月（`%d months`）
    Months,
    /// 1 年（`a year`）
    Year,
    /// n 年（`%d years`）
    Years,
}

/// 相対時刻。文言は画面の側で、種類と値から言語に合わせて作る。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RelativeTime {
    pub kind: RelativeTimeKind,
    /// 量（`Minutes` などの複数形の種類で使う。四捨五入した値）
    pub value: u64,
    /// 未来の時刻なら `true`（`in ...`）、過去か今なら `false`（`... ago`）
    pub future: bool,
}

impl RelativeTime {
    /// dayjs の英語の文言（`a few seconds ago`、`in 2 hours` など）。テストと、訳の無いときに使う。
    pub fn to_english(&self) -> String {
        let value = self.value;
        let text = match self.kind {
            RelativeTimeKind::FewSeconds => "a few seconds".to_owned(),
            RelativeTimeKind::Minute => "a minute".to_owned(),
            RelativeTimeKind::Minutes => format!("{value} minutes"),
            RelativeTimeKind::Hour => "an hour".to_owned(),
            RelativeTimeKind::Hours => format!("{value} hours"),
            RelativeTimeKind::Day => "a day".to_owned(),
            RelativeTimeKind::Days => format!("{value} days"),
            RelativeTimeKind::Month => "a month".to_owned(),
            RelativeTimeKind::Months => format!("{value} months"),
            RelativeTimeKind::Year => "a year".to_owned(),
            RelativeTimeKind::Years => format!("{value} years"),
        };
        if self.future {
            format!("in {text}")
        } else {
            format!("{text} ago")
        }
    }
}

#[derive(Clone, Copy)]
enum Unit {
    Second,
    Minute,
    Hour,
    Day,
    Month,
    Year,
}

/// dayjs の relativeTime の既定の区切り（`thresholds`）。
/// （種類, この値以下ならこの種類（`None` は上限なし）, 値を測り直す単位）
const THRESHOLDS: [(RelativeTimeKind, Option<u64>, Option<Unit>); 11] = [
    (RelativeTimeKind::FewSeconds, Some(44), Some(Unit::Second)),
    (RelativeTimeKind::Minute, Some(89), None),
    (RelativeTimeKind::Minutes, Some(44), Some(Unit::Minute)),
    (RelativeTimeKind::Hour, Some(89), None),
    (RelativeTimeKind::Hours, Some(21), Some(Unit::Hour)),
    (RelativeTimeKind::Day, Some(35), None),
    (RelativeTimeKind::Days, Some(25), Some(Unit::Day)),
    (RelativeTimeKind::Month, Some(45), None),
    (RelativeTimeKind::Months, Some(10), Some(Unit::Month)),
    (RelativeTimeKind::Year, Some(17), None),
    (RelativeTimeKind::Years, None, Some(Unit::Year)),
];

/// `target` の、`now` から見た相対時刻（dayjs の `dayjs(target).fromNow()`。区切りも同じ）。
///
/// 月と年の差は、ローカルの暦で数える（dayjs と同じ）。`utc_offset_seconds` は、ローカルの
/// タイムゾーンの UTC からの差（秒。[`format_date_time`] と同じ）。夏時間の無いタイムゾーンでは
/// dayjs と同じ結果になる。
pub fn relative_time(target: Timestamp, now: Timestamp, utc_offset_seconds: i32) -> RelativeTime {
    // 月の差は暦の日にちで決まるので、両方をローカルの時刻にずらしてから数える（差は変わらない）
    let offset = i64::from(utc_offset_seconds) * SECOND;
    let (target, now) = (target + offset, now + offset);
    let mut result = 0.0;
    let mut previous = THRESHOLDS[0].0;
    for (index, (kind, limit, unit)) in THRESHOLDS.into_iter().enumerate() {
        if let Some(unit) = unit {
            result = diff(target, now, unit);
        }
        // 正の値なので、Math.round（0.5 は大きいほうへ）と同じ
        let value = result.abs().round() as u64;
        if limit.is_none_or(|limit| value <= limit) {
            // dayjs と同じく、1 以下なら 1 つ前の種類（単数形）にする（1 minutes → a minute）
            let kind = if value <= 1 && index > 0 {
                previous
            } else {
                kind
            };
            return RelativeTime {
                kind,
                value,
                future: result > 0.0,
            };
        }
        previous = kind;
    }
    unreachable!("the last threshold has no limit")
}

/// `target - now` を単位で表した値（dayjs の `diff(now, unit, true)`）。
fn diff(target: Timestamp, now: Timestamp, unit: Unit) -> f64 {
    let milliseconds = (target - now) as f64;
    match unit {
        Unit::Second => milliseconds / SECOND as f64,
        Unit::Minute => milliseconds / MINUTE as f64,
        Unit::Hour => milliseconds / HOUR as f64,
        Unit::Day => milliseconds / DAY as f64,
        Unit::Month => month_diff(target, now),
        Unit::Year => month_diff(target, now) / 12.0,
    }
}

/// 日にちの部分（1〜31）。
fn day_of_month(timestamp: Timestamp) -> i64 {
    civil_from_days(timestamp.div_euclid(DAY)).2
}

/// `a - b` の月数（端数つき）。dayjs（moment.js）の `monthDiff` と同じ計算。
fn month_diff(a: Timestamp, b: Timestamp) -> f64 {
    if day_of_month(a) < day_of_month(b) {
        return -month_diff(b, a);
    }
    let (a_year, a_month, _) = civil_from_days(a.div_euclid(DAY));
    let (b_year, b_month, _) = civil_from_days(b.div_euclid(DAY));
    let whole = (b_year - a_year) * 12 + (b_month - a_month);
    let anchor = add_months(a, whole);
    let before = b < anchor;
    let anchor2 = add_months(a, whole + if before { -1 } else { 1 });
    let fraction = if before {
        (b - anchor) as f64 / (anchor - anchor2) as f64
    } else {
        (b - anchor) as f64 / (anchor2 - anchor) as f64
    };
    let result = -(whole as f64 + fraction);
    // `+(... ) || 0`: -0 を 0 にする
    if result == 0.0 { 0.0 } else { result }
}

/// 月を足す。足した先の月に無い日（1/31 + 1 か月など）は、その月の末日にする（dayjs と同じ）。
fn add_months(timestamp: Timestamp, months: i64) -> Timestamp {
    let days = timestamp.div_euclid(DAY);
    let time = timestamp.rem_euclid(DAY);
    let (year, month, day) = civil_from_days(days);
    let total = year * 12 + (month - 1) + months;
    let year = total.div_euclid(12);
    let month = total.rem_euclid(12) + 1;
    let day = day.min(days_in_month(year, month));
    days_from_civil(year, month, day) * DAY + time
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Timestamp {
        parse_timestamp(text).unwrap()
    }

    // --- parse_timestamp ---

    #[test]
    fn parses_github_dates() {
        assert_eq!(parse_timestamp("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_timestamp("2026-01-01T00:00:00Z"),
            Some(1_767_225_600_000)
        );
        assert_eq!(
            parse_timestamp("2026-01-01T00:00:00.123Z"),
            Some(1_767_225_600_123)
        );
    }

    #[test]
    fn parses_offsets_and_fractions() {
        let utc = at("2026-01-01T00:00:00Z");
        assert_eq!(parse_timestamp("2026-01-01T09:00:00+09:00"), Some(utc));
        assert_eq!(parse_timestamp("2026-01-01T09:00:00+0900"), Some(utc));
        assert_eq!(parse_timestamp("2025-12-31T19:30:00-04:30"), Some(utc));
        assert_eq!(parse_timestamp("2026-01-01t00:00:00z"), Some(utc));
        assert_eq!(parse_timestamp("2026-01-01 00:00:00Z"), Some(utc));
        assert_eq!(parse_timestamp("2026-01-01T00:00Z"), Some(utc));
        assert_eq!(parse_timestamp("2026-01-01T00:00:00.5Z"), Some(utc + 500));
        // ミリ秒より細かい桁は切り捨てる
        assert_eq!(
            parse_timestamp("2026-01-01T00:00:00.123999Z"),
            Some(utc + 123)
        );
        assert_eq!(
            parse_timestamp("1969-12-31T23:59:59Z"),
            Some(-1000),
            "1970 年より前"
        );
    }

    #[test]
    fn parses_leap_days() {
        assert_eq!(at("2024-02-29T00:00:00Z") + DAY, at("2024-03-01T00:00:00Z"));
        assert_eq!(at("2000-02-29T00:00:00Z") + DAY, at("2000-03-01T00:00:00Z"));
        assert_eq!(parse_timestamp("2026-02-29T00:00:00Z"), None);
        assert_eq!(parse_timestamp("2100-02-29T00:00:00Z"), None);
    }

    #[test]
    fn rejects_malformed_dates() {
        for text in [
            "",
            "broken",
            "2026-01-01",
            "2026-01-01T00:00:00",
            "2026-1-01T00:00:00Z",
            "2026-13-01T00:00:00Z",
            "2026-00-01T00:00:00Z",
            "2026-04-31T00:00:00Z",
            "2026-01-00T00:00:00Z",
            "2026-01-01T24:00:00Z",
            "2026-01-01T00:60:00Z",
            "2026-01-01T00:00:60Z",
            "2026-01-01T00:00:00.Z",
            "2026-01-01T00:00:00+9",
            "2026-01-01T00:00:00+24:00",
            "2026-01-01T00:00:00Zjunk",
            "2026-01-01X00:00:00Z",
            "２０２６-01-01T00:00:00Z",
        ] {
            assert_eq!(parse_timestamp(text), None, "{text:?}");
        }
    }

    // --- format_date_time ---

    #[test]
    fn formats_date_time_in_local_time() {
        let ja = |timestamp, offset| format_date_time(timestamp, offset, Language::Japanese);
        let timestamp = at("2026-01-02T03:04:05.678Z");
        assert_eq!(ja(timestamp, 0), "2026/01/02 03:04:05");
        assert_eq!(ja(timestamp, 9 * 3600), "2026/01/02 12:04:05");
        // 日付をまたぐ
        assert_eq!(ja(at("2026-01-01T00:30:00Z"), -3600), "2025/12/31 23:30:00");
        assert_eq!(
            ja(at("2025-12-31T20:00:00Z"), 9 * 3600),
            "2026/01/01 05:00:00"
        );
        assert_eq!(ja(at("2024-02-29T23:59:59Z"), 0), "2024/02/29 23:59:59");
        assert_eq!(ja(-1000, 0), "1969/12/31 23:59:59");
    }

    #[test]
    fn formats_date_time_in_english() {
        let en = |timestamp, offset| format_date_time(timestamp, offset, Language::English);
        let timestamp = at("2026-01-02T03:04:05.678Z");
        assert_eq!(en(timestamp, 0), "Jan 2, 2026 03:04:05");
        assert_eq!(en(timestamp, 9 * 3600), "Jan 2, 2026 12:04:05");
        // 日付と年をまたぐ
        assert_eq!(
            en(at("2026-01-01T00:30:00Z"), -3600),
            "Dec 31, 2025 23:30:00"
        );
        assert_eq!(en(at("2024-02-29T23:59:59Z"), 0), "Feb 29, 2024 23:59:59");
        assert_eq!(en(-1000, 0), "Dec 31, 1969 23:59:59");
        // 月の名前のすべて
        let names: Vec<String> = (1..=12)
            .map(|month| {
                en(at(&format!("2026-{month:02}-10T00:00:00Z")), 0)
                    .split(' ')
                    .next()
                    .unwrap()
                    .to_owned()
            })
            .collect();
        assert_eq!(names, MONTH_NAMES);
    }

    #[test]
    fn civil_round_trip() {
        for days in [-800_000, -1, 0, 1, 59, 365, 10_957, 20_454, 2_932_896] {
            let (year, month, day) = civil_from_days(days);
            assert_eq!(days_from_civil(year, month, day), days);
        }
    }

    // --- update_time_color ---

    #[test]
    fn update_time_color_boundaries() {
        let updated = "2026-01-10T00:00:00Z";
        let base = at(updated);
        let cases = [
            (-HOUR, UpdateTimeColor::Success), // 未来
            (0, UpdateTimeColor::Success),
            (HOUR, UpdateTimeColor::Success),
            (HOUR + 1, UpdateTimeColor::Warning),
            (DAY, UpdateTimeColor::Warning),
            (DAY + 1, UpdateTimeColor::Error),
            (3 * DAY, UpdateTimeColor::Error),
            (3 * DAY + 1, UpdateTimeColor::Critical),
            (365 * DAY, UpdateTimeColor::Critical),
        ];
        for (elapsed, expected) in cases {
            assert_eq!(
                update_time_color(updated, base + elapsed),
                expected,
                "{elapsed} ms"
            );
        }
    }

    #[test]
    fn unreadable_update_time_is_critical() {
        assert_eq!(update_time_color("", 0), UpdateTimeColor::Critical);
        assert_eq!(update_time_color("broken", 0), UpdateTimeColor::Critical);
    }

    // --- relative_time ---

    /// dayjs（relativeTime、TZ=UTC）で `dayjs(now + diff).from(now)` を出した結果。
    /// now は 2026-03-31T12:00:00Z（31 日なので、月を足すときの末日の扱いも確かめる）。
    const DAYJS_CASES: &[(i64, &str)] = &[
        (0, "a few seconds ago"),
        (-1000, "a few seconds ago"),
        (1000, "in a few seconds"),
        (-44000, "a few seconds ago"),
        (44000, "in a few seconds"),
        (-44500, "a minute ago"),
        (44500, "in a minute"),
        (-45000, "a minute ago"),
        (45000, "in a minute"),
        (-89000, "a minute ago"),
        (89000, "in a minute"),
        (-89500, "a minute ago"),
        (89500, "in a minute"),
        (-90000, "2 minutes ago"),
        (90000, "in 2 minutes"),
        (-2669000, "44 minutes ago"),
        (2669000, "in 44 minutes"),
        (-2670000, "an hour ago"),
        (2670000, "in an hour"),
        (-2700000, "an hour ago"),
        (2700000, "in an hour"),
        (-5340000, "an hour ago"),
        (5340000, "in an hour"),
        (-5370000, "an hour ago"),
        (5370000, "in an hour"),
        (-5400000, "2 hours ago"),
        (5400000, "in 2 hours"),
        (-75600000, "21 hours ago"),
        (75600000, "in 21 hours"),
        (-77340000, "21 hours ago"),
        (77340000, "in 21 hours"),
        (-77400000, "a day ago"),
        (77400000, "in a day"),
        (-79200000, "a day ago"),
        (79200000, "in a day"),
        (-126000000, "a day ago"),
        (126000000, "in a day"),
        (-127800000, "a day ago"),
        (127800000, "in a day"),
        (-129600000, "2 days ago"),
        (129600000, "in 2 days"),
        (-2160000000, "25 days ago"),
        (2160000000, "in 25 days"),
        (-2203199999, "25 days ago"),
        (2203199999, "in 25 days"),
        (-2203200000, "a month ago"),
        (2203200000, "in a month"),
        (-2246400000, "a month ago"),
        (2246400000, "in a month"),
        (-3888000000, "a month ago"),
        (3888000000, "in a month"),
        (-3974400000, "2 months ago"),
        (3974400000, "in 2 months"),
        (-25920000000, "10 months ago"),
        (25920000000, "in 10 months"),
        (-27648000000, "a year ago"),
        (27648000000, "in a year"),
        (-28512000000, "a year ago"),
        (28512000000, "in a year"),
        (-29808000000, "a year ago"),
        (29808000000, "in a year"),
        (-34560000000, "a year ago"),
        (34560000000, "in a year"),
        (-43200000000, "a year ago"),
        (43200000000, "in a year"),
        (-45792000000, "a year ago"),
        (45792000000, "in a year"),
        (-47520000000, "2 years ago"),
        (47520000000, "in 2 years"),
        (-60480000000, "2 years ago"),
        (60480000000, "in 2 years"),
        (-69120000000, "2 years ago"),
        (69120000000, "in 2 years"),
        (-315360000000, "10 years ago"),
        (315360000000, "in 10 years"),
    ];

    #[test]
    fn relative_time_matches_dayjs() {
        let now = at("2026-03-31T12:00:00Z");
        for &(diff, expected) in DAYJS_CASES {
            assert_eq!(
                relative_time(now + diff, now, 0).to_english(),
                expected,
                "diff {diff} ms"
            );
        }
    }

    #[test]
    fn relative_time_counts_months_in_the_local_calendar() {
        // TZ=Asia/Tokyo の dayjs で出した値（TZ=UTC では括弧の中の値になる）。PR #238 のレビューの #1
        const TOKYO: i32 = 9 * 3600;
        let cases = [
            // (2 months ago)
            (
                "2025-11-30T19:00:00Z",
                "2026-01-15T15:00:00Z",
                "a month ago",
            ),
            // (a month ago)
            (
                "2025-12-28T15:00:00Z",
                "2026-02-12T15:00:00Z",
                "2 months ago",
            ),
            // (a year ago)
            (
                "2025-03-14T15:00:00Z",
                "2026-01-28T15:00:00Z",
                "10 months ago",
            ),
        ];
        for (target, now, expected) in cases {
            assert_eq!(
                relative_time(at(target), at(now), TOKYO).to_english(),
                expected,
                "{target} from {now}"
            );
            assert_ne!(
                relative_time(at(target), at(now), 0).to_english(),
                expected,
                "{target} from {now} (UTC)"
            );
        }
        // 時と日の区切りは時差に関わらない
        let now = at("2026-01-10T00:00:00Z");
        assert_eq!(
            relative_time(now - 3 * HOUR, now, TOKYO),
            relative_time(now - 3 * HOUR, now, 0)
        );
    }

    #[test]
    fn relative_time_returns_kind_and_value() {
        let now = at("2026-01-10T00:00:00Z");
        assert_eq!(
            relative_time(now - 3 * HOUR, now, 0),
            RelativeTime {
                kind: RelativeTimeKind::Hours,
                value: 3,
                future: false
            }
        );
        assert_eq!(
            relative_time(now + 5 * DAY, now, 0),
            RelativeTime {
                kind: RelativeTimeKind::Days,
                value: 5,
                future: true
            }
        );
        // 今と同じ時刻は過去として扱う
        assert!(!relative_time(now, now, 0).future);
        assert_eq!(
            relative_time(now, now, 0).kind,
            RelativeTimeKind::FewSeconds
        );
    }

    #[test]
    fn english_text_of_every_kind() {
        let cases = [
            (RelativeTimeKind::FewSeconds, "a few seconds"),
            (RelativeTimeKind::Minute, "a minute"),
            (RelativeTimeKind::Minutes, "7 minutes"),
            (RelativeTimeKind::Hour, "an hour"),
            (RelativeTimeKind::Hours, "7 hours"),
            (RelativeTimeKind::Day, "a day"),
            (RelativeTimeKind::Days, "7 days"),
            (RelativeTimeKind::Month, "a month"),
            (RelativeTimeKind::Months, "7 months"),
            (RelativeTimeKind::Year, "a year"),
            (RelativeTimeKind::Years, "7 years"),
        ];
        for (kind, text) in cases {
            let past = RelativeTime {
                kind,
                value: 7,
                future: false,
            };
            assert_eq!(past.to_english(), format!("{text} ago"));
            let future = RelativeTime {
                future: true,
                ..past
            };
            assert_eq!(future.to_english(), format!("in {text}"));
        }
    }

    #[test]
    fn month_diff_matches_dayjs() {
        // dayjs の diff(…, 'month', true) の値
        let cases = [
            ("2026-03-31T00:00:00Z", "2026-02-28T00:00:00Z", 1.0),
            ("2026-01-31T00:00:00Z", "2026-03-31T00:00:00Z", -2.0),
            ("2026-01-15T00:00:00Z", "2026-01-15T00:00:00Z", 0.0),
            (
                "2026-03-15T00:00:00Z",
                "2026-01-31T00:00:00Z",
                1.483_870_967_741_935_5,
            ),
        ];
        for (a, b, expected) in cases {
            let actual = month_diff(at(a), at(b));
            assert!(
                (actual - expected).abs() < 1e-9,
                "{a} - {b}: {actual} != {expected}"
            );
        }
    }

    #[test]
    fn add_months_clamps_to_the_end_of_month() {
        assert_eq!(
            add_months(at("2026-01-31T10:00:00Z"), 1),
            at("2026-02-28T10:00:00Z")
        );
        assert_eq!(
            add_months(at("2024-01-31T10:00:00Z"), 1),
            at("2024-02-29T10:00:00Z")
        );
        assert_eq!(
            add_months(at("2026-03-31T10:00:00Z"), -13),
            at("2025-02-28T10:00:00Z")
        );
    }
}
