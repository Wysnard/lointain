//! Pure history timeline logic: local dates, filtering, sorting, grouping, and clear ranges.
//!
//! The timeline is built from pages and their visits ([`TimelineBuilder`]): by date, a page is one
//! row on each day it was visited; by website, one row. A page with no visit to date (an imported
//! bookmark, `last < EPOCH_TIMESTAMP_MIN`) stays under "All dates" in an "Earlier" group.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};

use crate::{JarId, url};

/// Minimum `HistoryEntry::last` value treated as a real Unix epoch timestamp in seconds
/// (2001-09-09 UTC). Smaller values mean no date: an imported bookmark has 1.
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

    /// As [`Self::day_heading`], short: `Today`, `10 Dec`, or `10 Dec 2025` for a prior year.
    pub fn day_short(self, today: LocalDate) -> String {
        let long = self.day_heading(today);
        match long.split_once(", ") {
            Some((_, date)) => {
                let mut words = date.split(' ');
                let (day, month) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
                let year = words.next().map(|y| format!(" {y}")).unwrap_or_default();
                format!("{day} {}{year}", month.get(..3).unwrap_or(month))
            }
            None => long,
        }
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

/// The first second of the local day `date`. Found by asking `resolve`, so a day the clocks change
/// on is as long as it was. `resolve` says nothing for times before [`EPOCH_TIMESTAMP_MIN`].
pub fn day_start(date: LocalDate, resolve: impl Fn(u64) -> Option<LocalStamp>) -> u64 {
    // No clock is more than 26 hours from UTC: outside at the first, inside at the last.
    let utc = date.days_since_epoch().saturating_mul(86_400);
    let at = |t: i64| u64::try_from(t).unwrap_or(0);
    let (mut outside, mut inside) = (at(utc.saturating_sub(26 * 3600)), at(utc.saturating_add(26 * 3600)));
    // Pre-2001 dates fall below `EPOCH_TIMESTAMP_MIN`, where `resolve` returns `None`:
    // return the clamped UTC midnight instead of drifting +26 hours or panicking.
    if inside < EPOCH_TIMESTAMP_MIN || resolve(inside).is_none() {
        return at(utc);
    }
    while inside - outside > 1 {
        let mid = outside + (inside - outside) / 2;
        if resolve(mid).is_some_and(|s| s.date >= date) { inside = mid } else { outside = mid }
    }
    inside
}

/// Which local day a time falls on. Each day's edges are looked for once, so a quarter of a
/// million visits ask the clock a few times a day, not once a visit.
struct Days<R> {
    resolve: R,
    /// Each day met: its first second, the next day's, and its date.
    known: BTreeMap<u64, (u64, LocalDate)>,
}

impl<R: Fn(u64) -> Option<LocalStamp>> Days<R> {
    fn of(&mut self, ts: u64) -> Option<LocalDate> {
        if let Some((_, &(end, date))) = self.known.range(..=ts).next_back()
            && ts < end
        {
            return Some(date);
        }
        let s = (self.resolve)(ts)?;
        // A day without a clock change is told by two looks at each edge.
        let edge = |guess: u64, date: LocalDate| {
            let on = |t: u64| (self.resolve)(t).is_some_and(|s| s.date >= date);
            if on(guess) && !on(guess.saturating_sub(1)) { guess } else { day_start(date, &self.resolve) }
        };
        let start = edge(ts - (u64::from(s.hour) * 3600 + u64::from(s.minute) * 60 + ts % 60).min(ts), s.date);
        let end = edge(start + 86_400, s.date.sub_days(-1));
        self.known.insert(start, (end, s.date));
        Some(s.date)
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

    /// What clearing this range at `now` takes: every visit from the first second up to (not
    /// including) the second. The dialog's count, the clearing and Chromium's copy all go by it.
    /// All history takes pages with no visit too, and whatever is visited meanwhile.
    pub fn span(self, now: u64, today: LocalDate, resolve: impl Fn(u64) -> Option<LocalStamp>) -> (u64, u64) {
        match self {
            ClearRange::LastHour => (now.saturating_sub(3600), now + 1),
            ClearRange::Today => (day_start(today, resolve), now + 1),
            ClearRange::Last7Days => (day_start(today.sub_days(6), resolve), now + 1),
            ClearRange::All => (0, u64::MAX),
        }
    }
}

/// Active filter, sort, and grouping query for the Timeline view.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HistoryQuery {
    /// Trimmed and in lower case ([`Self::searching`]).
    pub search: String,
    pub date: DateFilter,
    /// The custom range's days, either way round; `None` leaves that side open.
    pub from: Option<LocalDate>,
    pub to: Option<LocalDate>,
    pub sort: HistorySort,
    pub group: HistoryGroup,
}

/// The key of the group of pages with no visit to date.
const EARLIER: &str = "day-earlier";

impl HistoryQuery {
    /// Whether rows next to each other were visited one after the other.
    fn folds(&self) -> bool {
        self.group == HistoryGroup::ByDate && self.sort == HistorySort::MostRecent && self.search.is_empty()
    }

    pub fn searching(typed: &str) -> String {
        typed.trim().to_lowercase()
    }

    /// The visits the date filter lets through, as [`ClearRange::span`]. `None` for all dates.
    pub fn span(&self, today: LocalDate, resolve: impl Fn(u64) -> Option<LocalStamp>) -> Option<(u64, u64)> {
        let days = |a: LocalDate, b: LocalDate| (day_start(a, &resolve), day_start(b.sub_days(-1), &resolve));
        Some(match (self.date, self.from, self.to) {
            (DateFilter::All, ..) => return None,
            (DateFilter::Today, ..) => days(today, today),
            (DateFilter::Yesterday, ..) => days(today.sub_days(1), today.sub_days(1)),
            (DateFilter::Last7Days, ..) => days(today.sub_days(6), today),
            (DateFilter::Custom, Some(a), Some(b)) => days(a.min(b), a.max(b)),
            (DateFilter::Custom, Some(a), None) => (day_start(a, &resolve), u64::MAX),
            (DateFilter::Custom, None, Some(b)) => (0, day_start(b.sub_days(-1), &resolve)),
            (DateFilter::Custom, None, None) => (0, u64::MAX),
        })
    }
}

/// A timeline row, ready to draw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryRow {
    /// The page's id in the database.
    pub page: i64,
    pub url: String,
    pub title: String,
    pub host: String,
    /// The last visit this row stands for: that day's, or the page's.
    pub at: u64,
    pub stamp: Option<LocalStamp>,
    /// The login jar of the Space that visit was made in. An imported one has none.
    pub jar: Option<JarId>,
}

impl HistoryRow {
    /// The key of the group the row is in, in a list grouped by `group`.
    pub fn group_key(&self, group: HistoryGroup) -> String {
        match (group, self.stamp) {
            (HistoryGroup::ByWebsite, _) => format!("site-{}", self.host),
            (HistoryGroup::ByDate, Some(st)) => format!("day-{}", st.date.format_iso()),
            (HistoryGroup::ByDate, None) => EARLIER.into(),
        }
    }
}

/// A group of the Timeline list (either a calendar day or a website host).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimelineGroup {
    pub key: String,
    pub label: String,
    /// Its first row in [`Timeline::rows`], and how many it has.
    pub start: usize,
    pub count: usize,
}

/// Every row that answers a query, in order, by page id and visit time: what the rows say is read
/// a part at a time.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Timeline {
    pub groups: Vec<TimelineGroup>,
    pub rows: Vec<(i64, u64)>,
    /// How many different pages those are.
    pub pages: usize,
    /// Back-to-back rows of one site, each in one group, in order. Only by date, the most recent
    /// first and with no search: anywhere else neighbours were not visited one after the other.
    pub folds: Vec<Fold>,
}

/// Rows of a [`Timeline`] the list can show as one line: two or more, one after the other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fold {
    /// What the list calls it: its day, its site, and which of that site's folds that day it is,
    /// from the oldest. The same whichever of its rows go, and when newer ones come.
    pub key: String,
    pub group: usize,
    pub start: usize,
    pub count: usize,
}

/// What the list shows at one place: a group's heading, a row of it, or the one line of a fold,
/// which its rows follow while it is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimelineItem {
    Heading(usize),
    Row { group: usize, row: usize, folded: bool },
    Fold { fold: usize, open: bool },
}

impl Timeline {
    /// What the list shows, in order, while its first `read` rows are read: the lines about one of
    /// those. `open` says of each fold whether its rows show; with `folds` off there are none, only
    /// rows. Takes as long as `read`, however long the timeline is.
    pub fn lines(&self, read: usize, folds: bool, open: impl Fn(&Fold) -> bool) -> Vec<TimelineItem> {
        let mut out = Vec::with_capacity(read + read / 8);
        let mut next = if folds { self.folds.iter().enumerate().peekable() } else { [].iter().enumerate().peekable() };
        for (group, g) in self.groups.iter().enumerate().take_while(|(_, g)| g.start < read) {
            out.push(TimelineItem::Heading(group));
            let mut row = g.start;
            while row < (g.start + g.count).min(read) {
                match next.next_if(|(_, f)| f.start == row) {
                    Some((fold, f)) => {
                        let open = open(f);
                        out.push(TimelineItem::Fold { fold, open });
                        if open {
                            out.extend((row..(row + f.count).min(read)).map(|row| TimelineItem::Row { group, row, folded: true }));
                        }
                        row += f.count;
                    }
                    None => {
                        out.push(TimelineItem::Row { group, row, folded: false });
                        row += 1;
                    }
                }
            }
        }
        out
    }

    /// The first row the item needs read.
    pub fn first_row(&self, item: TimelineItem) -> usize {
        match item {
            TimelineItem::Heading(g) => self.groups[g].start,
            TimelineItem::Row { row, .. } => row,
            TimelineItem::Fold { fold, .. } => self.folds[fold].start,
        }
    }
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

/// What a page is called in the list: its title, or its address.
pub fn display_title(title: &str, raw_url: &str) -> String {
    let t = title.trim();
    if !t.is_empty() {
        return t.to_string();
    }
    if url::is_file(raw_url)
        && let Some(name) = url::decode_file_name(raw_url)
    {
        return name;
    }
    url::display(raw_url)
}

/// Builds a [`Timeline`]: give it every page ([`Self::page`]), then the visits in the query's span
/// ([`HistoryQuery::span`]), page by page and oldest first ([`Self::visit`]).
pub struct TimelineBuilder<'q, R> {
    query: &'q HistoryQuery,
    today: LocalDate,
    days: Days<R>,
    /// The pages the search lets through, and where each is.
    pages: Vec<PageFacts>,
    place: HashMap<i64, usize>,
    hosts: Vec<String>,
    host_place: HashMap<String, usize>,
    rows: Vec<RawRow>,
    distinct: usize,
    /// The page the visits are at, and whether it is in.
    at_page: Option<(i64, Option<usize>)>,
}

struct PageFacts {
    id: i64,
    visits: u32,
    /// In lower case, for A–Z only.
    title: String,
    /// Its place in `hosts`, by website or for the folds only.
    host: usize,
}

struct RawRow {
    /// Its place in `pages`.
    page: usize,
    at: u64,
    day: Option<LocalDate>,
}

impl<'q, R: Fn(u64) -> Option<LocalStamp>> TimelineBuilder<'q, R> {
    pub fn new(query: &'q HistoryQuery, today: LocalDate, resolve: R) -> Self {
        Self {
            query,
            today,
            days: Days { resolve, known: BTreeMap::new() },
            pages: vec![],
            place: HashMap::new(),
            hosts: vec![],
            host_place: HashMap::new(),
            rows: vec![],
            distinct: 0,
            at_page: None,
        }
    }

    pub fn page(&mut self, id: i64, raw_url: &str, title: &str, visits: u32, last: u64) {
        let q = self.query;
        // By date the sites are for the folds.
        let by_site = q.group == HistoryGroup::ByWebsite || q.folds();
        let searching = !q.search.is_empty();
        let title = if searching || q.sort == HistorySort::AZ { display_title(title, raw_url).to_lowercase() } else { String::new() };
        let host = if searching || by_site { host_label(raw_url) } else { String::new() };
        if searching && !title.contains(&q.search) && !raw_url.to_lowercase().contains(&q.search) && !host.to_lowercase().contains(&q.search) {
            return;
        }
        let host = match self.host_place.get(&host) {
            _ if !by_site => 0,
            Some(&i) => i,
            None => {
                self.hosts.push(host.clone());
                self.host_place.insert(host, self.hosts.len() - 1);
                self.hosts.len() - 1
            }
        };
        let place = self.pages.len();
        self.pages.push(PageFacts { id, visits, title: if q.sort == HistorySort::AZ { title } else { String::new() }, host });
        self.place.insert(id, place);
        // No visit will come for it: only its place among all dates.
        if last < EPOCH_TIMESTAMP_MIN && q.date == DateFilter::All {
            self.rows.push(RawRow { page: place, at: last, day: None });
            self.distinct += 1;
        }
    }

    pub fn visit(&mut self, page: i64, at: u64) {
        let same = self.at_page.is_some_and(|(p, _)| p == page);
        if !same {
            self.at_page = Some((page, self.place.get(&page).copied()));
        }
        let Some((_, Some(place))) = self.at_page else { return };
        let day = if self.query.group == HistoryGroup::ByDate { self.days.of(at) } else { None };
        match self.rows.last_mut() {
            Some(row) if same && row.day == day => row.at = at,
            _ => self.rows.push(RawRow { page: place, at, day }),
        }
        self.distinct += usize::from(!same);
    }

    pub fn finish(self) -> Timeline {
        let Self { query, today, pages, hosts, mut rows, distinct, .. } = self;
        let within = |a: &RawRow, b: &RawRow| {
            let (p, q) = (&pages[a.page], &pages[b.page]);
            let recent = (b.at, q.id).cmp(&(a.at, p.id));
            match query.sort {
                HistorySort::MostRecent => recent,
                HistorySort::MostVisited => q.visits.cmp(&p.visits).then(recent),
                HistorySort::AZ => p.title.cmp(&q.title).then(recent),
            }
        };
        let mut groups: Vec<TimelineGroup> = vec![];
        let mut group = |start: usize, count: usize, key: String, label: String| groups.push(TimelineGroup { key, label, start, count });
        match query.group {
            HistoryGroup::ByDate => {
                // The newest day first; no day at all comes last.
                rows.sort_unstable_by(|a, b| b.day.cmp(&a.day).then_with(|| within(a, b)));
                let mut start = 0;
                for day in rows.chunk_by(|a, b| a.day == b.day) {
                    match day[0].day {
                        Some(d) => group(start, day.len(), format!("day-{}", d.format_iso()), d.day_heading(today)),
                        None => group(start, day.len(), EARLIER.into(), "Earlier".into()),
                    }
                    start += day.len();
                }
            }
            HistoryGroup::ByWebsite => {
                // Each site by its latest visit or its visits in all; its name settles a tie.
                let mut weight = vec![0u64; hosts.len()];
                for r in &rows {
                    let w = &mut weight[pages[r.page].host];
                    match query.sort {
                        HistorySort::MostRecent => *w = (*w).max(r.at),
                        HistorySort::MostVisited => *w += u64::from(pages[r.page].visits),
                        HistorySort::AZ => {}
                    }
                }
                let mut order: Vec<usize> = (0..hosts.len()).collect();
                order.sort_by_cached_key(|&h| (Reverse(weight[h]), hosts[h].to_lowercase()));
                let mut rank = vec![0; hosts.len()];
                order.iter().enumerate().for_each(|(i, &h)| rank[h] = i);
                let site = |r: &RawRow| pages[r.page].host;
                rows.sort_unstable_by(|a, b| rank[site(a)].cmp(&rank[site(b)]).then_with(|| within(a, b)));
                let mut start = 0;
                for of_site in rows.chunk_by(|a, b| site(a) == site(b)) {
                    let host = &hosts[site(&of_site[0])];
                    group(start, of_site.len(), format!("site-{host}"), host.clone());
                    start += of_site.len();
                }
            }
        }
        let mut folds: Vec<Fold> = vec![];
        if query.folds() {
            for (group, g) in groups.iter().enumerate().filter(|(_, g)| g.key != EARLIER) {
                let (mut start, first) = (g.start, folds.len());
                for run in rows[g.start..g.start + g.count].chunk_by(|a, b| pages[a.page].host == pages[b.page].host) {
                    if run.len() > 1 {
                        folds.push(Fold { key: hosts[pages[run[0].page].host].clone(), group, start, count: run.len() });
                    }
                    start += run.len();
                }
                let mut of_site: HashMap<String, usize> = HashMap::new();
                for f in folds[first..].iter_mut().rev() {
                    let nth = of_site.entry(f.key.clone()).or_default();
                    *nth += 1;
                    f.key = format!("fold-{}-{}-{nth}", g.key, f.key);
                }
            }
        }
        Timeline { groups, folds, rows: rows.iter().map(|r| (pages[r.page].id, r.at)).collect(), pages: distinct }
    }
}

/// The letter on the tile of a site without a cached favicon, and the site's own colour where it is
/// known. Any other site takes one of the look's (`Look::badge_for`).
pub fn site_badge(host: &str) -> (String, Option<&'static str>) {
    let clean = host.trim().trim_start_matches("www.");
    let ch = clean.chars().find(|c| c.is_alphanumeric()).unwrap_or('•').to_ascii_uppercase();
    let color = match clean.to_ascii_lowercase().as_str() {
        "fieldwork.press" => Some("#385949"),
        "sbb.ch" => Some("#DA342B"),
        "komoot.com" => Some("#768E3C"),
        "notion.so" => Some("#242424"),
        "figma.com" => Some("#8D59DF"),
        "developer.apple.com" => Some("#35363C"),
        "fonts.google.com" => Some("#4685CD"),
        "forestis.it" => Some("#84725A"),
        "schgaguler.com" => Some("#57565A"),
        "github.com" => Some("#2F3241"),
        "are.na" => Some("#B35D38"),
        _ => None,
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
        let short = |back| today.sub_days(back).day_short(today);
        assert_eq!([short(0), short(1), short(3), short(367)], ["Today", "Yesterday", "10 Dec", "11 Dec 2025"]);
    }

    /// Pages (address, title, visits counted) with their visits; ids go by place, from 1.
    type Pages<'a> = &'a [(&'a str, &'a str, u32, &'a [u64])];

    fn timeline(pages: Pages, q: &HistoryQuery, today: LocalDate, resolve: impl Fn(u64) -> Option<LocalStamp>) -> Timeline {
        let span = q.span(today, &resolve).unwrap_or((0, u64::MAX));
        let mut b = TimelineBuilder::new(q, today, &resolve);
        for (i, (url, title, visits, at)) in pages.iter().enumerate() {
            b.page(i as i64 + 1, url, title, *visits, at.last().copied().unwrap_or(1));
        }
        for (i, (.., at)) in pages.iter().enumerate() {
            at.iter().filter(|t| span.0 <= **t && **t < span.1).for_each(|t| b.visit(i as i64 + 1, *t));
        }
        b.finish()
    }

    /// Each group as "label: page page ...".
    fn told(t: &Timeline) -> Vec<String> {
        t.groups
            .iter()
            .map(|g| format!("{}: {}", g.label, t.rows[g.start..g.start + g.count].iter().map(|r| r.0.to_string()).collect::<Vec<_>>().join(" ")))
            .collect()
    }

    #[test]
    fn a_page_is_on_each_day_it_was_visited_and_once_a_day() {
        let today = LocalDate::new(2026, 12, 13).unwrap();
        let on = |d, hh, mm| epoch_utc(2026, 12, d, hh, mm);
        let pages: Pages = &[
            ("https://fieldwork.press/dolomites", "The Dolomites — Fieldwork", 4, &[on(5, 9, 0), on(12, 8, 0), on(13, 9, 0), on(13, 15, 42)]),
            ("https://figma.com/air", "Air · Component library", 17, &[on(13, 10, 24)]),
            ("https://forestis.it/rooms", "Forestis — Rooms and suites", 3, &[on(12, 18, 54)]),
            ("https://figma.com/", "", 1, &[on(10, 13, 5)]),
            ("https://bookmark.example/old", "Bookmark", 1, &[]),
        ];
        let utc = |ts: u64| LocalStamp::from_epoch_offset(ts, 0);
        let q = HistoryQuery::default();
        let all = timeline(pages, &q, today, utc);
        assert_eq!(told(&all), ["Today: 1 2", "Yesterday: 3 1", "Thursday, 10 December: 4", "Saturday, 5 December: 1", "Earlier: 5"]);
        assert_eq!((all.rows[0], all.pages), ((1, on(13, 15, 42)), 5), "that day's last visit");

        let told_by = |q: HistoryQuery| told(&timeline(pages, &q, today, utc));
        assert_eq!(told_by(HistoryQuery { date: DateFilter::Yesterday, ..q.clone() }), ["Yesterday: 3 1"]);
        assert_eq!(told_by(HistoryQuery { date: DateFilter::Last7Days, ..q.clone() }), ["Today: 1 2", "Yesterday: 3 1", "Thursday, 10 December: 4"]);
        // A custom range works either way round, and open at one end; a page with no date is in none.
        let custom = HistoryQuery { date: DateFilter::Custom, from: LocalDate::new(2026, 12, 12), to: LocalDate::new(2026, 12, 10), ..q.clone() };
        assert_eq!(told_by(custom.clone()), ["Yesterday: 3 1", "Thursday, 10 December: 4"]);
        assert_eq!(told_by(HistoryQuery { from: None, ..custom.clone() }), ["Thursday, 10 December: 4", "Saturday, 5 December: 1"]);
        assert_eq!(told_by(HistoryQuery { to: None, ..custom.clone() }), ["Today: 1 2", "Yesterday: 3 1"]);
        assert_eq!(told_by(HistoryQuery { from: None, to: None, ..custom }).len(), 4);

        // By website a page is one row, whatever days it was visited on.
        let sites = HistoryQuery { group: HistoryGroup::ByWebsite, ..q.clone() };
        assert_eq!(told_by(sites.clone()), ["fieldwork.press: 1", "figma.com: 2 4", "forestis.it: 3", "bookmark.example: 5"]);
        assert_eq!(told_by(HistoryQuery { sort: HistorySort::MostVisited, ..sites.clone() })[0], "figma.com: 2 4");
        assert_eq!(told_by(HistoryQuery { sort: HistorySort::AZ, ..sites })[0], "bookmark.example: 5");
        // Sorting stays within each day.
        assert_eq!(told_by(HistoryQuery { sort: HistorySort::MostVisited, ..q.clone() })[..2], ["Today: 2 1", "Yesterday: 1 3"]);
        assert_eq!(told_by(HistoryQuery { sort: HistorySort::AZ, ..q.clone() })[..2], ["Today: 2 1", "Yesterday: 3 1"]);
        // Search: the title, the address and the site, in any case.
        for (typed, want) in [(" DOLOMITES ", "Today: 1"), ("com/AIR", "Today: 2"), ("forestis.it", "Yesterday: 3")] {
            assert_eq!(told_by(HistoryQuery { search: HistoryQuery::searching(typed), ..q.clone() })[0], want);
        }
    }

    /// Neighbours of one site in one day fold; the rows stay in order, each there once.
    #[test]
    fn back_to_back_visits_to_a_site_fold_into_one_line() {
        use TimelineItem::{Fold as Folded, Heading, Row};
        let today = LocalDate::new(2026, 12, 13).unwrap();
        let on = |d, hh| epoch_utc(2026, 12, d, hh, 0);
        let pages: Pages = &[
            ("https://a.example/1", "A one", 1, &[on(13, 9)]),
            ("https://a.example/2", "A two", 1, &[on(12, 23), on(13, 8)]),
            ("https://b.example/", "B", 1, &[on(12, 20)]),
            ("https://a.example/3", "A three", 1, &[on(12, 19)]),
            ("https://a.example/old", "A bookmark", 1, &[]),
            ("https://a.example/older", "Another", 1, &[]),
        ];
        let utc = |ts: u64| LocalStamp::from_epoch_offset(ts, 0);
        let q = HistoryQuery::default();
        let t = timeline(pages, &q, today, utc);
        assert_eq!(told(&t), ["Today: 1 2", "Yesterday: 2 3 4", "Earlier: 6 5"]);
        assert_eq!(t.folds, [Fold { key: "fold-day-2026-12-13-a.example-1".into(), group: 0, start: 0, count: 2 }], "not over midnight, not past another site, not with no date");
        let row = |group, row, folded| Row { group, row, folded };
        let rest = [Heading(1), row(1, 2, false), row(1, 3, false), row(1, 4, false), Heading(2), row(2, 5, false), row(2, 6, false)];
        let with = |first: &[TimelineItem]| [first, &rest].concat();
        assert_eq!(t.lines(7, true, |_| false), with(&[Heading(0), Folded { fold: 0, open: false }]));
        assert_eq!(t.lines(7, true, |_| true), with(&[Heading(0), Folded { fold: 0, open: true }, row(0, 0, true), row(0, 1, true)]));
        assert_eq!(t.lines(7, false, |_| true), with(&[Heading(0), row(0, 0, false), row(0, 1, false)]));

        assert_eq!(t.lines(1, true, |_| true), [Heading(0), Folded { fold: 0, open: true }, row(0, 0, true)], "only what is read");
        assert_eq!(t.lines(3, true, |_| false), [Heading(0), Folded { fold: 0, open: false }, Heading(1), row(1, 2, false)]);
        assert_eq!(t.lines(0, true, |_| true), []);

        for q in [HistoryQuery { search: "a".into(), ..q.clone() }, HistoryQuery { sort: HistorySort::AZ, ..q.clone() }, HistoryQuery { group: HistoryGroup::ByWebsite, ..q }] {
            assert_eq!(timeline(pages, &q, today, utc).folds, [], "{q:?}");
        }
    }

    /// Clocks an hour ahead of UTC until `T`, then level with it (or the other way), as at the end
    /// of summer time and its start: the day is 25 (or 23) hours long, and every visit keeps its day.
    #[test]
    fn a_day_the_clocks_change_on_is_as_long_as_it_was() {
        let change = epoch_utc(2026, 10, 25, 1, 0);
        for (before, after, hours) in [(3600, 0, 25), (0, 3600, 23)] {
            let local = move |ts: u64| LocalStamp::from_epoch_offset(ts, if ts < change { before } else { after });
            let day = LocalDate::new(2026, 10, 25).unwrap();
            let (start, end) = (day_start(day, local), day_start(day.sub_days(-1), local));
            assert_eq!(end - start, hours * 3600);
            let mut days = Days { resolve: local, known: BTreeMap::new() };
            for ts in (start - 90_000..end + 90_000).step_by(1777).chain([start - 1, start, end - 1, end]) {
                assert_eq!(days.of(ts), local(ts).map(|s| s.date), "{ts}");
            }
            assert!(days.known.len() <= 5, "the clock is not asked for each visit");
            assert_eq!(ClearRange::Today.span(end - 1, day, local), (start, end));
            assert_eq!(ClearRange::Last7Days.span(end - 1, day, local), (day_start(day.sub_days(6), local), end));
            assert_eq!(ClearRange::LastHour.span(end - 1, day, local), (end - 3601, end));
        }
        // Pre-2001 dates do not panic or drift +26h when resolve returns None below EPOCH_TIMESTAMP_MIN.
        let utc = |ts: u64| LocalStamp::from_epoch_offset(ts, 0);
        let d1999 = LocalDate::new(1999, 5, 1).unwrap();
        assert_eq!(day_start(d1999, utc), (d1999.days_since_epoch() * 86_400) as u64);
        assert_eq!(day_start(LocalDate::new(1970, 1, 1).unwrap(), utc), 0);
        assert_eq!(day_start(LocalDate::new(1960, 1, 1).unwrap(), utc), 0);
    }
}
