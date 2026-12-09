//! Facts about the shape of a day's meetings, worked out in code.
//!
//! "Do any of my meetings clash?", "how much free time is there?" and "how many hours of meetings
//! is that?" are arithmetic on start and end times, and a small model does not do that reliably.
//! So the sums are done here and handed to the model as short sentences it can read out, the way
//! the items view hands over dates. An end that equals the next start is back to back, not a
//! clash. Nothing here asks a model anything.

use chrono::{NaiveDateTime, Timelike};
use serde_json::Value;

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
}
