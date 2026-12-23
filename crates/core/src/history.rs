//! Pure history timeline logic: local dates, filtering, sorting, grouping, and clear ranges.
//!
//! Works with real Unix epoch timestamps (`last >= EPOCH_TIMESTAMP_MIN`) as well as legacy saves
//! whose `last` field was a small monotonic counter (`< EPOCH_TIMESTAMP_MIN`): legacy entries stay
//! accessible under "All dates" in an "Earlier" group without inventing fake clock times.

use std::collections::BTreeMap;

use crate::commands::HistoryEntry;
use crate::url;

/// Minimum `HistoryEntry::last` value treated as a real Unix epoch timestamp in seconds
/// (2001-09-09 UTC). Smaller values come from older saves that stored a monotonic counter.
pub const EPOCH_TIMESTAMP_MIN: u64 = 1_000_000_000;

/// A calendar date in the user's local timezone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LocalDate {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

/// A local calendar date plus 24-hour clock time (`HH:MM`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LocalStamp {
    pub date: LocalDate,
    pub hour: u8,
    pub minute: u8,
}

impl LocalDate {
    pub fn new(year: i32, month: u8, day: u8) -> Option<Self> {
        if !(1..=12).contains(&month) || day == 0 || day > days_in_month(year, month) {
            return None;
        }
        Some(Self { year, month, day })
    }

    /// Parses an ISO `YYYY-MM-DD` date string (validating calendar bounds and leap years).
    pub fn parse_iso(s: &str) -> Option<Self> {
        let s = s.trim();
        let mut parts = s.split('-');
        let y: i32 = parts.next()?.parse().ok()?;
        let m: u8 = parts.next()?.parse().ok()?;
        let d: u8 = parts.next()?.parse().ok()?;
        if parts.next().is_some() || !(1970..=9999).contains(&y) {
            return None;
        }
        Self::new(y, m, d)
    }

    /// Formats as ISO `YYYY-MM-DD`.
    pub fn format_iso(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    /// Days since 1970-01-01 (Howard Hinnant's civil-from-days / days-from-civil algorithm).
    pub fn days_since_epoch(self) -> i64 {
        let y = self.year as i64 - if self.month <= 2 { 1 } else { 0 };
        let era = if y >= 0 { y } else { y - 399 } / 400;
        let yoe = (y - era * 400) as u64;
        let m = self.month as u64;
        let d = self.day as u64;
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe as i64 - 719_468
    }

    /// Reconstructs a `LocalDate` from days since 1970-01-01.
    pub fn from_days_since_epoch(days: i64) -> Self {
        let z = days + 719_468;
        let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
        let doe = (z - era * 146_097) as u64;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let y = yoe as i64 + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = (y + if m <= 2 { 1 } else { 0 }) as i32;
        Self { year, month: m as u8, day: d as u8 }
    }

    /// Subtracts `days` calendar days.
    pub fn sub_days(self, days: i64) -> Self {
        Self::from_days_since_epoch(self.days_since_epoch() - days)
    }

    /// Day of week: 0 = Sunday .. 6 = Saturday (1970-01-01 was Thursday = 4).
    pub fn weekday(self) -> u8 {
        (self.days_since_epoch() + 4).rem_euclid(7) as u8
    }

    /// Human-readable Timeline group heading (`Today`, `Yesterday`, `Friday, 11 December`,
    /// or `Friday, 11 December 2025` for a prior year).
    pub fn day_heading(self, today: LocalDate) -> String {
        let diff = today.days_since_epoch() - self.days_since_epoch();
        if diff == 0 {
            return "Today".into();
        }
        if diff == 1 {
            return "Yesterday".into();
        }
        const WEEKDAYS: [&str; 7] = [
            "Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday",
        ];
        const MONTHS: [&str; 12] = [
            "January", "February", "March", "April", "May", "June",
            "July", "August", "September", "October", "November", "December",
        ];
        let wd = WEEKDAYS[self.weekday() as usize];
        let mo = MONTHS[(self.month.saturating_sub(1) as usize).min(11)];
        if self.year == today.year {
            format!("{wd}, {} {mo}", self.day)
        } else {
            format!("{wd}, {} {mo} {}", self.day, self.year)
        }
    }
}

impl LocalStamp {
    /// Converts a Unix epoch timestamp (seconds) using a fixed timezone offset in seconds.
    /// Returns `None` for legacy non-timestamp counter values (`< EPOCH_TIMESTAMP_MIN`).
    pub fn from_epoch_offset(ts: u64, tz_offset_secs: i64) -> Option<Self> {
        if ts < EPOCH_TIMESTAMP_MIN {
            return None;
        }
        let local = (ts as i64).saturating_add(tz_offset_secs);
        let days = local.div_euclid(86_400);
        let sec_of_day = local.rem_euclid(86_400);
        let hour = (sec_of_day / 3600) as u8;
        let minute = ((sec_of_day % 3600) / 60) as u8;
        Some(Self { date: LocalDate::from_days_since_epoch(days), hour, minute })
    }

    /// `HH:MM` 24-hour clock string (matching the Timeline reference).
    pub fn time_hhmm(self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }
}

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Date filter options in the Timeline toolbar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DateFilter {
    #[default]
    All,
    Today,
    Yesterday,
    Last7Days,
    Custom,
}

impl DateFilter {
    pub const ALL: [DateFilter; 5] = [
        DateFilter::All,
        DateFilter::Today,
        DateFilter::Yesterday,
        DateFilter::Last7Days,
        DateFilter::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            DateFilter::All => "All dates",
            DateFilter::Today => "Today",
            DateFilter::Yesterday => "Yesterday",
            DateFilter::Last7Days => "Last 7 days",
            DateFilter::Custom => "Custom range",
        }
    }
}

/// Sort orders in the Timeline toolbar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HistorySort {
    #[default]
    MostRecent,
    MostVisited,
    AZ,
}

impl HistorySort {
    pub const ALL: [HistorySort; 3] = [
        HistorySort::MostRecent,
        HistorySort::MostVisited,
        HistorySort::AZ,
    ];

    pub fn label(self) -> &'static str {
        match self {
            HistorySort::MostRecent => "Most recent",
            HistorySort::MostVisited => "Most visited",
            HistorySort::AZ => "A–Z",
        }
    }
}

/// Grouping modes in the Timeline toolbar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HistoryGroup {
    #[default]
    ByDate,
    ByWebsite,
}

impl HistoryGroup {
    pub const ALL: [HistoryGroup; 2] = [HistoryGroup::ByDate, HistoryGroup::ByWebsite];

    pub fn label(self) -> &'static str {
        match self {
            HistoryGroup::ByDate => "By date",
            HistoryGroup::ByWebsite => "By website",
        }
    }
}

/// Clear history time ranges in the Clear History confirmation dialog.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClearRange {
    #[default]
    LastHour,
    Today,
    Last7Days,
    All,
}

impl ClearRange {
    pub const ALL: [ClearRange; 4] = [
        ClearRange::LastHour,
        ClearRange::Today,
        ClearRange::Last7Days,
        ClearRange::All,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ClearRange::LastHour => "Last hour",
            ClearRange::Today => "Today",
            ClearRange::Last7Days => "Last 7 days",
            ClearRange::All => "All history",
        }
    }
}

/// Active filter, sort, and grouping query for the Timeline view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryQuery<'a> {
    pub search: &'a str,
    pub date: DateFilter,
    pub from: Option<LocalDate>,
    pub to: Option<LocalDate>,
    pub sort: HistorySort,
    pub group: HistoryGroup,
}

/// A single filtered entry ready for Timeline rendering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryRow {
    /// Original index in `State::history` (used for stable tie-breaking when timestamps match).
    pub source_index: usize,
    pub url: String,
    pub title: String,
    pub host: String,
    pub visits: u32,
    pub last: u64,
    pub stamp: Option<LocalStamp>,
}

/// A rendered group in the Timeline list (either a calendar day or a website host).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistorySection {
    pub key: String,
    pub label: String,
    pub rows: Vec<HistoryRow>,
}

/// Extracts a clean host label for a history URL (`fieldwork.press`, `file.pdf`, etc.).
pub fn host_label(raw_url: &str) -> String {
    if url::is_file(raw_url) {
        return "Local files".into();
    }
    url::host(raw_url).unwrap_or_else(|| {
        let disp = url::display(raw_url);
        disp.split('/').next().unwrap_or(&disp).to_string()
    })
}

/// Extracts a clean display title for a history entry.
pub fn display_title(entry: &HistoryEntry) -> String {
    let t = entry.title.trim();
    if !t.is_empty() {
        return t.to_string();
    }
    if url::is_file(&entry.url)
        && let Some(name) = url::decode_file_name(&entry.url)
    {
        return name;
    }
    url::display(&entry.url)
}

fn matches_date(stamp: Option<LocalStamp>, filter: DateFilter, today: LocalDate, from: Option<LocalDate>, to: Option<LocalDate>) -> bool {
    match filter {
        DateFilter::All => true,
        DateFilter::Today => stamp.is_some_and(|s| s.date == today),
        DateFilter::Yesterday => stamp.is_some_and(|s| today.days_since_epoch() - s.date.days_since_epoch() == 1),
        DateFilter::Last7Days => stamp.is_some_and(|s| {
            let diff = today.days_since_epoch() - s.date.days_since_epoch();
            (0..7).contains(&diff)
        }),
        DateFilter::Custom => {
            let Some(s) = stamp else { return false };
            match (from, to) {
                (Some(a), Some(b)) => {
                    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
                    s.date >= lo && s.date <= hi
                }
                (Some(lo), None) => s.date >= lo,
                (None, Some(hi)) => s.date <= hi,
                (None, None) => true,
            }
        }
    }
}

/// Filters, sorts, and groups `history` for the Timeline view.
pub fn build_timeline(
    history: &[HistoryEntry],
    query: &HistoryQuery<'_>,
    today: LocalDate,
    resolve_ts: impl Fn(u64) -> Option<LocalStamp>,
) -> Vec<HistorySection> {
    let needle = query.search.trim().to_lowercase();
    let mut matched: Vec<HistoryRow> = history
        .iter()
        .enumerate()
        .filter_map(|(source_index, h)| {
            let stamp = resolve_ts(h.last);
            if !matches_date(stamp, query.date, today, query.from, query.to) {
                return None;
            }
            let title = display_title(h);
            let host = host_label(&h.url);
            if !needle.is_empty() {
                let hay_t = title.to_lowercase();
                let hay_u = h.url.to_lowercase();
                let hay_h = host.to_lowercase();
                if !hay_t.contains(&needle) && !hay_u.contains(&needle) && !hay_h.contains(&needle) {
                    return None;
                }
            }
            Some(HistoryRow {
                source_index,
                url: h.url.clone(),
                title,
                host,
                visits: h.visits,
                last: h.last,
                stamp,
            })
        })
        .collect();

    sort_rows(&mut matched, query.sort);

    match query.group {
        HistoryGroup::ByDate => {
            // Ordered by date descending (`Some(date)` newest first), with `None` ("Earlier") last.
            let mut dated: BTreeMap<std::cmp::Reverse<LocalDate>, Vec<HistoryRow>> = BTreeMap::new();
            let mut undated: Vec<HistoryRow> = Vec::new();
            for row in matched {
                match row.stamp {
                    Some(st) => dated.entry(std::cmp::Reverse(st.date)).or_default().push(row),
                    None => undated.push(row),
                }
            }
            let mut sections: Vec<HistorySection> = dated
                .into_iter()
                .map(|(std::cmp::Reverse(date), rows)| HistorySection {
                    key: format!("day-{}", date.format_iso()),
                    label: date.day_heading(today),
                    rows,
                })
                .collect();
            if !undated.is_empty() {
                sections.push(HistorySection {
                    key: "day-earlier".into(),
                    label: "Earlier".into(),
                    rows: undated,
                });
            }
            sections
        }
        HistoryGroup::ByWebsite => {
            let mut by_host: BTreeMap<String, Vec<HistoryRow>> = BTreeMap::new();
            for row in matched {
                by_host.entry(row.host.clone()).or_default().push(row);
            }
            let mut sections: Vec<HistorySection> = by_host
                .into_iter()
                .map(|(host, rows)| HistorySection {
                    key: format!("site-{host}"),
                    label: host,
                    rows,
                })
                .collect();
            match query.sort {
                HistorySort::MostRecent => sections.sort_by(|a, b| {
                    let a_key = a.rows.iter().map(|r| (r.last, r.source_index)).max();
                    let b_key = b.rows.iter().map(|r| (r.last, r.source_index)).max();
                    b_key.cmp(&a_key).then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
                }),
                HistorySort::MostVisited => sections.sort_by(|a, b| {
                    let a_v: u64 = a.rows.iter().map(|r| r.visits as u64).sum();
                    let b_v: u64 = b.rows.iter().map(|r| r.visits as u64).sum();
                    b_v.cmp(&a_v).then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
                }),
                HistorySort::AZ => sections.sort_by(|a, b| a.label.to_lowercase().cmp(&b.label.to_lowercase())),
            }
            sections
        }
    }
}

fn sort_rows(rows: &mut [HistoryRow], sort: HistorySort) {
    match sort {
        HistorySort::MostRecent => rows.sort_by(|a, b| {
            b.last
                .cmp(&a.last)
                .then_with(|| b.source_index.cmp(&a.source_index))
                .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
        }),
        HistorySort::MostVisited => rows.sort_by(|a, b| {
            b.visits
                .cmp(&a.visits)
                .then_with(|| b.last.cmp(&a.last))
                .then_with(|| b.source_index.cmp(&a.source_index))
        }),
        HistorySort::AZ => rows.sort_by(|a, b| {
            a.title
                .to_lowercase()
                .cmp(&b.title.to_lowercase())
                .then_with(|| b.last.cmp(&a.last))
        }),
    }
}

/// Returns the URLs in `history` that fall within `range` (across ALL websites, regardless of
/// active Timeline search/date filters, matching the Clear History confirmation dialog).
pub fn clear_urls(
    history: &[HistoryEntry],
    range: ClearRange,
    now_epoch: u64,
    today: LocalDate,
    resolve_ts: impl Fn(u64) -> Option<LocalStamp>,
) -> Vec<String> {
    history
        .iter()
        .filter(|h| in_clear_range(h.last, range, now_epoch, today, &resolve_ts))
        .map(|h| h.url.clone())
        .collect()
}

/// Whether a visit at `ts` falls within `range`.
pub(crate) fn in_clear_range(ts: u64, range: ClearRange, now_epoch: u64, today: LocalDate, resolve_ts: impl Fn(u64) -> Option<LocalStamp>) -> bool {
    match range {
        ClearRange::All => true,
        ClearRange::LastHour => ts >= EPOCH_TIMESTAMP_MIN && now_epoch.saturating_sub(ts) <= 3600 && ts <= now_epoch + 60,
        ClearRange::Today => resolve_ts(ts).is_some_and(|s| s.date == today),
        ClearRange::Last7Days => resolve_ts(ts).is_some_and(|s| {
            let diff = today.days_since_epoch() - s.date.days_since_epoch();
            (0..7).contains(&diff)
        }),
    }
}

/// Deterministic badge initial & subtle accent hex for a site host without a cached favicon.
pub fn site_badge(host: &str) -> (String, &'static str) {
    const PALETTE: [&str; 11] = [
        "#385949", "#DA342B", "#768E3C", "#242424", "#8D59DF",
        "#35363C", "#4685CD", "#84725A", "#57565A", "#2F3241", "#B35D38",
    ];
    let clean = host.trim().trim_start_matches("www.");
    let ch = clean.chars().find(|c| c.is_alphanumeric()).unwrap_or('•').to_ascii_uppercase();
    let mut hash: u64 = 5381;
    for b in clean.as_bytes() {
        hash = hash.wrapping_mul(33).wrapping_add(*b as u64);
    }
    let color = match clean.to_ascii_lowercase().as_str() {
        "fieldwork.press" => "#385949",
        "sbb.ch" => "#DA342B",
        "komoot.com" => "#768E3C",
        "notion.so" => "#242424",
        "figma.com" => "#8D59DF",
        "developer.apple.com" => "#35363C",
        "fonts.google.com" => "#4685CD",
        "forestis.it" => "#84725A",
        "schgaguler.com" => "#57565A",
        "github.com" => "#2F3241",
        "are.na" => "#B35D38",
        _ => PALETTE[(hash as usize) % PALETTE.len()],
    };
    (ch.to_string(), color)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn epoch_utc(y: i32, m: u8, d: u8, hh: u8, mm: u8) -> u64 {
        let days = LocalDate::new(y, m, d).unwrap().days_since_epoch();
        (days * 86_400 + hh as i64 * 3600 + mm as i64 * 60) as u64
    }

    #[test]
    fn civil_date_round_trips_and_headings_match_reference() {
        let today = LocalDate::new(2026, 12, 13).unwrap();
        assert_eq!(today.format_iso(), "2026-12-13");
        assert_eq!(LocalDate::parse_iso("2026-12-13"), Some(today));
        assert_eq!(LocalDate::parse_iso("2024-02-29"), LocalDate::new(2024, 2, 29));
        assert_eq!(LocalDate::parse_iso("2025-02-29"), None);
        assert_eq!(LocalDate::from_days_since_epoch(today.days_since_epoch()), today);
        assert_eq!(today.weekday(), 0, "2026-12-13 is Sunday");
        assert_eq!(today.day_heading(today), "Today");
        assert_eq!(today.sub_days(1).day_heading(today), "Yesterday");
        assert_eq!(today.sub_days(2).day_heading(today), "Friday, 11 December");
        assert_eq!(LocalDate::new(2025, 12, 11).unwrap().day_heading(today), "Thursday, 11 December 2025");
    }

    #[test]
    fn filters_sorts_groups_and_handles_legacy_counters() {
        let today = LocalDate::new(2026, 12, 13).unwrap();
        let now = epoch_utc(2026, 12, 13, 16, 0);
        let history = vec![
            HistoryEntry { url: "https://fieldwork.press/dolomites".into(), title: "The Dolomites — Fieldwork".into(), visits: 3, last: epoch_utc(2026, 12, 13, 15, 42) },
            HistoryEntry { url: "https://figma.com/air".into(), title: "Air · Component library".into(), visits: 17, last: epoch_utc(2026, 12, 13, 10, 24) },
            HistoryEntry { url: "https://forestis.it/rooms".into(), title: "Forestis — Rooms and suites".into(), visits: 3, last: epoch_utc(2026, 12, 12, 18, 54) },
            HistoryEntry { url: "https://komoot.com/tre-cime".into(), title: "Tre Cime di Lavaredo".into(), visits: 4, last: epoch_utc(2026, 12, 10, 13, 5) },
            HistoryEntry { url: "https://are.na/focus".into(), title: "Designing for focus".into(), visits: 2, last: epoch_utc(2026, 12, 5, 17, 11) },
            HistoryEntry { url: "https://legacy.example/old".into(), title: "Legacy entry".into(), visits: 5, last: 42 },
        ];
        let resolve = |ts: u64| LocalStamp::from_epoch_offset(ts, 0);

        // Default: All dates, Most recent, By date -> Today, Yesterday, Thursday 10 Dec, Saturday 5 Dec, Earlier.
        let q = HistoryQuery { search: "", date: DateFilter::All, from: None, to: None, sort: HistorySort::MostRecent, group: HistoryGroup::ByDate };
        let sections = build_timeline(&history, &q, today, resolve);
        let labels: Vec<&str> = sections.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(labels, ["Today", "Yesterday", "Thursday, 10 December", "Saturday, 5 December", "Earlier"]);
        assert_eq!(sections[0].rows[0].title, "The Dolomites — Fieldwork");
        assert_eq!(sections[0].rows[0].stamp.unwrap().time_hhmm(), "15:42");
        assert_eq!(sections[4].rows[0].title, "Legacy entry");
        assert!(sections[4].rows[0].stamp.is_none());

        // Last 7 days excludes 8-day-old and legacy undated.
        let q7 = HistoryQuery { date: DateFilter::Last7Days, ..q };
        let s7 = build_timeline(&history, &q7, today, resolve);
        let labels7: Vec<&str> = s7.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(labels7, ["Today", "Yesterday", "Thursday, 10 December"]);

        // Custom range (even when reversed) works inclusively.
        let qc = HistoryQuery {
            date: DateFilter::Custom,
            from: LocalDate::new(2026, 12, 12),
            to: LocalDate::new(2026, 12, 10),
            ..q
        };
        let sc = build_timeline(&history, &qc, today, resolve);
        let labelsc: Vec<&str> = sc.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(labelsc, ["Yesterday", "Thursday, 10 December"]);

        // By website + Most visited puts figma.com (17) first.
        let qw = HistoryQuery { sort: HistorySort::MostVisited, group: HistoryGroup::ByWebsite, ..q };
        let sw = build_timeline(&history, &qw, today, resolve);
        assert_eq!(sw[0].label, "figma.com");

        // Search matches title and host case-insensitively.
        let qs = HistoryQuery { search: "dolomites", ..q };
        let ss = build_timeline(&history, &qs, today, resolve);
        assert_eq!(ss.len(), 1);
        assert_eq!(ss[0].rows[0].url, "https://fieldwork.press/dolomites");

        // Clear ranges compute counts across ALL history regardless of filters.
        assert_eq!(clear_urls(&history, ClearRange::LastHour, now, today, resolve), vec!["https://fieldwork.press/dolomites"]);
        assert_eq!(clear_urls(&history, ClearRange::Today, now, today, resolve).len(), 2);
        assert_eq!(clear_urls(&history, ClearRange::Last7Days, now, today, resolve).len(), 4);
        assert_eq!(clear_urls(&history, ClearRange::All, now, today, resolve).len(), 6);
    }
}
