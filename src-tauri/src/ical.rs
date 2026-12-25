//! Reading an iCalendar file.
//!
//! Every calendar worth reading publishes one of these at a URL: Google's
//! "secret address in iCal format", Outlook's published link, iCloud, Fastmail.
//! No OAuth, no registration, no admin consent — the user pastes a link and
//! Chief can see their day. It is the calendar an organisation that refuses
//! third-party applications can still offer.
//!
//! This module is **pure**: text in, events out. Fetching lives next door in
//! [`crate::calendar`], so the whole of the parsing — which is where the
//! mistakes are — is testable without a server.
//!
//! ## What is supported, and what is not
//!
//! Stated exactly, because a calendar parser that quietly drops events is worse
//! than none: a person with four meetings sees an empty Tuesday and believes it.
//!
//! Supported: line unfolding, escaped text, `VEVENT` with `SUMMARY`, `DTSTART`,
//! `DTEND`, `DURATION`, `LOCATION`, `ORGANIZER`, `ATTENDEE`; times as UTC, as a
//! floating local time, as a `DATE` for an all-day event, and with a `TZID`
//! whose daylight-saving rules the file declares in its own `VTIMEZONE`;
//! `STATUS:CANCELLED` skipped; recurrence by `RRULE` for `DAILY`, `WEEKLY`,
//! `MONTHLY` and `YEARLY` with every selector exporters write (`INTERVAL`,
//! `COUNT`, `UNTIL`, `BYDAY` with or without a number, `BYMONTHDAY`, `BYMONTH`,
//! `BYSETPOS`, `WKST`); `EXDATE` exclusions; and `RECURRENCE-ID`, so one meeting
//! moved out of a series shows where it was moved to and not where it was.
//!
//! **Not supported**: `RDATE`, and `RECURRENCE-ID` with `RANGE=THISANDFUTURE`,
//! which moves only the one it names. A `TZID` with no `VTIMEZONE` in the file is
//! read as local time, which is right far more often than it is wrong and is the
//! only guess available without shipping a timezone database.
//!
//! A series is expanded in the clock of the place it was written in and only
//! then moved to the reader's, one occurrence at a time. A 09:00 meeting stays at
//! 09:00 through both clock changes; adding one offset to the whole series would
//! put it an hour out for half the year.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Offset, TimeZone, Weekday};

/// One event, as it appears in the file before recurrence is expanded.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VEvent {
    pub summary: String,
    pub start: Moment,
    pub end: Option<Moment>,
    /// How long it lasts, where the file says that rather than when it ends.
    pub duration: Option<Duration>,
    pub location: Option<String>,
    pub organiser: Option<String>,
    pub attendees: Vec<String>,
    pub cancelled: bool,
    /// The `RRULE`, unparsed, or `None` for a one-off.
    pub rule: Option<String>,
    /// Dates and times this recurrence skips.
    pub exclusions: Vec<Moment>,
    /// The `UID`, so an override can be tied to the series it belongs to.
    pub uid: String,
    /// The occurrence of `uid`'s series this event replaces, when it replaces one.
    pub replaces: Option<Moment>,
}

/// When something happens, before it is placed on a clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Moment {
    /// A time with no zone, which means local wherever it is read.
    Local(NaiveDateTime),
    /// A time in UTC.
    Utc(NaiveDateTime),
    /// A time on the clock of a place the file describes.
    Zoned(NaiveDateTime, Arc<Zone>),
    /// A whole day.
    Day(NaiveDate),
}

impl Default for Moment {
    fn default() -> Self {
        Self::Day(NaiveDate::default())
    }
}

impl Moment {
    /// What the clock reads where this was written.
    fn wall(&self) -> NaiveDateTime {
        match self {
            Self::Local(at) | Self::Utc(at) | Self::Zoned(at, _) => *at,
            Self::Day(day) => day.and_time(NaiveTime::MIN),
        }
    }

    /// The same kind of moment, in the same place, at another reading.
    fn at(&self, wall: NaiveDateTime) -> Self {
        match self {
            Self::Local(_) => Self::Local(wall),
            Self::Utc(_) => Self::Utc(wall),
            Self::Zoned(_, zone) => Self::Zoned(wall, Arc::clone(zone)),
            Self::Day(_) => Self::Day(wall.date()),
        }
    }

    /// What the reader's clock says at this moment.
    fn local<Tz: TimeZone>(&self, reader: &Tz) -> NaiveDateTime {
        match self {
            Self::Local(at) => *at,
            Self::Day(day) => day.and_time(NaiveTime::MIN),
            Self::Utc(at) => from_utc(*at, reader),
            Self::Zoned(at, zone) => from_utc(*at - Duration::seconds(zone.offset(*at)), reader),
        }
    }

    const fn is_all_day(&self) -> bool {
        matches!(self, Self::Day(_))
    }
}

fn from_utc<Tz: TimeZone>(at: NaiveDateTime, reader: &Tz) -> NaiveDateTime {
    at + Duration::seconds(i64::from(
        reader.offset_from_utc_datetime(&at).fix().local_minus_utc(),
    ))
}

/// A `VTIMEZONE`: every change of the clock it declares.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Zone {
    changes: Vec<Change>,
}

/// One `STANDARD` or `DAYLIGHT` block: from this moment, this offset.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Change {
    start: NaiveDateTime,
    before: i32,
    after: i32,
    rule: Option<Rule>,
}

impl Zone {
    /// Seconds ahead of UTC when the clock here reads `wall`.
    ///
    /// The change that happened last is the one in force. A clock that has not
    /// changed yet is still on what the first change moved it from.
    fn offset(&self, wall: NaiveDateTime) -> i64 {
        let latest = self
            .changes
            .iter()
            .filter_map(|change| Some((change.last_before(wall)?, change.after)))
            .max_by_key(|(at, _)| *at);

        i64::from(latest.map_or_else(
            || {
                self.changes
                    .iter()
                    .min_by_key(|change| change.start)
                    .map_or(0, |first| first.before)
            },
            |(_, after)| after,
        ))
    }
}

impl Change {
    /// The last time this change happened at or before `wall`.
    fn last_before(&self, wall: NaiveDateTime) -> Option<NaiveDateTime> {
        if self.start > wall {
            return None;
        }

        let Some(rule) = &self.rule else {
            return Some(self.start);
        };

        // A yearly rule from 1601 or 1970: only this year and last can matter.
        [wall.year(), wall.year() - 1]
            .into_iter()
            .flat_map(|year| rule.in_year(year, self.start))
            .filter(|at| *at >= self.start && *at <= wall)
            .filter(|at| {
                rule.until
                    .as_ref()
                    .map_or(true, |until| *at <= until.wall())
            })
            .max()
            .or_else(|| rule.until.is_some().then_some(self.start))
    }
}

/// One line of an iCalendar file, split into what it is and what it says.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Line {
    name: String,
    /// The parameters after the name, e.g. `TZID=Europe/Madrid`.
    params: HashMap<String, String>,
    value: String,
}

/// Undo RFC 5545's line folding.
///
/// A long line is wrapped by inserting CRLF and a single space or tab, and the
/// continuation must be glued back on before anything else looks at it — read
/// naively, every long `SUMMARY` is silently truncated at 75 octets.
fn unfold(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();

    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);

        match line.strip_prefix([' ', '\t']) {
            Some(continuation) => {
                if let Some(last) = lines.last_mut() {
                    last.push_str(continuation);
                } else {
                    lines.push(continuation.to_string());
                }
            }
            None => lines.push(line.to_string()),
        }
    }

    lines
}

/// Split one unfolded line into its name, parameters and value.
fn read_line(line: &str) -> Option<Line> {
    // A quoted parameter may hold a colon or a semicolon of its own, as
    // `TZID="(UTC+00:00) London"` does, so neither ends anything inside quotes.
    let mut quoted = false;
    let mut cuts = Vec::new();
    let mut colon = None;

    for (at, character) in line.char_indices() {
        match character {
            '"' => quoted = !quoted,
            ';' if !quoted => cuts.push(at),
            ':' if !quoted => {
                colon = Some(at);
                break;
            }
            _ => {}
        }
    }

    // An odd quote mark is a file's mistake; read the line as if it had none.
    let colon = colon.or_else(|| line.find(':'))?;
    let mut parts = Vec::with_capacity(cuts.len() + 1);
    let mut from = 0;
    for cut in cuts.into_iter().filter(|cut| *cut < colon) {
        parts.push(&line[from..cut]);
        from = cut + 1;
    }
    parts.push(&line[from..colon]);

    let mut parts = parts.into_iter();
    let name = parts.next()?.to_ascii_uppercase();

    let params = parts
        .filter_map(|part| part.split_once('='))
        .map(|(key, value)| {
            (
                key.to_ascii_uppercase(),
                value.trim_matches('"').to_string(),
            )
        })
        .collect();

    Some(Line {
        name,
        params,
        value: line[colon + 1..].to_string(),
    })
}

/// Undo the escaping RFC 5545 applies to text values.
fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();

    while let Some(character) = chars.next() {
        if character != '\\' {
            out.push(character);
            continue;
        }

        match chars.next() {
            Some('n' | 'N') => out.push('\n'),
            Some(escaped) => out.push(escaped),
            None => out.push('\\'),
        }
    }

    out
}

/// `20260829T093000Z`, `20260829T093000`, or `20260829`.
fn read_moment(line: &Line, zones: &HashMap<String, Arc<Zone>>) -> Option<Moment> {
    let value = line.value.trim();

    if line.params.get("VALUE").is_some_and(|kind| kind == "DATE") || value.len() == 8 {
        return NaiveDate::parse_from_str(value, "%Y%m%d")
            .ok()
            .map(Moment::Day);
    }

    if let Some(stamp) = value.strip_suffix('Z') {
        return NaiveDateTime::parse_from_str(stamp, "%Y%m%dT%H%M%S")
            .ok()
            .map(Moment::Utc);
    }

    let at = NaiveDateTime::parse_from_str(value, "%Y%m%dT%H%M%S").ok()?;

    // A TZID the file itself declared. Without one this is a floating time,
    // which RFC 5545 says is local wherever it is read — which is here.
    match line.params.get("TZID").and_then(|id| zones.get(id)) {
        Some(zone) => Some(Moment::Zoned(at, Arc::clone(zone))),
        None => Some(Moment::Local(at)),
    }
}

/// The clock changes each `VTIMEZONE` in this file declares, so a `TZID` can be
/// placed without shipping a timezone database.
fn read_zones(lines: &[String]) -> HashMap<String, Arc<Zone>> {
    let mut zones = HashMap::new();
    let mut current: Option<(String, Zone)> = None;
    let mut change: Option<Change> = None;

    for line in lines {
        let Some(parsed) = read_line(line) else {
            continue;
        };

        match (parsed.name.as_str(), parsed.value.as_str()) {
            ("BEGIN", "VTIMEZONE") => current = Some((String::new(), Zone::default())),
            ("END", "VTIMEZONE") => {
                if let Some((id, zone)) = current.take() {
                    if !id.is_empty() && !zone.changes.is_empty() {
                        zones.insert(id, Arc::new(zone));
                    }
                }
            }
            ("BEGIN", "STANDARD" | "DAYLIGHT") if current.is_some() => {
                change = Some(Change::default());
            }
            ("END", "STANDARD" | "DAYLIGHT") => {
                if let (Some((_, zone)), Some(done)) = (current.as_mut(), change.take()) {
                    zone.changes.push(done);
                }
            }
            ("TZID", id) => {
                if let Some((name, _)) = current.as_mut() {
                    *name = id.to_string();
                }
            }
            (name, value) => {
                let Some(change) = change.as_mut() else {
                    continue;
                };

                match name {
                    "TZOFFSETFROM" => change.before = read_offset(value).unwrap_or(0),
                    "TZOFFSETTO" => change.after = read_offset(value).unwrap_or(0),
                    "DTSTART" => {
                        change.start = read_moment(&parsed, &HashMap::new())
                            .map(|at| at.wall())
                            .unwrap_or_default();
                    }
                    "RRULE" => change.rule = Rule::read(value),
                    _ => {}
                }
            }
        }
    }

    zones
}

/// `+0200`, `-0530`, `+020000`.
fn read_offset(value: &str) -> Option<i32> {
    let (sign, digits) = match value.chars().next()? {
        '+' => (1, &value[1..]),
        '-' => (-1, &value[1..]),
        _ => (1, value),
    };

    if digits.len() < 4 {
        return None;
    }

    let hours: i32 = digits.get(0..2)?.parse().ok()?;
    let minutes: i32 = digits.get(2..4)?.parse().ok()?;
    let seconds: i32 = digits.get(4..6).and_then(|s| s.parse().ok()).unwrap_or(0);

    Some(sign * (hours * 3600 + minutes * 60 + seconds))
}

/// Every `VEVENT` in the file, unexpanded.
#[must_use]
pub fn parse(text: &str) -> Vec<VEvent> {
    let lines = unfold(text);
    let zones = read_zones(&lines);

    let mut events = Vec::new();
    let mut current: Option<VEvent> = None;
    // An alarm inside an event carries a SUMMARY and an ATTENDEE of its own, and
    // neither is the meeting's.
    let mut inside = 0_usize;

    for line in &lines {
        let Some(parsed) = read_line(line) else {
            continue;
        };

        match parsed.name.as_str() {
            "BEGIN" if parsed.value == "VEVENT" => {
                current = Some(VEvent::default());
                inside = 0;
            }
            "END" if parsed.value == "VEVENT" => {
                if let Some(event) = current.take() {
                    events.push(event);
                }
            }
            "BEGIN" => inside += 1,
            "END" => inside = inside.saturating_sub(1),
            _ => {
                if let Some(event) = current.as_mut().filter(|_| inside == 0) {
                    fill(event, &parsed, &zones);
                }
            }
        }
    }

    events
}

/// Put one line into the event being built.
fn fill(event: &mut VEvent, line: &Line, zones: &HashMap<String, Arc<Zone>>) {
    match line.name.as_str() {
        "UID" => event.uid = line.value.clone(),
        "SUMMARY" => event.summary = unescape(&line.value),
        "LOCATION" => event.location = Some(unescape(&line.value)).filter(|it| !it.is_empty()),
        "DTSTART" => {
            if let Some(moment) = read_moment(line, zones) {
                event.start = moment;
            }
        }
        "DTEND" => event.end = read_moment(line, zones),
        "DURATION" => event.duration = read_duration(&line.value),
        "RECURRENCE-ID" => event.replaces = read_moment(line, zones),
        "STATUS" => event.cancelled = line.value.eq_ignore_ascii_case("CANCELLED"),
        "RRULE" => event.rule = Some(line.value.clone()),
        "ORGANIZER" => event.organiser = Some(person(line)),
        "ATTENDEE" => event.attendees.push(person(line)),
        "EXDATE" => {
            for part in line.value.split(',') {
                let one = Line {
                    name: "EXDATE".to_string(),
                    params: line.params.clone(),
                    value: part.to_string(),
                };

                if let Some(moment) = read_moment(&one, zones) {
                    event.exclusions.push(moment);
                }
            }
        }
        _ => {}
    }
}

/// `PT1H30M`, `P1D` and the rest of what a `DURATION` may say.
fn read_duration(value: &str) -> Option<Duration> {
    let text = value.trim().strip_prefix('P')?;
    let mut total = Duration::zero();
    let mut digits = String::new();

    for character in text.chars() {
        match character {
            '0'..='9' => digits.push(character),
            'T' => {}
            unit => {
                let count: i64 = digits.parse().ok()?;
                digits.clear();
                total = total
                    + match unit {
                        'W' => Duration::try_weeks(count)?,
                        'D' => Duration::try_days(count)?,
                        'H' => Duration::try_hours(count)?,
                        'M' => Duration::try_minutes(count)?,
                        'S' => Duration::try_seconds(count)?,
                        _ => return None,
                    };
            }
        }
    }

    Some(total)
}

/// A name where the file gives one, and never a bare mailbox address.
///
/// The same rule `microsoft.rs` follows: this text goes to the model, and an
/// address is more identifying than any answer needs.
fn person(line: &Line) -> String {
    line.params
        .get("CN")
        .map(|name| unescape(name))
        .unwrap_or_else(|| {
            line.value.rsplit_once('@').map_or_else(
                || line.value.clone(),
                |(local, _)| local.trim_start_matches("mailto:").to_string(),
            )
        })
}

/// One dated instance of an event, placed on the local clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Occurrence {
    pub summary: String,
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
    pub location: Option<String>,
    pub organiser: Option<String>,
    pub attendees: Vec<String>,
    pub all_day: bool,
}

/// How long an event with no `DTEND` is assumed to last.
const ASSUMED_LENGTH: i64 = 30;

/// How many periods a rule is followed for before it is given up on.
///
/// Reached only by a rule that counts its occurrences or matches nothing: any
/// other starts beside the window rather than at the series' first day.
const MAX_STEPS: u32 = 4_000;

/// Every occurrence of `events` that overlaps the reader's `from..to`.
///
/// `reader` is the time zone the answer is wanted in. An event under way when
/// the window opens is in it, so the third day of a week's leave shows it.
#[must_use]
pub fn occurrences<Tz: TimeZone>(
    events: &[VEvent],
    from: NaiveDateTime,
    to: NaiveDateTime,
    reader: &Tz,
) -> Vec<Occurrence> {
    // The occurrences somebody moved or called off on their own. Each is written
    // as an event beside its series, so the series must not show it as well.
    let replaced: HashSet<(&str, NaiveDateTime)> = events
        .iter()
        .filter_map(|event| Some((event.uid.as_str(), event.replaces.as_ref()?.local(reader))))
        .collect();

    let mut found = Vec::new();

    for event in events {
        if event.cancelled {
            continue;
        }

        let excluded: Vec<NaiveDateTime> = event
            .exclusions
            .iter()
            .map(|moment| moment.local(reader))
            .collect();
        let first = event.start.wall();
        let length = length_of(event, reader);

        // A day either side: the place a series was written in and the reader
        // can disagree about the date by that much.
        let slack = Duration::days(1);
        let starts = match event.rule.as_deref().and_then(Rule::read) {
            Some(rule) if event.replaces.is_none() => {
                rule.expand(&event.start, from - length - slack, to + slack)
            }
            // Not recurring, or a rule this cannot read, so it is the one-off it
            // was defined as. Showing a meeting on a day it does not happen is
            // worse than missing a series.
            _ => vec![first],
        };

        for wall in starts {
            let start = event.start.at(wall).local(reader);

            if start >= to || (start + length <= from && start < from) {
                continue;
            }

            if excluded.contains(&start)
                || (event.replaces.is_none() && replaced.contains(&(event.uid.as_str(), start)))
            {
                continue;
            }

            found.push(Occurrence {
                summary: event.summary.clone(),
                start,
                end: start + length,
                location: event.location.clone(),
                organiser: event.organiser.clone(),
                attendees: event.attendees.clone(),
                all_day: event.start.is_all_day(),
            });
        }
    }

    found.sort_by_key(|one| one.start);
    found
}

fn length_of<Tz: TimeZone>(event: &VEvent, reader: &Tz) -> Duration {
    event
        .end
        .as_ref()
        .map(|end| end.local(reader) - event.start.local(reader))
        .or(event.duration)
        .filter(|length| *length > Duration::zero())
        .unwrap_or_else(|| {
            if event.start.is_all_day() {
                Duration::days(1)
            } else {
                Duration::minutes(ASSUMED_LENGTH)
            }
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Frequency {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

/// An `RRULE`, as far as this module understands one.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Rule {
    frequency: Frequency,
    interval: u32,
    count: Option<usize>,
    until: Option<Moment>,
    /// The days it falls on, each with the number in front of it: `2MO` is the
    /// second Monday and `-1FR` the last Friday.
    days: Vec<(i32, Weekday)>,
    month_days: Vec<i32>,
    months: Vec<u32>,
    positions: Vec<i32>,
    week_start: Weekday,
}

impl Rule {
    /// `None` for anything unsupported, so the caller can treat the event as a
    /// one-off rather than place it on a day it does not happen.
    fn read(text: &str) -> Option<Self> {
        let mut frequency = None;
        let mut rule = Self {
            frequency: Frequency::Daily,
            interval: 1,
            count: None,
            until: None,
            days: Vec::new(),
            month_days: Vec::new(),
            months: Vec::new(),
            positions: Vec::new(),
            week_start: Weekday::Mon,
        };

        for part in text.trim().split(';').filter(|part| !part.is_empty()) {
            let (key, value) = part.split_once('=')?;

            match key.to_ascii_uppercase().as_str() {
                "FREQ" => {
                    frequency = match value.to_ascii_uppercase().as_str() {
                        "DAILY" => Some(Frequency::Daily),
                        "WEEKLY" => Some(Frequency::Weekly),
                        "MONTHLY" => Some(Frequency::Monthly),
                        "YEARLY" => Some(Frequency::Yearly),
                        // SECONDLY, MINUTELY, HOURLY: not a calendar anyone keeps.
                        _ => return None,
                    };
                }
                "INTERVAL" => rule.interval = value.parse().ok()?,
                "COUNT" => rule.count = Some(value.parse().ok()?),
                "UNTIL" => {
                    let line = Line {
                        name: "UNTIL".to_string(),
                        params: HashMap::new(),
                        value: value.to_string(),
                    };

                    rule.until = Some(read_moment(&line, &HashMap::new())?);
                }
                "BYDAY" => rule.days = list(value, numbered_day)?,
                "BYMONTHDAY" => rule.month_days = list(value, |day| day.parse().ok())?,
                "BYMONTH" => rule.months = list(value, |month| month.parse().ok())?,
                "BYSETPOS" => rule.positions = list(value, |at| at.parse().ok())?,
                "WKST" => rule.week_start = weekday(value)?,
                // Anything else changes which dates are selected, so guessing
                // would put a meeting on a day it does not happen.
                _ => return None,
            }
        }

        // An interval of zero would step nowhere for ever.
        if rule.interval == 0 {
            return None;
        }

        rule.frequency = frequency?;
        Some(rule)
    }

    /// Every start in the window, on the clock the series was written in.
    fn expand(
        &self,
        start: &Moment,
        opens: NaiveDateTime,
        closes: NaiveDateTime,
    ) -> Vec<NaiveDateTime> {
        let first = start.wall();
        let anchor = self.period_of(first.date());
        // A series that counts has to be counted from its first day. Any other
        // can start beside the window, however many years old it is.
        let mut step = if self.count.is_some() || opens <= first {
            0
        } else {
            self.steps_between(anchor, self.period_of(opens.date()))
        };
        let last_step = step.saturating_add(MAX_STEPS);

        let mut found = Vec::new();
        let mut seen = 0;

        while step < last_step {
            let Some(period) = self.period_after(anchor, step) else {
                break;
            };
            if period.and_time(NaiveTime::MIN) > closes {
                break;
            }
            step += 1;

            for date in self.dates_in(period, first.date()) {
                let at = date.and_time(first.time());

                if at < first {
                    continue;
                }
                if self.is_past(start, at) || self.count.is_some_and(|count| seen >= count) {
                    return found;
                }

                seen += 1;
                if at >= opens && at <= closes {
                    found.push(at);
                }
            }
        }

        found
    }

    /// Whether `at` is after `UNTIL`, which is written in UTC for a series that
    /// has a time zone and as a bare date for one that has none.
    fn is_past(&self, start: &Moment, at: NaiveDateTime) -> bool {
        match &self.until {
            None => false,
            Some(Moment::Day(day)) => at.date() > *day,
            Some(Moment::Utc(until)) => match start {
                Moment::Zoned(_, zone) => at - Duration::seconds(zone.offset(at)) > *until,
                Moment::Day(_) => at.date() > until.date(),
                Moment::Utc(_) | Moment::Local(_) => at > *until,
            },
            Some(until) => at > until.wall(),
        }
    }

    /// The first day of the day, week, month or year `date` is in.
    fn period_of(&self, date: NaiveDate) -> NaiveDate {
        match self.frequency {
            Frequency::Daily => date,
            Frequency::Weekly => {
                let since = date.weekday().num_days_from_monday() + 7
                    - self.week_start.num_days_from_monday();
                date - Duration::days(i64::from(since % 7))
            }
            Frequency::Monthly => date.with_day(1).unwrap_or(date),
            Frequency::Yearly => NaiveDate::from_ymd_opt(date.year(), 1, 1).unwrap_or(date),
        }
    }

    /// How many whole steps of this rule fit between two periods.
    fn steps_between(&self, from: NaiveDate, to: NaiveDate) -> u32 {
        let units = match self.frequency {
            Frequency::Daily => (to - from).num_days(),
            Frequency::Weekly => (to - from).num_weeks(),
            Frequency::Monthly => months_between(from, to),
            Frequency::Yearly => i64::from(to.year() - from.year()),
        };

        u32::try_from(units.max(0) / i64::from(self.interval)).unwrap_or(0)
    }

    /// The period `step` steps after `anchor`.
    fn period_after(&self, anchor: NaiveDate, step: u32) -> Option<NaiveDate> {
        let units = self.interval.checked_mul(step)?;

        match self.frequency {
            Frequency::Daily => anchor.checked_add_days(chrono::Days::new(units.into())),
            Frequency::Weekly => {
                anchor.checked_add_days(chrono::Days::new(u64::from(units).checked_mul(7)?))
            }
            Frequency::Monthly => anchor.checked_add_months(chrono::Months::new(units)),
            Frequency::Yearly => {
                anchor.checked_add_months(chrono::Months::new(units.checked_mul(12)?))
            }
        }
    }

    /// The dates this rule picks out of one period, in order.
    fn dates_in(&self, period: NaiveDate, first: NaiveDate) -> Vec<NaiveDate> {
        let mut dates = match self.frequency {
            Frequency::Daily => self.kept([period]),
            Frequency::Weekly => {
                let days: Vec<Weekday> = if self.days.is_empty() {
                    vec![first.weekday()]
                } else {
                    self.days.iter().map(|(_, day)| *day).collect()
                };
                period
                    .iter_days()
                    .take(7)
                    .filter(|date| days.contains(&date.weekday()))
                    .filter(|date| self.months.is_empty() || self.months.contains(&date.month()))
                    .collect()
            }
            Frequency::Monthly => {
                if !self.months.is_empty() && !self.months.contains(&period.month()) {
                    return Vec::new();
                }
                self.in_month(period, first)
            }
            // `1TH` in a year with no month named is the first Thursday of the
            // year, which nothing this reads writes.
            Frequency::Yearly => {
                let months = if self.months.is_empty() {
                    vec![first.month()]
                } else {
                    self.months.clone()
                };
                months
                    .into_iter()
                    .filter_map(|month| NaiveDate::from_ymd_opt(period.year(), month, 1))
                    .flat_map(|month| self.in_month(month, first))
                    .collect()
            }
        };

        dates.sort_unstable();
        dates.dedup();

        if self.positions.is_empty() {
            return dates;
        }

        let mut picked: Vec<NaiveDate> = self
            .positions
            .iter()
            .filter_map(|position| dates.get(nth(*position, dates.len())?).copied())
            .collect();
        picked.sort_unstable();
        picked.dedup();
        picked
    }

    /// The dates in one month, from `BYMONTHDAY`, `BYDAY`, or the day it began.
    fn in_month(&self, month: NaiveDate, first: NaiveDate) -> Vec<NaiveDate> {
        let days: Vec<NaiveDate> = month
            .iter_days()
            .take_while(|date| date.month() == month.month())
            .collect();

        let by_number = |numbers: &[i32]| -> Vec<NaiveDate> {
            numbers
                .iter()
                .filter_map(|number| days.get(nth(*number, days.len())?).copied())
                .collect()
        };

        if self.days.is_empty() {
            // The 31st of a month with thirty days is no day at all, so a
            // meeting on it skips that month as every calendar does.
            return if self.month_days.is_empty() {
                by_number(&[i32::try_from(first.day()).unwrap_or(1)])
            } else {
                by_number(&self.month_days)
            };
        }

        let mut dates = Vec::new();
        for (number, day) in &self.days {
            let matching: Vec<NaiveDate> = days
                .iter()
                .copied()
                .filter(|date| date.weekday() == *day)
                .collect();

            if *number == 0 {
                dates.extend(matching);
            } else if let Some(at) = nth(*number, matching.len()) {
                dates.push(matching[at]);
            }
        }

        if !self.month_days.is_empty() {
            let allowed = by_number(&self.month_days);
            dates.retain(|date| allowed.contains(date));
        }

        dates
    }

    /// The dates of a daily rule that its selectors allow.
    fn kept(&self, dates: impl IntoIterator<Item = NaiveDate>) -> Vec<NaiveDate> {
        dates
            .into_iter()
            .filter(|date| self.months.is_empty() || self.months.contains(&date.month()))
            .filter(|date| {
                self.days.is_empty() || self.days.iter().any(|(_, day)| *day == date.weekday())
            })
            .filter(|date| {
                let last = days_in_month(date.year(), date.month()).unwrap_or(31);
                let day = i32::try_from(date.day()).unwrap_or(0);
                let from_end = day - i32::try_from(last).unwrap_or(31) - 1;
                self.month_days.is_empty()
                    || self.month_days.contains(&day)
                    || self.month_days.contains(&from_end)
            })
            .collect()
    }

    /// Every date of a yearly rule in `year`, for a clock change.
    fn in_year(&self, year: i32, start: NaiveDateTime) -> Vec<NaiveDateTime> {
        NaiveDate::from_ymd_opt(year, 1, 1)
            .map(|period| self.dates_in(period, start.date()))
            .unwrap_or_default()
            .into_iter()
            .map(|date| date.and_time(start.time()))
            .collect()
    }
}

/// Where the `number`th of `length` things is, counting from the end for a
/// negative one.
fn nth(number: i32, length: usize) -> Option<usize> {
    let length = i32::try_from(length).ok()?;
    let at = if number > 0 {
        number - 1
    } else {
        length + number
    };

    (number != 0 && (0..length).contains(&at))
        .then(|| usize::try_from(at).ok())
        .flatten()
}

fn months_between(from: NaiveDate, to: NaiveDate) -> i64 {
    i64::from(to.year() - from.year()) * 12 + i64::from(to.month()) - i64::from(from.month())
}

/// Every part of a comma-separated value, or nothing if one is unreadable.
fn list<T>(value: &str, read: impl Fn(&str) -> Option<T>) -> Option<Vec<T>> {
    value.split(',').map(|part| read(part.trim())).collect()
}

/// `MO`, `2MO` or `-1FR`, with zero for no number.
fn numbered_day(code: &str) -> Option<(i32, Weekday)> {
    let (number, day) = code.split_at(code.len().checked_sub(2)?);
    let number = if number.is_empty() {
        0
    } else {
        number.parse().ok()?
    };

    Some((number, weekday(day)?))
}

fn days_in_month(year: i32, month: u32) -> Option<u32> {
    let (next_year, next_month) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };

    let first_of_next = NaiveDate::from_ymd_opt(next_year, next_month, 1)?;

    Some(first_of_next.pred_opt()?.day())
}

fn weekday(code: &str) -> Option<Weekday> {
    match code.to_ascii_uppercase().as_str() {
        "MO" => Some(Weekday::Mon),
        "TU" => Some(Weekday::Tue),
        "WE" => Some(Weekday::Wed),
        "TH" => Some(Weekday::Thu),
        "FR" => Some(Weekday::Fri),
        "SA" => Some(Weekday::Sat),
        "SU" => Some(Weekday::Sun),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file with the shapes a real export actually contains.
    const CALENDAR: &str = "\
BEGIN:VCALENDAR\r
VERSION:2.0\r
BEGIN:VEVENT\r
UID:one@example.com\r
SUMMARY:Standup\r
DTSTART:20260829T073000Z\r
DTEND:20260829T074500Z\r
ORGANIZER;CN=Ana Silva:mailto:ana@example.com\r
ATTENDEE;CN=Sam Patel:mailto:sam@example.com\r
END:VEVENT\r
BEGIN:VEVENT\r
UID:two@example.com\r
SUMMARY:A meeting with a subject long enough that the exporter had to fold i\r
 t across two lines\r
DTSTART:20260829T090000Z\r
END:VEVENT\r
BEGIN:VEVENT\r
UID:three@example.com\r
SUMMARY:Cancelled thing\r
DTSTART:20260829T100000Z\r
STATUS:CANCELLED\r
END:VEVENT\r
END:VCALENDAR\r
";

    #[test]
    fn reads_the_events_in_a_file() {
        let events = parse(CALENDAR);

        assert_eq!(events.len(), 3);
        assert_eq!(events[0].summary, "Standup");
    }

    /// The trap that silently truncates every long subject.
    #[test]
    fn glues_a_folded_line_back_together() {
        let events = parse(CALENDAR);

        assert_eq!(
            events[1].summary,
            "A meeting with a subject long enough that the exporter had to fold it across two lines"
        );
    }

    #[test]
    fn reads_a_name_rather_than_a_mailbox() {
        let events = parse(CALENDAR);

        assert_eq!(events[0].organiser.as_deref(), Some("Ana Silva"));
        assert_eq!(events[0].attendees, vec!["Sam Patel"]);
    }

    #[test]
    fn falls_back_to_the_local_part_when_there_is_no_name() {
        let line = read_line("ATTENDEE:mailto:sam@example.com").expect("should parse");

        assert_eq!(person(&line), "sam");
    }

    #[test]
    fn notices_a_cancelled_event() {
        let events = parse(CALENDAR);

        assert!(!events[0].cancelled);
        assert!(events[2].cancelled);
    }

    #[test]
    fn unescapes_the_text_values() {
        assert_eq!(unescape(r"Retro\, then lunch"), "Retro, then lunch");
        assert_eq!(unescape(r"One\nTwo"), "One\nTwo");
        assert_eq!(unescape(r"A\;B"), "A;B");
    }

    #[test]
    fn reads_an_all_day_event_as_a_day_rather_than_a_midnight() {
        let events = parse("BEGIN:VEVENT\nSUMMARY:Off\nDTSTART;VALUE=DATE:20260829\nEND:VEVENT");

        assert_eq!(events[0].start, Moment::Day(from_ymd(2026, 8, 29)));
        assert!(events[0].start.is_all_day());
    }

    #[test]
    fn reads_a_floating_time_as_local() {
        let events = parse("BEGIN:VEVENT\nSUMMARY:Lunch\nDTSTART:20260829T123000\nEND:VEVENT");

        assert!(matches!(events[0].start, Moment::Local(_)));
    }

    #[test]
    fn places_a_zoned_time_with_the_offset_the_file_declares() {
        let text = "\
BEGIN:VCALENDAR
BEGIN:VTIMEZONE
TZID:Europe/Madrid
BEGIN:DAYLIGHT
TZOFFSETFROM:+0100
TZOFFSETTO:+0200
END:DAYLIGHT
END:VTIMEZONE
BEGIN:VEVENT
SUMMARY:Standup
DTSTART;TZID=Europe/Madrid:20260829T093000
END:VEVENT
END:VCALENDAR";

        // 09:30 in +0200 is 07:30 UTC.
        assert_eq!(
            parse(text)[0].start.local(&chrono::Utc),
            from_ymd(2026, 8, 29).and_hms_opt(7, 30, 0).expect("valid")
        );
    }

    #[test]
    fn reads_an_offset_in_every_shape_a_file_writes_it() {
        assert_eq!(read_offset("+0200"), Some(7_200));
        assert_eq!(read_offset("-0530"), Some(-19_800));
        assert_eq!(read_offset("+000000"), Some(0));
        assert_eq!(read_offset("nonsense"), None);
    }

    #[test]
    fn keeps_the_recurrence_rule_for_later() {
        let events = parse(
            "BEGIN:VEVENT\nSUMMARY:Standup\nDTSTART:20260824T073000Z\nRRULE:FREQ=WEEKLY;BYDAY=MO\nEND:VEVENT",
        );

        assert_eq!(events[0].rule.as_deref(), Some("FREQ=WEEKLY;BYDAY=MO"));
    }

    #[test]
    fn survives_a_line_it_does_not_understand() {
        let events = parse(
            "BEGIN:VEVENT\nX-MICROSOFT-SOMETHING:whatever\nSUMMARY:Standup\nDTSTART:20260829T073000Z\nEND:VEVENT",
        );

        assert_eq!(events.len(), 1);
        assert_eq!(events[0].summary, "Standup");
    }

    fn from_ymd(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).expect("a real date")
    }

    #[test]
    fn has_nothing_to_say_about_an_empty_file() {
        assert!(parse("").is_empty());
        assert!(parse("BEGIN:VCALENDAR\nEND:VCALENDAR").is_empty());
    }
}

#[cfg(test)]
mod recurrence {
    use super::*;

    /// Monday 24 August 2026, 09:30 local, half an hour long.
    fn standup(rule: Option<&str>) -> VEvent {
        VEvent {
            summary: "Standup".to_string(),
            start: Moment::Local(at(2026, 8, 24, 9, 30)),
            end: Some(Moment::Local(at(2026, 8, 24, 10, 0))),
            rule: rule.map(ToString::to_string),
            ..VEvent::default()
        }
    }

    fn at(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(year, month, day)
            .expect("a real date")
            .and_hms_opt(hour, minute, 0)
            .expect("a real time")
    }

    /// A window covering one whole local day.
    fn day(year: i32, month: u32, day: u32) -> (NaiveDateTime, NaiveDateTime) {
        (at(year, month, day, 0, 0), at(year, month, day, 23, 59))
    }

    fn summaries(found: &[Occurrence]) -> Vec<&str> {
        found.iter().map(|one| one.summary.as_str()).collect()
    }

    #[test]
    fn a_one_off_shows_on_its_own_day_and_no_other() {
        let events = [standup(None)];

        let (from, to) = day(2026, 8, 24);
        assert_eq!(
            summaries(&occurrences(&events, from, to, &chrono::Utc)),
            ["Standup"]
        );

        let (from, to) = day(2026, 8, 25);
        assert!(occurrences(&events, from, to, &chrono::Utc).is_empty());
    }

    /// The case the whole feature turns on: a work calendar is mostly these.
    #[test]
    fn a_weekly_standup_shows_up_every_week() {
        let events = [standup(Some("FREQ=WEEKLY;BYDAY=MO"))];

        // Six weeks later, still a Monday.
        let (from, to) = day(2026, 10, 5);
        assert_eq!(
            summaries(&occurrences(&events, from, to, &chrono::Utc)),
            ["Standup"],
            "a recurring meeting defined once must appear on later Mondays"
        );

        let (from, to) = day(2026, 10, 6);
        assert!(
            occurrences(&events, from, to, &chrono::Utc).is_empty(),
            "and not on the Tuesday"
        );
    }

    #[test]
    fn keeps_the_time_of_day_across_a_recurrence() {
        let (from, to) = day(2026, 10, 5);
        let found = occurrences(
            &[standup(Some("FREQ=WEEKLY;BYDAY=MO"))],
            from,
            to,
            &chrono::Utc,
        );

        assert_eq!(found[0].start, at(2026, 10, 5, 9, 30));
        assert_eq!(found[0].end, at(2026, 10, 5, 10, 0));
    }

    #[test]
    fn honours_an_interval() {
        let events = [standup(Some("FREQ=WEEKLY;INTERVAL=2;BYDAY=MO"))];

        let (from, to) = day(2026, 9, 7); // two weeks on
        assert_eq!(
            summaries(&occurrences(&events, from, to, &chrono::Utc)).len(),
            1
        );

        let (from, to) = day(2026, 8, 31); // one week on
        assert!(
            occurrences(&events, from, to, &chrono::Utc).is_empty(),
            "a fortnightly meeting is not a weekly one"
        );
    }

    #[test]
    fn stops_at_until() {
        let events = [standup(Some("FREQ=WEEKLY;BYDAY=MO;UNTIL=20260901T000000Z"))];

        let (from, to) = day(2026, 8, 31);
        assert_eq!(
            summaries(&occurrences(&events, from, to, &chrono::Utc)).len(),
            1
        );

        let (from, to) = day(2026, 9, 7);
        assert!(
            occurrences(&events, from, to, &chrono::Utc).is_empty(),
            "past UNTIL"
        );
    }

    #[test]
    fn stops_after_count() {
        let events = [standup(Some("FREQ=WEEKLY;BYDAY=MO;COUNT=2"))];

        let (from, to) = day(2026, 8, 31); // the second
        assert_eq!(
            summaries(&occurrences(&events, from, to, &chrono::Utc)).len(),
            1
        );

        let (from, to) = day(2026, 9, 7); // the third
        assert!(
            occurrences(&events, from, to, &chrono::Utc).is_empty(),
            "past COUNT"
        );
    }

    #[test]
    fn skips_a_cancelled_occurrence() {
        let mut event = standup(Some("FREQ=WEEKLY;BYDAY=MO"));
        event.exclusions.push(Moment::Local(at(2026, 10, 5, 9, 30)));

        let (from, to) = day(2026, 10, 5);
        assert!(
            occurrences(&[event], from, to, &chrono::Utc).is_empty(),
            "EXDATE is how a single occurrence is called off"
        );
    }

    #[test]
    fn never_shows_a_cancelled_series() {
        let mut event = standup(Some("FREQ=WEEKLY;BYDAY=MO"));
        event.cancelled = true;

        let (from, to) = day(2026, 10, 5);
        assert!(occurrences(&[event], from, to, &chrono::Utc).is_empty());
    }

    #[test]
    fn expands_a_daily_rule() {
        let events = [standup(Some("FREQ=DAILY"))];

        for date in [25, 26, 27] {
            let (from, to) = day(2026, 8, date);
            assert_eq!(
                summaries(&occurrences(&events, from, to, &chrono::Utc)).len(),
                1,
                "daily means the {date}th too"
            );
        }
    }

    #[test]
    fn expands_monthly_and_yearly_rules() {
        let (from, to) = day(2026, 11, 24);
        assert_eq!(
            summaries(&occurrences(
                &[standup(Some("FREQ=MONTHLY"))],
                from,
                to,
                &chrono::Utc
            ))
            .len(),
            1
        );

        let (from, to) = day(2027, 8, 24);
        assert_eq!(
            summaries(&occurrences(
                &[standup(Some("FREQ=YEARLY"))],
                from,
                to,
                &chrono::Utc
            ))
            .len(),
            1
        );
    }

    #[test]
    fn reads_several_days_in_one_byday() {
        let events = [standup(Some("FREQ=WEEKLY;BYDAY=MO,WE,FR"))];

        for (date, expected) in [(26, 1), (27, 0), (28, 1)] {
            let (from, to) = day(2026, 8, date);
            assert_eq!(
                occurrences(&events, from, to, &chrono::Utc).len(),
                expected,
                "the {date}th"
            );
        }
    }

    #[test]
    fn places_an_all_day_event_on_its_day() {
        let event = VEvent {
            summary: "Off".to_string(),
            start: Moment::Day(NaiveDate::from_ymd_opt(2026, 8, 24).expect("real")),
            ..VEvent::default()
        };

        let (from, to) = day(2026, 8, 24);
        let found = occurrences(&[event], from, to, &chrono::Utc);

        assert_eq!(summaries(&found), ["Off"]);
        assert!(
            found[0].all_day,
            "and says it is one, so it is not shown at midnight"
        );
    }

    /// A malformed or unbounded rule must not spin.
    #[test]
    fn refuses_to_run_away_on_a_rule_it_cannot_finish() {
        let events = [standup(Some("FREQ=DAILY;INTERVAL=0"))];

        // An interval of zero would step nowhere for ever. Answer, do not hang.
        let (from, to) = day(2030, 1, 1);
        let _ = occurrences(&events, from, to, &chrono::Utc);
    }

    #[test]
    fn ignores_a_rule_it_cannot_read() {
        let events = [standup(Some("FREQ=HOURLY;BYSETPOS=-1"))];

        // Unsupported, so it behaves as the one-off it was defined as rather
        // than guessing — which is the failure that puts a meeting on a day
        // it does not happen.
        let (from, to) = day(2026, 8, 24);
        assert_eq!(
            summaries(&occurrences(&events, from, to, &chrono::Utc)).len(),
            1
        );

        let (from, to) = day(2026, 8, 25);
        assert!(occurrences(&events, from, to, &chrono::Utc).is_empty());
    }

    /// London as each of the two big exporters writes it: Google puts summer time
    /// first and Outlook puts it last, so neither "the first" nor "the last"
    /// offset in the file is the right one.
    const LONDON: [&str; 2] = [
        "BEGIN:VTIMEZONE\nTZID:London\n\
         BEGIN:DAYLIGHT\nTZOFFSETFROM:+0000\nTZOFFSETTO:+0100\nDTSTART:19700329T010000\n\
         RRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU\nEND:DAYLIGHT\n\
         BEGIN:STANDARD\nTZOFFSETFROM:+0100\nTZOFFSETTO:+0000\nDTSTART:19701025T020000\n\
         RRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU\nEND:STANDARD\nEND:VTIMEZONE\n",
        "BEGIN:VTIMEZONE\nTZID:London\n\
         BEGIN:STANDARD\nDTSTART:16010101T020000\nTZOFFSETFROM:+0100\nTZOFFSETTO:+0000\n\
         RRULE:FREQ=YEARLY;INTERVAL=1;BYDAY=-1SU;BYMONTH=10\nEND:STANDARD\n\
         BEGIN:DAYLIGHT\nDTSTART:16010101T010000\nTZOFFSETFROM:+0000\nTZOFFSETTO:+0100\n\
         RRULE:FREQ=YEARLY;INTERVAL=1;BYDAY=-1SU;BYMONTH=3\nEND:DAYLIGHT\nEND:VTIMEZONE\n",
    ];

    /// The starts on one day, read in UTC, from a file with one zone in it.
    fn starts_on(zone: &str, body: &str, (month, date): (u32, u32)) -> Vec<NaiveDateTime> {
        let (from, to) = day(2026, month, date);
        occurrences(&parse(&format!("{zone}{body}")), from, to, &chrono::Utc)
            .into_iter()
            .map(|one| one.start)
            .collect()
    }

    #[test]
    fn a_nine_o_clock_meeting_stays_at_nine_through_both_clock_changes() {
        let body = "BEGIN:VEVENT\nSUMMARY:Standup\nDTSTART;TZID=London:20260105T090000\n\
                    RRULE:FREQ=WEEKLY;BYDAY=MO\nEND:VEVENT";

        for zone in LONDON {
            // January and November are on UTC; July is an hour ahead of it.
            assert_eq!(starts_on(zone, body, (1, 12)), [at(2026, 1, 12, 9, 0)]);
            assert_eq!(starts_on(zone, body, (7, 6)), [at(2026, 7, 6, 8, 0)]);
            assert_eq!(starts_on(zone, body, (11, 2)), [at(2026, 11, 2, 9, 0)]);
        }
    }

    #[test]
    fn an_occurrence_called_off_in_another_zone_is_gone() {
        let body = "BEGIN:VEVENT\nSUMMARY:Standup\nDTSTART;TZID=London:20260105T090000\n\
                    RRULE:FREQ=WEEKLY;BYDAY=MO\nEXDATE;TZID=London:20260706T090000\nEND:VEVENT";

        assert!(starts_on(LONDON[0], body, (7, 6)).is_empty());
        assert_eq!(starts_on(LONDON[0], body, (7, 13)).len(), 1);
    }

    #[test]
    fn a_meeting_moved_out_of_its_series_shows_only_where_it_went() {
        let body = "BEGIN:VEVENT\nUID:a\nSUMMARY:Standup\nDTSTART;TZID=London:20260105T090000\n\
                    RRULE:FREQ=WEEKLY;BYDAY=MO\nEND:VEVENT\n\
                    BEGIN:VEVENT\nUID:a\nSUMMARY:Standup\n\
                    RECURRENCE-ID;TZID=London:20260112T090000\n\
                    DTSTART;TZID=London:20260113T140000\nEND:VEVENT";

        assert!(starts_on(LONDON[0], body, (1, 12)).is_empty());
        assert_eq!(
            starts_on(LONDON[0], body, (1, 13)),
            [at(2026, 1, 13, 14, 0)]
        );
        assert_eq!(starts_on(LONDON[0], body, (1, 19)).len(), 1);
    }

    /// Outlook writes `WKST` on every series. Refusing it hid all of them.
    #[test]
    fn reads_the_rules_the_exporters_write() {
        let on = |rule: &str, month: u32, date: u32| {
            let (from, to) = day(2026, month, date);
            occurrences(&[standup(Some(rule))], from, to, &chrono::Utc).len()
        };

        assert_eq!(on("FREQ=WEEKLY;INTERVAL=1;BYDAY=MO;WKST=SU", 10, 5), 1);

        // Weekdays only: Friday 28 August, not Saturday the 29th.
        assert_eq!(on("FREQ=DAILY;BYDAY=MO,TU,WE,TH,FR", 8, 28), 1);
        assert_eq!(on("FREQ=DAILY;BYDAY=MO,TU,WE,TH,FR", 8, 29), 0);

        // The last weekday of the month: Wednesday 30 September.
        let last = "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1";
        assert_eq!((on(last, 9, 30), on(last, 9, 29)), (1, 0));

        // The second Tuesday, and the first of the month.
        assert_eq!(on("FREQ=MONTHLY;BYDAY=2TU", 9, 8), 1);
        assert_eq!(on("FREQ=MONTHLY;BYDAY=2TU", 9, 15), 0);
        assert_eq!(on("FREQ=MONTHLY;BYMONTHDAY=1", 10, 1), 1);
    }

    /// The fortnight is counted in weeks, not in fourteen days from the first
    /// meeting: a series begun on a Monday meets that Friday, then not until the
    /// week after next.
    #[test]
    fn a_fortnightly_series_on_two_days_keeps_them_in_the_same_week() {
        let mut event = standup(Some("FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE;WKST=MO"));
        event.start = Moment::Local(at(2026, 8, 26, 9, 30)); // a Wednesday
        event.end = None;

        for (month, date, expected) in [(8, 31, 0), (9, 7, 1), (9, 9, 1), (9, 14, 0)] {
            let (from, to) = day(2026, month, date);
            assert_eq!(
                occurrences(&[event.clone()], from, to, &chrono::Utc).len(),
                expected,
                "{date}/{month}"
            );
        }
    }

    #[test]
    fn an_alarm_does_not_rename_the_meeting_it_warns_about() {
        let events = parse(
            "BEGIN:VEVENT\nSUMMARY:Standup\nDTSTART:20260829T073000Z\nBEGIN:VALARM\n\
             SUMMARY:Alarm notification\nATTENDEE:mailto:sam@example.com\nEND:VALARM\nEND:VEVENT",
        );

        assert_eq!(events[0].summary, "Standup");
        assert!(events[0].attendees.is_empty());
    }

    #[test]
    fn leave_shows_on_every_day_of_it_and_on_no_other() {
        let events = parse(
            "BEGIN:VEVENT\nSUMMARY:Leave\nDTSTART;VALUE=DATE:20260824\n\
             DTEND;VALUE=DATE:20260827\nEND:VEVENT",
        );

        for (date, expected) in [(23, 0), (24, 1), (25, 1), (26, 1), (27, 0)] {
            // The window the app asks for closes on the next midnight, which is
            // when tomorrow's all-day events begin.
            let from = at(2026, 8, date, 0, 0);
            let found = occurrences(&events, from, from + Duration::days(1), &chrono::Utc);
            assert_eq!(found.len(), expected, "the {date}th");
        }
    }

    #[test]
    fn reads_a_zone_whose_name_has_a_colon_in_it() {
        let line =
            read_line("DTSTART;TZID=\"(UTC+00:00) London\":20260105T090000").expect("should parse");

        assert_eq!(line.params["TZID"], "(UTC+00:00) London");
        assert_eq!(line.value, "20260105T090000");
    }
}
