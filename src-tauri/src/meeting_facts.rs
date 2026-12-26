//! Facts about the shape of a day's meetings, worked out in code.
//!
//! "Do any of my meetings clash?", "how much free time is there?" and "how many hours of meetings
//! is that?" are arithmetic on start and end times, and a small model does not do that reliably.
//! So the sums are done here and handed to the model as short sentences it can read out, the way
//! the items view hands over dates. An end that equals the next start is back to back, not a
//! clash. Nothing here asks a model anything.
//!
//! "What is my next meeting?" is the same kind of sum. Given a list and the time, Gemma 4 E2B
//! named the first meeting of the day, or the one already under way, so today's meetings are
//! sorted here by where the day has got to ([`day_so_far`]).

use chrono::{NaiveDateTime, Timelike};
use serde_json::{json, Map, Value};

/// A meeting with a start and an end, in minutes since midnight of its own day.
struct Slot<'a> {
    subject: &'a str,
    start: NaiveDateTime,
    end: NaiveDateTime,
}

fn read_time(text: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(text.get(..19)?, "%Y-%m-%dT%H:%M:%S").ok()
}

fn minutes(from: NaiveDateTime, to: NaiveDateTime) -> i64 {
    (to - from).num_minutes()
}

fn clock(time: NaiveDateTime) -> String {
    format!("{:02}:{:02}", time.hour(), time.minute())
}

fn length(total: i64) -> String {
    // The hours are written as a decimal too: given "3 hours 30 minutes" a small model rounds
    // to "4 hours" about half the time (measured), and it does not round "3.5 hours".
    let tenths = |m: i64| m % 60 == 30;
    match (total / 60, total % 60) {
        (0, m) => format!("{m} minutes"),
        (1, 0) => format!("1 hour ({total} minutes)"),
        (h, 0) => format!("{h} hours ({total} minutes)"),
        (h, m) if tenths(m) => format!("{h}.5 hours ({total} minutes)"),
        (h, m) => format!("{} hours {m} minutes ({total} minutes)", h),
    }
}

/// How long until something, in the words a person would use.
fn wait(total: i64) -> String {
    let count = |n: i64, unit: &str| format!("{n} {unit}{}", if n == 1 { "" } else { "s" });
    match (total / 60, total % 60) {
        (0, m) => count(m, "minute"),
        (h, 0) => count(h, "hour"),
        (h, m) => format!("{} {}", count(h, "hour"), count(m, "minute")),
    }
}

/// Today's meetings, sorted into `finished_today`, `in_progress_now` and `still_to_come`, with the
/// `next_meeting` named. Nothing when no meeting has a time.
///
/// Each part of this was measured on Gemma 4 E2B. Groups, because with one list and a status on
/// each meeting it still called the meeting under way "next". An empty group says so in words,
/// because an empty list was read as no answer and the whole day was listed instead. And
/// `next_meeting` leaves out the time it starts: with both the start and the wait in front of it
/// the model did the sum itself, and turned 50 minutes into 40.
#[must_use]
pub fn day_so_far(events: &[Value], now: NaiveDateTime) -> Option<Map<String, Value>> {
    let (mut finished, mut current, mut later, mut untimed) = (vec![], vec![], vec![], vec![]);
    let mut next: Option<(NaiveDateTime, Vec<&str>)> = None;

    for event in events {
        let time = |key: &str| read_time(event.get(key)?.as_str()?);
        let all_day = event.get("all_day").and_then(Value::as_bool) == Some(true);
        let (Some(start), Some(end), false) = (time("start"), time("end"), all_day) else {
            untimed.push(event.clone());
            continue;
        };

        // The date is today's on nearly every one, and is only more to read. A meeting that
        // starts or ends on another day keeps it.
        let mut entry = event.clone();
        for (key, at) in [("start", start), ("end", end)] {
            if at.date() == now.date() {
                entry[key] = json!(clock(at));
            }
        }

        if end <= now {
            finished.push(entry);
        } else if start <= now {
            current.push(entry);
        } else {
            let subject = event.get("subject").and_then(Value::as_str);
            let subject = subject.unwrap_or("a meeting with no title");
            match &mut next {
                Some((first, _)) if *first < start => {}
                // Two that start together are both next: naming one would hide the other.
                Some((first, subjects)) if *first == start => subjects.push(subject),
                _ => next = Some((start, vec![subject])),
            }
            later.push(entry);
        }
    }

    if untimed.len() == events.len() {
        return None;
    }

    let group = |meetings: Vec<Value>, none: &str| {
        if meetings.is_empty() {
            json!(none)
        } else {
            Value::Array(meetings)
        }
    };
    let none_left = "none, no meeting is left to start today";

    let mut day = Map::new();
    day.insert(
        "finished_today".to_string(),
        group(finished, "none, no meeting has finished yet today"),
    );
    day.insert(
        "in_progress_now".to_string(),
        group(current, "none, no meeting is in progress"),
    );
    day.insert(
        "next_meeting".to_string(),
        next.map_or_else(
            || json!(none_left),
            |(start, subjects)| {
                json!({
                    "subject": subjects.join(" and "),
                    "starts_in": wait(minutes(now, start)),
                })
            },
        ),
    );
    day.insert("still_to_come".to_string(), group(later, none_left));
    if !untimed.is_empty() {
        day.insert("all_day".to_string(), Value::Array(untimed));
    }
    Some(day)
}

/// Sentences about the day's timed meetings, or none when there are fewer than two to say
/// anything about. All-day events and entries without readable times are left out.
#[must_use]
pub fn facts(events: &Value) -> Vec<String> {
    let Some(list) = events.as_array() else {
        return Vec::new();
    };
    let mut slots: Vec<Slot> = list
        .iter()
        .filter(|event| event.get("all_day").and_then(Value::as_bool) != Some(true))
        .filter_map(|event| {
            let subject = event.get("subject")?.as_str()?;
            let start = read_time(event.get("start")?.as_str()?)?;
            let end = read_time(event.get("end")?.as_str()?)?;
            (end > start).then_some(Slot {
                subject,
                start,
                end,
            })
        })
        .collect();
    slots.sort_by_key(|slot| (slot.start, slot.end));
    if slots.is_empty() {
        return Vec::new();
    }

    let mut out = Vec::new();
    let total: i64 = slots.iter().map(|s| minutes(s.start, s.end)).sum();
    out.push(format!(
        "Time in meetings: {} across {} meetings.",
        length(total),
        slots.len()
    ));

    // Every pair that overlaps, not only neighbours: a long meeting can cover two short ones.
    let mut clashes = Vec::new();
    for (i, a) in slots.iter().enumerate() {
        for b in &slots[i + 1..] {
            if b.start < a.end {
                clashes.push(format!(
                    "{} ({}-{}) overlaps {} ({}-{})",
                    a.subject,
                    clock(a.start),
                    clock(a.end),
                    b.subject,
                    clock(b.start),
                    clock(b.end)
                ));
            }
        }
    }
    if clashes.is_empty() {
        out.push("Clashes: none. No two meetings overlap.".to_string());
    } else {
        out.push(format!("Clashes: {}.", clashes.join("; ")));
    }

    // Free time between a meeting and the next one to start after everything so far has ended.
    let mut gaps = Vec::new();
    let mut busy_until = slots[0].end;
    let mut last = slots[0].subject;
    for slot in &slots[1..] {
        if slot.start > busy_until {
            gaps.push(format!(
                "{} between {} and {}",
                length(minutes(busy_until, slot.start)),
                last,
                slot.subject
            ));
        } else if slot.start == busy_until {
            gaps.push(format!(
                "none between {last} and {} (back to back)",
                slot.subject
            ));
        }
        if slot.end > busy_until {
            busy_until = slot.end;
            last = slot.subject;
        }
    }
    if !gaps.is_empty() {
        out.push(format!("Free time between meetings: {}.", gaps.join("; ")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn event(subject: &str, start: &str, end: &str) -> Value {
        json!({ "subject": subject, "start": format!("2026-12-10T{start}:00.0000000"), "end": format!("2026-12-10T{end}:00.0000000") })
    }

    #[test]
    fn names_the_pair_that_overlaps_and_no_other() {
        let events = json!([
            event("Standup", "09:00", "09:30"),
            event("Planning", "10:00", "11:00"),
            event("Design review", "10:30", "11:30"),
        ]);
        let said = facts(&events).join("\n");
        assert!(said.contains("Planning (10:00-11:00) overlaps Design review (10:30-11:30)"));
        assert!(!said.contains("Standup (09:00-09:30) overlaps"));
    }

    #[test]
    fn an_end_equal_to_the_next_start_is_not_a_clash() {
        let events = json!([event("A", "09:00", "10:00"), event("B", "10:00", "11:00")]);
        let said = facts(&events).join("\n");
        assert!(said.contains("Clashes: none"));
        assert!(said.contains("none between A and B (back to back)"));
    }

    #[test]
    fn adds_up_time_and_gaps() {
        let events = json!([
            event("A", "09:00", "10:00"),
            event("B", "11:30", "12:00"),
            event("C", "12:00", "13:00"),
            event("D", "15:00", "16:00"),
        ]);
        let said = facts(&events).join("\n");
        assert!(said.contains("3.5 hours (210 minutes) across 4 meetings"));
        assert!(said.contains("1.5 hours (90 minutes) between A and B"));
        assert!(said.contains("2 hours (120 minutes) between C and D"));
    }

    #[test]
    fn a_long_meeting_covering_two_short_ones_is_measured_from_its_end() {
        let events = json!([
            event("Offsite", "09:00", "12:00"),
            event("Call", "09:30", "10:00"),
            event("Review", "11:00", "11:30"),
            event("Later", "13:00", "14:00"),
        ]);
        let said = facts(&events).join("\n");
        assert!(said.contains("Offsite (09:00-12:00) overlaps Call"));
        assert!(said.contains("Offsite (09:00-12:00) overlaps Review"));
        assert!(said.contains("1 hour (60 minutes) between Offsite and Later"));
    }

    #[test]
    fn leaves_out_all_day_events_and_unreadable_times() {
        let events = json!([
            { "subject": "Bank holiday", "start": "2026-12-10T00:00:00", "end": "2026-12-10T23:59:59", "all_day": true },
            { "subject": "Broken", "start": "soon", "end": "later" },
        ]);
        assert!(facts(&events).is_empty());
        assert!(facts(&json!({})).is_empty());
    }

    fn day(events: &[Value], time: &str) -> Value {
        let now = read_time(&format!("2026-12-10T{time}:00")).expect("a time");
        Value::Object(day_so_far(events, now).expect("a day"))
    }

    fn subjects(group: &Value) -> Vec<&str> {
        group
            .as_array()
            .map(|list| list.iter().filter_map(|e| e["subject"].as_str()).collect())
            .unwrap_or_default()
    }

    #[test]
    fn the_next_meeting_is_never_the_one_under_way_or_already_over() {
        let events = [
            event("Standup", "09:00", "09:15"),
            event("Planning", "10:00", "11:00"),
            event("Review", "14:00", "15:00"),
        ];

        let during = day(&events, "10:20");
        assert_eq!(subjects(&during["finished_today"]), ["Standup"]);
        assert_eq!(subjects(&during["in_progress_now"]), ["Planning"]);
        assert_eq!(subjects(&during["still_to_come"]), ["Review"]);
        assert_eq!(
            during["next_meeting"],
            json!({ "subject": "Review", "starts_in": "3 hours 40 minutes" })
        );

        // An end that equals now is over, and a start that equals it is under way.
        let edge = day(&events, "11:00");
        assert_eq!(subjects(&edge["finished_today"]), ["Standup", "Planning"]);
        assert_eq!(edge["next_meeting"]["starts_in"], "3 hours");
        assert_eq!(
            subjects(&day(&events, "14:00")["in_progress_now"]),
            ["Review"]
        );
    }

    #[test]
    fn an_empty_group_says_so_in_words() {
        let events = [event("Standup", "09:00", "09:15")];
        let before = day(&events, "08:00");
        assert_eq!(
            before["finished_today"],
            "none, no meeting has finished yet today"
        );
        assert_eq!(before["in_progress_now"], "none, no meeting is in progress");
        let after = day(&events, "10:00");
        assert_eq!(
            after["next_meeting"],
            "none, no meeting is left to start today"
        );
        assert_eq!(after["still_to_come"], after["next_meeting"]);
    }

    #[test]
    fn two_at_once_are_both_named() {
        let events = [
            event("Offsite", "09:00", "12:00"),
            event("Call", "09:30", "10:00"),
            event("Interview", "13:00", "13:30"),
            event("Demo", "13:00", "14:00"),
        ];
        let said = day(&events, "09:45");
        assert_eq!(subjects(&said["in_progress_now"]), ["Offsite", "Call"]);
        assert_eq!(said["next_meeting"]["subject"], "Interview and Demo");
    }

    #[test]
    fn times_are_short_unless_they_fall_on_another_day() {
        let events = [
            json!({ "subject": "On call", "start": "2026-12-10T09:00:00", "end": "2026-12-11T09:00:00" }),
        ];
        let entry = &day(&events, "10:00")["in_progress_now"][0];
        assert_eq!(entry["start"], "09:00");
        assert_eq!(entry["end"], "2026-12-11T09:00:00");
    }

    #[test]
    fn an_all_day_event_is_never_a_meeting_and_never_lost() {
        let holiday = json!({ "subject": "Bank holiday", "start": "2026-12-10T00:00:00", "end": "2026-12-11T00:00:00", "all_day": true });
        let said = day(
            &[holiday.clone(), event("Standup", "09:00", "09:15")],
            "10:00",
        );
        assert_eq!(subjects(&said["all_day"]), ["Bank holiday"]);
        assert_eq!(subjects(&said["finished_today"]), ["Standup"]);
        let now = read_time("2026-12-10T10:00:00").expect("a time");
        assert!(day_so_far(&[holiday], now).is_none());
        assert!(day_so_far(&[], now).is_none());
    }
}
