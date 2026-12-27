//! A live look at the user's work, for the questions that are about all of it.
//!
//! "What should I prioritise?", "what did I complete yesterday?" and "draft my
//! standup" are not about one tool. Left to the tool loop, a small model asked
//! for context it could have looked up, or said it had no access to a log it
//! did. This reads what those questions are made of — what is open, what other
//! people are waiting on, what was finished lately, today's meetings and unread
//! mail — as it is now, and hands it over as short lines.
//!
//! **No tool is assumed.** The work lives wherever the user keeps it: pull
//! requests and issues on GitHub, tickets in Linear or Jira, meetings in Outlook
//! or a subscribed calendar. Each source that is connected is read and the rest
//! are simply not part of the answer, so a user with only Linear gets a Linear
//! answer and one with all of them gets one overview.
//!
//! **Live, not logged.** The work log only ever grows: a pull request that has
//! since merged still sits in it as "open", and a review done at nine still
//! reads as waiting at noon. That is the stale "Still open" and "Waiting on
//! review" in a standup. A source that cannot be read is named as such rather
//! than reported as empty, because "you have nothing open" and "Linear could not
//! be reached" are opposite statements.
//!
//! **Lines, not JSON.** A pull request as the tools return it carries a URL, an
//! update time and an account on every entry; none of that is wanted to answer
//! these questions and all of it is prompt. One line each.

use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, Weekday};
use serde_json::{json, Value};

use crate::github;
use crate::integrations;
use crate::microsoft;
use crate::recipe;
use crate::session::{GithubSession, OutlookSession};
use crate::sources::{self, Found, JiraIssues};
use crate::tools::{self, Context, PullRequestState, Whose};

/// The most lines a *question* is handed from any one source. A question about
/// "my work" is answered in a handful of items; the rest would be prefill and a
/// longer wait for an answer nobody reads to the end. What is not shown is
/// counted and said. A standup reads without this limit, since it is written a
/// few lines at a time.
pub const MOST: usize = 8;

/// The most a question about a *period* is handed from any one source. Asked
/// about a month, eight lines is an answer that stops at the eighth merge and
/// says so; the person asked for the month. Each line is about 25 tokens, so
/// this is a few seconds of prefill rather than a longer prompt than the model
/// can read.
pub const PERIOD: usize = 60;

/// How many merged pull requests one account's search returns: GitHub's page.
const MERGED_PAGE: u8 = 100;

/// One kind of thing, read from every connected source that holds it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Part {
    /// What was found, one line each.
    pub lines: Vec<String>,
    /// The sources that answered. Empty means nothing that holds this kind of
    /// thing is connected, or everything that does failed.
    pub read: Vec<&'static str>,
    /// The sources that are connected and could not be read, and why.
    pub unread: Vec<(&'static str, String)>,
    /// Lines found and not kept, because of the limit.
    pub more: usize,
    /// The sources whose read came back as full as it can be, so there may be
    /// more than was found.
    pub full: Vec<&'static str>,
}

impl Part {
    /// Whether something was asked for and nothing answered. The caller's cue
    /// to say so, or to fall back on the log, rather than report an empty day.
    pub fn is_unread(&self) -> bool {
        self.read.is_empty() && !self.unread.is_empty()
    }

    /// What is missing from the lines, for `not_shown`: a count, or words where
    /// a source stopped at its own limit and nobody knows the count.
    fn not_shown(&self) -> Option<Value> {
        match (self.more, self.full.is_empty()) {
            (0, true) => None,
            (more, true) => Some(json!(more)),
            (0, false) => Some(json!("there may be more")),
            (more, false) => Some(json!(format!("at least {more}"))),
        }
    }
}

/// The user's work right now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Work {
    /// Their own pull requests, issues and tickets that are not finished.
    pub open: Part,
    /// Pull requests other people are waiting on them to review.
    pub reviews: Part,
    /// What they finished since the cut-off, each saying how long ago.
    pub done: Part,
    /// Today's meetings that have not finished, in the order they happen.
    pub meetings: Part,
    /// Unread mail, newest first.
    pub mail: Part,
    /// The day `done` reaches back to, so an answer can say how far it looked.
    pub done_since: Option<NaiveDate>,
    /// How many open Jira issues have a linked blocker, counted in code, when
    /// Jira was read: "is anything blocked" is answered from a number, not by
    /// the model reading the lines for the word.
    pub jira_linked_blockers: Option<usize>,
}

/// What to read, and how much of it.
#[derive(Debug, Clone, Copy)]
pub struct Scope {
    /// Finished work counts from this day.
    pub done_since: NaiveDate,
    /// Whether to read today's meetings and unread mail too. A standup is not
    /// about the calendar, and a Graph call nobody reads is a wait for nothing.
    pub day: bool,
    /// The most lines kept from any one source.
    pub limit: usize,
}

/// One source's answer, before it is folded into a [`Part`].
#[derive(Default)]
struct Reading {
    name: &'static str,
    /// `Some` when the source answered, however empty.
    lines: Option<Vec<String>>,
    /// Why each connected account that did not answer could not be read.
    failed: Vec<String>,
    /// More lines than the question's usual limit, for a source whose lines
    /// are what the question is answered from.
    limit: Option<usize>,
    /// The source stopped at its own limit, so there may be more.
    full: bool,
}

impl Reading {
    /// Nothing of this kind is connected.
    fn absent(name: &'static str) -> Self {
        Self {
            name,
            lines: None,
            failed: Vec::new(),
            limit: None,
            full: false,
        }
    }

    fn up_to(mut self, limit: usize) -> Self {
        self.limit = Some(limit);
        self
    }

    fn of<T>(name: &'static str, found: Found<T>, line: impl Fn(&T) -> Option<String>) -> Self {
        Self {
            name,
            lines: found
                .answered
                .then(|| found.items.iter().filter_map(&line).collect()),
            failed: found.failed,
            limit: None,
            full: found.full,
        }
    }
}

fn part(readings: Vec<Reading>, limit: usize) -> Part {
    let mut part = Part::default();

    for reading in readings {
        if let Some(mut lines) = reading.lines {
            let limit = reading.limit.unwrap_or(limit);
            part.read.push(reading.name);
            part.more += lines.len().saturating_sub(limit);
            lines.truncate(limit);
            part.lines.extend(lines);
            if reading.full {
                part.full.push(reading.name);
            }
        }

        for why in reading.failed {
            part.unread.push((reading.name, why));
        }
    }

    part
}

/// Read everything, every service at the same time.
///
/// **One service's own requests still go one after another.** GitHub asks for
/// that, and it means an answer waits for the slowest service rather than for
/// all of them added up. The lists are put together afterwards in a fixed
/// order, so what the model reads does not depend on who answered first.
pub async fn read(context: &Context, scope: &Scope) -> Work {
    let now = Local::now();
    let today = now.date_naive();
    let limit = scope.limit;
    let since = scope.done_since;

    let (github, linear, jira, outlook, subscribed) = tokio::join!(
        read_github(context, since, today),
        async {
            (
                sources::linear(context, None).await,
                sources::linear(context, Some(since)).await,
            )
        },
        async {
            (
                sources::jira(context, JiraIssues::Assigned).await,
                sources::jira(context, JiraIssues::ResolvedSince(since)).await,
            )
        },
        async {
            if scope.day {
                Some((
                    outlook_meetings(context, now).await,
                    unread_mail(context).await,
                ))
            } else {
                None
            }
        },
        async {
            if scope.day {
                Some(sources::subscribed(context, now).await)
            } else {
                None
            }
        },
    );
    let (linear_open, linear_done) = linear;
    let (mut jira_open, jira_done) = jira;

    let jira_linked_blockers = jira_open
        .answered
        .then(|| linked_blockers(&jira_open.items));
    // Only some lines can be shown, so the ones a question about blocked,
    // overdue or in-progress work needs come first.
    jira_open
        .items
        .sort_by_key(|issue| crate::atlassian::urgency(issue, today));

    let open = part(
        vec![
            github.open,
            github.issues,
            Reading::of("Linear", linear_open, |issue| Some(linear_line(issue, ""))),
            Reading::of("Jira", jira_open, |issue| {
                Some(crate::atlassian::describe_with_facts(issue, today))
            })
            .up_to(limit.max(usize::from(recipe::PER_SOURCE))),
        ],
        limit,
    );

    let done = part(
        vec![
            github.merged,
            Reading::of("Linear", linear_done, |issue| {
                let day = merged_on(issue.completed_at.as_deref()?)?;

                (day >= since).then(|| linear_line(issue, &format!("done {}", when(day, today))))
            }),
            Reading::of("Jira", jira_done, |issue| {
                let day = resolved_on(issue.resolved.as_deref()?)?;

                (day >= since).then(|| {
                    format!(
                        "{} {} (done {})",
                        issue.key,
                        issue.summary,
                        when(day, today)
                    )
                })
            }),
        ],
        limit,
    );

    let (meetings, mail) = match (outlook, subscribed) {
        (Some((outlook, mail)), Some(subscribed)) => (
            part(day_meetings(outlook, subscribed, now), limit),
            part(vec![mail], limit),
        ),
        _ => (Part::default(), Part::default()),
    };

    Work {
        jira_linked_blockers,
        open,
        reviews: part(vec![github.reviews], limit),
        done,
        meetings,
        mail,
        done_since: Some(since),
    }
}

/// Everything GitHub is asked for one overview.
struct FromGithub {
    open: Reading,
    issues: Reading,
    reviews: Reading,
    merged: Reading,
}

async fn read_github(context: &Context, since: NaiveDate, today: NaiveDate) -> FromGithub {
    FromGithub {
        open: pull_requests(context, PullRequestState::Open, Whose::Mine, |pr| {
            Some(describe(
                pr,
                if pr["draft"] == true { ", draft" } else { "" },
            ))
        })
        .await,
        issues: github_issues(context).await,
        reviews: pull_requests(context, PullRequestState::Open, Whose::Reviewing, |pr| {
            Some(describe(pr, ""))
        })
        .await,
        merged: merged_pull_requests(context, since, |pr| {
            let merged = merged_on(pr["merged_at"].as_str()?)?;

            (merged >= since).then(|| describe(pr, &format!(", merged {}", when(merged, today))))
        })
        .await,
    }
}

/// The cut-off for "what I did lately" in a standup: the last working day.
///
/// A standup on Tuesday reports Monday; one on Monday reports Friday, which is
/// why this is not simply yesterday — on a Monday morning "yesterday" is a
/// Sunday with nothing in it, and the one standup of the week with the most to
/// say would open by saying there was nothing.
pub fn last_working_day(today: NaiveDate) -> NaiveDate {
    let back = match today.weekday() {
        Weekday::Mon => 3,
        Weekday::Sun => 2,
        _ => 1,
    };

    today - Duration::days(back)
}

/// The cut-off for a general look at the user's work: the last week.
#[cfg(test)]
fn last_week(today: NaiveDate) -> NaiveDate {
    today - Duration::days(6)
}

/// How many of these open Jira issues a linked, unfinished issue blocks.
fn linked_blockers(issues: &[crate::atlassian::Issue]) -> usize {
    issues
        .iter()
        .filter(|issue| !issue.detail.blocked_by.is_empty())
        .count()
}

/// "today", "yesterday" or "N days ago".
fn when(day: NaiveDate, today: NaiveDate) -> String {
    match (today - day).num_days() {
        0 => "today".to_string(),
        1 => "yesterday".to_string(),
        days if days > 1 => format!("{days} days ago"),
        // A timestamp in the future is a clock disagreeing, not news.
        _ => "today".to_string(),
    }
}

/// The local date an RFC 3339 instant falls on.
fn merged_on(instant: &str) -> Option<NaiveDate> {
    DateTime::parse_from_rfc3339(instant)
        .ok()
        .map(|parsed| parsed.with_timezone(&Local).date_naive())
}

/// The local date Jira's `resolutiondate` falls on. Jira writes the offset
/// without a colon (`+0100`), which RFC 3339 does not allow.
fn resolved_on(instant: &str) -> Option<NaiveDate> {
    DateTime::parse_from_str(instant, "%Y-%m-%dT%H:%M:%S%.f%z")
        .ok()
        .or_else(|| DateTime::parse_from_rfc3339(instant).ok())
        .map(|parsed| parsed.with_timezone(&Local).date_naive())
}

/// `title (repo#number, note)`.
fn describe(pr: &Value, note: &str) -> String {
    format!(
        "{} ({}#{}{note})",
        pr["title"].as_str().unwrap_or("Untitled"),
        pr["repository"].as_str().unwrap_or("unknown"),
        pr["number"],
    )
}

/// `REC-42 Title [state, note]`. A Linear issue says how urgent it is.
fn linear_line(issue: &crate::linear::Issue, note: &str) -> String {
    let urgency = match issue.priority {
        p if (p - 1.0).abs() < f64::EPSILON => "urgent",
        p if (p - 2.0).abs() < f64::EPSILON => "high priority",
        _ => "",
    };
    let marks: Vec<&str> = [issue.state.as_str(), urgency, note]
        .into_iter()
        .filter(|mark| !mark.is_empty())
        .collect();

    if marks.is_empty() {
        format!("{} {}", issue.identifier, issue.title)
    } else {
        format!(
            "{} {} [{}]",
            issue.identifier,
            issue.title,
            marks.join(", ")
        )
    }
}

/// One GitHub read, turned into lines by `line`, which may drop an entry.
///
/// No account is "not part of the setup"; an account that fails is said.
async fn pull_requests(
    context: &Context,
    state: PullRequestState,
    whose: Whose,
    line: impl Fn(&Value) -> Option<String>,
) -> Reading {
    match tools::fetch_github_prs(&context.pool, &context.github, state, whose, None).await {
        Ok(read) => Reading {
            name: "GitHub",
            full: read["pull_requests"]
                .as_array()
                .is_some_and(|entries| entries.len() >= usize::from(tools::PR_LIMIT)),
            lines: Some(
                read["pull_requests"]
                    .as_array()
                    .map(|entries| entries.iter().filter_map(&line).collect())
                    .unwrap_or_default(),
            ),
            failed: Vec::new(),
            ..Reading::default()
        },
        Err(github::Error::NotConnected) => Reading::absent("GitHub"),
        Err(error) => {
            eprintln!("could not read pull requests for the work overview: {error}");
            Reading {
                name: "GitHub",
                lines: None,
                failed: vec![error.to_string()],
                ..Reading::default()
            }
        }
    }
}

/// The user's pull requests merged on or after `since`, from every GitHub
/// account. The date is part of the search, so a month is a month however busy
/// it was, up to the hundred a page holds.
async fn merged_pull_requests(
    context: &Context,
    since: NaiveDate,
    line: impl Fn(&Value) -> Option<String>,
) -> Reading {
    let accounts = match integrations::accounts(&context.pool, integrations::GITHUB).await {
        Ok(accounts) if !accounts.is_empty() => accounts,
        _ => return Reading::absent("GitHub"),
    };

    let mut lines = Vec::new();
    let mut failed = Vec::new();
    let mut answered = false;
    let mut full = false;

    for account in &accounts {
        match GithubSession::new(&context.pool, &context.github, account.id)
            .merged_since(since, MERGED_PAGE)
            .await
        {
            Ok(found) => {
                answered = true;
                full |= found.len() >= usize::from(MERGED_PAGE);
                let name = account
                    .label
                    .clone()
                    .or_else(|| account.identity.clone())
                    .unwrap_or_else(|| account.account_key.clone());

                lines.extend(
                    github::as_tool_entries(&name, &found, &[])
                        .iter()
                        .filter_map(&line),
                );
            }
            Err(error) => {
                eprintln!("could not read merged pull requests for the work overview: {error}");
                failed.push(error.to_string());
            }
        }
    }

    Reading {
        name: "GitHub",
        lines: answered.then_some(lines),
        failed,
        full,
        ..Reading::default()
    }
}

/// Issues assigned to the user on GitHub, which are work like any tracker's.
async fn github_issues(context: &Context) -> Reading {
    let Ok(accounts) = integrations::accounts(&context.pool, integrations::GITHUB).await else {
        return Reading::absent("GitHub");
    };

    if accounts.is_empty() {
        return Reading::absent("GitHub");
    }

    let mut found: Found<github::Issue> = Found {
        connected: true,
        ..Found::default()
    };

    for account in &accounts {
        match GithubSession::new(&context.pool, &context.github, account.id)
            .assigned_issues(recipe::PER_SOURCE)
            .await
        {
            Ok(issues) => found.ok_up_to(issues, recipe::PER_SOURCE),
            Err(error) => found.failed.push(error.to_string()),
        }
    }

    Reading::of("GitHub", found, |issue| {
        Some(format!(
            "{} ({}#{}, issue)",
            issue.title, issue.repository, issue.number
        ))
    })
}

/// Today's meetings from every Outlook account, not yet in order.
async fn outlook_meetings(context: &Context, now: DateTime<Local>) -> Reading {
    let (from, to) = recipe::today_at(&now);
    let mut outlook = Reading::absent("Outlook");

    let accounts = integrations::accounts(&context.pool, integrations::MICROSOFT)
        .await
        .unwrap_or_default();

    for account in &accounts {
        let session = OutlookSession::new(&context.pool, &context.microsoft, account.id);

        match session.events(&from, &to, recipe::CALENDAR_LIMIT).await {
            Ok(events) => outlook
                .lines
                .get_or_insert_with(Vec::new)
                .extend(events.iter().map(recipe::describe_event)),
            Err(error) => outlook.failed.push(error.to_string()),
        }
    }

    outlook
}

/// Today's meetings from Outlook and from subscribed calendars, in the order
/// the day happens, minus the ones that have finished.
fn day_meetings(
    mut outlook: Reading,
    subscribed: Found<microsoft::Event>,
    now: DateTime<Local>,
) -> Vec<Reading> {
    let outlook_answered = outlook.lines.is_some();
    let mut lines = outlook.lines.take().unwrap_or_default();
    lines.extend(subscribed.items.iter().map(recipe::describe_event));

    recipe::tidy_agenda(&mut lines);
    let lines = recipe::still_to_come(lines, &now);

    // The lines are one agenda; saying which calendar each came from would be
    // the reader doing the merge Chief is for. They are credited to the first
    // source that answered, and every failure is still named.
    let mut agenda = Some(lines);

    if outlook_answered {
        outlook.lines = agenda.take();
    }

    vec![
        outlook,
        Reading {
            name: "Calendar",
            lines: subscribed
                .answered
                .then(|| agenda.take().unwrap_or_default()),
            failed: subscribed.failed,
            ..Reading::default()
        },
    ]
}

/// Unread mail as `sender: subject`, from every Outlook account.
async fn unread_mail(context: &Context) -> Reading {
    let accounts = integrations::accounts(&context.pool, integrations::MICROSOFT)
        .await
        .unwrap_or_default();

    let mut found: Found<microsoft::MailMessage> = Found {
        connected: !accounts.is_empty(),
        ..Found::default()
    };

    for account in &accounts {
        match OutlookSession::new(&context.pool, &context.microsoft, account.id)
            .messages(recipe::PER_SOURCE)
            .await
        {
            Ok(messages) => {
                found.answered = true;
                found
                    .items
                    .extend(messages.into_iter().filter(|message| message.unread));
            }
            Err(error) => found.failed.push(error.to_string()),
        }
    }

    Reading::of("Outlook", found, |message| {
        Some(recipe::describe_message(message))
    })
}

impl Work {
    /// Everything, as a tool result.
    ///
    /// A source that could not be read says so under `not_read`, never as an
    /// empty list, and lines that were found and not shown are counted under
    /// `not_shown`. Nothing at all readable is the caller's error to raise, so
    /// the model is not handed a result made only of excuses.
    pub fn as_tool_result(&self) -> Option<Value> {
        let parts = [
            ("my_open_work", &self.open),
            ("review_requests_waiting_on_me", &self.reviews),
            ("my_recently_completed_work", &self.done),
            ("my_meetings_today", &self.meetings),
            ("my_unread_mail", &self.mail),
        ];

        let mut result = serde_json::Map::new();
        let mut not_read = Vec::new();
        let mut not_shown = serde_json::Map::new();
        let mut sources_read: Vec<&str> = Vec::new();

        for (name, part) in parts {
            if !part.read.is_empty() {
                result.insert(name.to_string(), json!(part.lines));

                for source in &part.read {
                    if !sources_read.contains(source) {
                        sources_read.push(source);
                    }
                }
            }

            for (source, why) in &part.unread {
                not_read.push(json!({ "list": name, "source": source, "why": why }));
            }

            if let Some(missing) = part.not_shown() {
                not_shown.insert(name.to_string(), missing);
            }
        }

        if result.is_empty() {
            return None;
        }

        result.insert("read_from".to_string(), json!(sources_read));

        if let (Some(since), false) = (self.done_since, self.done.read.is_empty()) {
            result.insert(
                "my_recently_completed_work_covers".to_string(),
                json!(format!("{} to today", since.format("%Y-%m-%d"))),
            );
        }

        if let Some(count) = self.jira_linked_blockers {
            result.insert(
                "jira_issues_with_a_linked_blocker".to_string(),
                json!(count),
            );
        }

        if !not_read.is_empty() {
            result.insert("not_read".to_string(), Value::Array(not_read));
        }

        if !not_shown.is_empty() {
            result.insert("not_shown".to_string(), Value::Object(not_shown));
        }

        result.insert("how_to_use".to_string(), json!(HOW_TO_USE));

        Some(Value::Object(result))
    }
}

/// What to do with the result, said once in the result itself.
///
/// In the result rather than in the tool's description: the description is paid
/// for on every question, this only on the ones that call it.
const HOW_TO_USE: &str = "Answer from these lines only, in plain text. To prioritise, give at \
    most five items in order with a few words of reason each: reviews other people are waiting \
    on first, then urgent or in-progress open work, mentioning a meeting that limits the time. \
    For what was done, use the completed list and its dates. A list that is empty means there is \
    nothing; one under not_read could not be read, so say that and do not guess. Say how many \
    more are under not_shown. jira_issues_with_a_linked_blocker \
    counts the Jira issues a linked issue blocks, and a line says 'blocked by' for each. If it is \
    0, say that nothing has a linked blocker; you may add an issue whose status is named blocked, \
    as its status and without inventing a cause. If my_recently_completed_work_covers is shorter than the period the user asked about, call this tool again with more days.";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::migrated_pool;
    use crate::llama::test_support::serve;
    use crate::sources::test_support::{read_together, Everything};

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).expect("a date")
    }

    #[test]
    fn a_standup_looks_back_to_the_last_working_day() {
        // 2026-10-26 is a Monday.
        assert_eq!(last_working_day(date(2026, 10, 26)), date(2026, 10, 23));
        assert_eq!(last_working_day(date(2026, 10, 27)), date(2026, 10, 26));
        assert_eq!(last_working_day(date(2026, 10, 25)), date(2026, 10, 23));
        assert_eq!(last_working_day(date(2026, 10, 24)), date(2026, 10, 23));
    }

    #[test]
    fn says_how_long_ago_in_words_the_model_cannot_get_wrong() {
        let today = date(2026, 10, 23);

        assert_eq!(when(today, today), "today");
        assert_eq!(when(date(2026, 10, 22), today), "yesterday");
        assert_eq!(when(date(2026, 10, 20), today), "3 days ago");
        assert_eq!(when(date(2026, 10, 24), today), "today");
    }

    #[test]
    fn jira_writes_its_offset_without_a_colon_and_that_still_reads() {
        assert!(resolved_on("2026-10-22T10:15:30.000+0100").is_some());
        assert!(resolved_on("2026-10-22T10:15:30.000+01:00").is_some());
        assert_eq!(resolved_on("last tuesday"), None);
    }

    #[test]
    fn a_linear_issue_says_how_urgent_it_is_and_what_became_of_it() {
        let issue = |priority: f64, state: &str| crate::linear::Issue {
            identifier: "REC-42".to_string(),
            title: "Read Linear".to_string(),
            state: state.to_string(),
            priority,
            completed_at: None,
        };

        assert_eq!(
            linear_line(&issue(1.0, "In Progress"), ""),
            "REC-42 Read Linear [In Progress, urgent]"
        );
        assert_eq!(
            linear_line(&issue(2.0, "Todo"), ""),
            "REC-42 Read Linear [Todo, high priority]"
        );
        assert_eq!(
            linear_line(&issue(0.0, "Done"), "done yesterday"),
            "REC-42 Read Linear [Done, done yesterday]"
        );
        assert_eq!(linear_line(&issue(0.0, ""), ""), "REC-42 Read Linear");
    }

    fn reading(name: &'static str, lines: Option<&[&str]>, failed: &[&str]) -> Reading {
        Reading {
            name,
            lines: lines.map(|lines| lines.iter().map(ToString::to_string).collect()),
            failed: failed.iter().map(ToString::to_string).collect(),
            ..Reading::default()
        }
    }

    /// Sources that answered are credited, the ones that failed are named with
    /// why, and the ones that are not connected are not mentioned at all.
    #[test]
    fn a_part_credits_what_answered_and_names_what_did_not() {
        let part = part(
            vec![
                reading("GitHub", Some(&["a (o/r#1)", "b (o/r#2)"]), &[]),
                reading("Linear", None, &["Linear could not be reached"]),
                reading("Jira", None, &[]),
            ],
            usize::MAX,
        );

        assert_eq!(part.lines.len(), 2);
        assert_eq!(part.read, ["GitHub"]);
        assert_eq!(
            part.unread,
            [("Linear", "Linear could not be reached".to_string())]
        );
        assert!(!part.is_unread(), "GitHub answered");
    }

    #[test]
    fn a_part_nothing_answered_is_unread_and_a_part_nothing_holds_is_not() {
        let failed = part(
            vec![reading("Linear", None, &["Linear could not be reached"])],
            usize::MAX,
        );
        assert!(failed.is_unread());

        let absent = part(vec![reading("Linear", None, &[])], usize::MAX);
        assert!(!absent.is_unread());
        assert!(absent.read.is_empty() && absent.unread.is_empty());
    }

    /// What is cut from the lines handed to a question is counted, so the
    /// answer can say so.
    ///
    /// Proved by dropping the `more` count: the model is not told.
    fn jira_issue(key: &str, blocked_by: &[&str]) -> crate::atlassian::Issue {
        crate::atlassian::Issue {
            key: key.to_string(),
            summary: "Something".to_string(),
            status: "Open".to_string(),
            url: None,
            resolved: None,
            detail: crate::atlassian::Detail {
                blocked_by: blocked_by.iter().map(|k| (*k).to_string()).collect(),
                ..crate::atlassian::Detail::default()
            },
        }
    }

    #[test]
    fn counts_the_jira_issues_a_linked_issue_blocks() {
        let issues = [
            jira_issue("A-1", &[]),
            jira_issue("A-2", &["A-9"]),
            jira_issue("A-3", &["A-9", "A-8"]),
        ];

        assert_eq!(linked_blockers(&issues), 2);
        assert_eq!(linked_blockers(&issues[..1]), 0);
    }

    #[test]
    fn the_count_is_in_the_result_only_when_jira_was_read() {
        let mut read = Work {
            open: Part {
                read: vec!["Jira"],
                lines: vec!["A-1 Something [Open]".to_string()],
                ..Part::default()
            },
            ..Work::default()
        };

        assert!(read
            .as_tool_result()
            .expect("a result")
            .get("jira_issues_with_a_linked_blocker")
            .is_none());

        read.jira_linked_blockers = Some(0);
        assert_eq!(
            read.as_tool_result().expect("a result")["jira_issues_with_a_linked_blocker"],
            0
        );
    }

    #[test]
    fn a_source_asked_for_more_lines_keeps_them_and_the_rest_keep_the_limit() {
        let lines = |n: usize| (0..n).map(|i| format!("line {i}")).collect::<Vec<_>>();
        let reading = |name: &'static str| Reading {
            name,
            lines: Some(lines(12)),
            ..Reading::default()
        };

        let kept = part(vec![reading("GitHub"), reading("Jira").up_to(25)], 8);

        assert_eq!(kept.lines.len(), 8 + 12);
        assert_eq!(kept.more, 4);
    }

    #[test]
    fn lines_beyond_the_limit_are_counted_not_lost_silently() {
        let lines: Vec<String> = (1..=11).map(|n| format!("item {n}")).collect();
        let all: Vec<&str> = lines.iter().map(String::as_str).collect();

        let part = part(vec![reading("Linear", Some(&all), &[])], 8);

        assert_eq!(part.lines.len(), 8);
        assert_eq!(part.more, 3);

        let work = Work {
            open: part,
            ..Work::default()
        };
        let result = work.as_tool_result().expect("something was read");

        assert_eq!(result["not_shown"]["my_open_work"], 3);
    }

    #[test]
    fn a_source_that_stopped_at_its_own_limit_is_never_said_to_be_complete() {
        let shown = |kept: usize| {
            let work = Work {
                open: part(
                    vec![Reading {
                        full: true,
                        ..reading("Linear", Some(&["one", "two", "three"]), &[])
                    }],
                    kept,
                ),
                ..Work::default()
            };
            work.as_tool_result().expect("something was read")["not_shown"]["my_open_work"].clone()
        };

        assert_eq!(shown(2), "at least 1");
        assert_eq!(shown(3), "there may be more");
    }

    #[test]
    fn a_source_that_could_not_be_read_is_not_reported_as_empty() {
        let work = Work {
            open: part(vec![reading("Linear", Some(&[]), &[])], 8),
            reviews: part(
                vec![reading("GitHub", None, &["GitHub could not be reached"])],
                8,
            ),
            done: part(
                vec![reading(
                    "GitHub",
                    Some(&["Fix it (o/r#1, merged yesterday)"]),
                    &[],
                )],
                8,
            ),
            ..Work::default()
        };

        let result = work.as_tool_result().expect("something was read");

        assert_eq!(result["my_open_work"], json!([]));
        assert!(result.get("review_requests_waiting_on_me").is_none());
        assert_eq!(result["not_read"][0]["source"], "GitHub");
        assert_eq!(result["read_from"], json!(["Linear", "GitHub"]));
        assert!(
            result.get("my_meetings_today").is_none(),
            "a calendar that was never asked about is not an empty one"
        );
    }

    #[test]
    fn nothing_readable_at_all_is_not_a_result() {
        let work = Work {
            open: part(vec![reading("Linear", None, &["not connected"])], 8),
            ..Work::default()
        };

        assert!(work.as_tool_result().is_none());
        assert!(Work::default().as_tool_result().is_none());
    }

    async fn context_with_linear(linear_host: &str) -> Context {
        Context {
            pool: migrated_pool().await,
            github: github::Client::against("http://127.0.0.1:1").expect("client"),
            microsoft: microsoft::Client::against("http://127.0.0.1:1").expect("client"),
            calendar: crate::calendar::Client::new().expect("client"),
            linear: crate::linear::Client::against(linear_host).expect("client"),
            atlassian: crate::atlassian::Client::new().expect("client"),
            atlassian_rest: crate::atlassian::rest::Rest::new().expect("client"),
        }
    }

    async fn connect_linear(context: &Context) {
        integrations::save(
            &context.pool,
            integrations::NewAccount {
                service: integrations::LINEAR,
                account_key: "acme",
                identity: Some("scott@example.com"),
                credential_kind: integrations::API_KEY,
                access_token: "lin_api_test",
                refresh_token: None,
                expires_at: None,
                scopes: None,
                client_id: None,
                client_secret: None,
            },
        )
        .await
        .expect("should store a key");
    }

    /// **A month is a month.** GitHub's search sorts by last update, so "the
    /// latest 25 merged, minus the old ones" answered a question about a month
    /// with whatever fitted, and the follow-up "how far back did you look?" had
    /// no honest answer. The date is now in the search, and a merge three weeks
    /// old is kept.
    ///
    /// Proved by dropping the `merged:>=` qualifier from the query:
    ///
    /// ```text
    /// the date was not part of the search
    /// ```
    #[tokio::test]
    async fn merged_work_is_asked_of_github_from_the_date_and_a_month_back_is_kept() {
        let today = Local::now().date_naive();
        let since = today - Duration::days(29);
        let merged = (Local::now() - Duration::days(21)).to_rfc3339();
        let page = format!(
            r#"{{ "total_count": 1, "items": [{{
                "number": 31, "title": "Three weeks ago",
                "repository_url": "https://api.github.com/repos/acme/api",
                "state": "closed", "draft": false,
                "html_url": "https://github.com/acme/api/pull/31",
                "updated_at": "{merged}",
                "pull_request": {{ "merged_at": "{merged}" }} }}] }}"#
        );
        let (host, server) = serve(vec![("HTTP/1.1 200 OK", page)]);
        let context = Context {
            github: github::Client::against(&host).expect("client"),
            ..context_with_linear("http://127.0.0.1:1").await
        };
        integrations::save(
            &context.pool,
            integrations::NewAccount {
                service: integrations::GITHUB,
                account_key: "octocat",
                identity: Some("octocat"),
                credential_kind: integrations::OAUTH,
                access_token: "gho_token",
                refresh_token: None,
                expires_at: None,
                scopes: None,
                client_id: None,
                client_secret: None,
            },
        )
        .await
        .expect("should store a credential");

        let reading = merged_pull_requests(&context, since, |pr| {
            let day = merged_on(pr["merged_at"].as_str()?)?;

            Some(describe(pr, &format!(", merged {}", when(day, today))))
        })
        .await;

        assert_eq!(
            reading.lines,
            Some(vec![
                "Three weeks ago (acme/api#31, merged 21 days ago)".to_string()
            ])
        );

        let sent = server.await.expect("server").join("");
        assert!(
            sent.contains(&format!("merged%3A%3E%3D{}", since.format("%Y-%m-%d"))),
            "the date was not part of the search: {sent}"
        );
    }

    /// **GitHub is not assumed.** A user who keeps their work in Linear and
    /// nowhere else gets an overview of it: open issues now, finished ones with
    /// when, and no mention of a GitHub they never connected. It used to answer
    /// "no GitHub account is connected" to everyone without one.
    ///
    /// Proved by making `read` skip Linear:
    ///
    /// ```text
    /// the open work is Linear's: []
    /// ```
    #[tokio::test]
    async fn a_user_with_only_linear_gets_a_linear_overview() {
        let yesterday = (Local::now() - Duration::days(1)).to_rfc3339();
        let open = r#"{ "data": {
            "viewer": { "name": "Scott", "email": "scott@example.com" },
            "issues": { "nodes": [
                { "identifier": "REC-42", "title": "Read Linear", "priority": 1,
                  "state": { "name": "In Progress" } } ] } } }"#;
        let done = format!(
            r#"{{ "data": {{
            "viewer": {{ "name": "Scott", "email": "scott@example.com" }},
            "issues": {{ "nodes": [
                {{ "identifier": "REC-40", "title": "Shipped it", "priority": 0,
                   "state": {{ "name": "Done" }}, "completedAt": "{yesterday}" }} ] }} }} }}"#
        );
        let (host, server) = serve(vec![
            ("HTTP/1.1 200 OK", open.to_string()),
            ("HTTP/1.1 200 OK", done),
        ]);
        let context = context_with_linear(&host).await;
        connect_linear(&context).await;
        let today = Local::now().date_naive();

        let work = read(
            &context,
            &Scope {
                done_since: last_week(today),
                day: false,
                limit: MOST,
            },
        )
        .await;

        assert_eq!(work.open.read, ["Linear"], "the open work is Linear's");
        assert_eq!(
            work.open.lines,
            ["REC-42 Read Linear [In Progress, urgent]"]
        );
        assert_eq!(
            work.done.lines,
            ["REC-40 Shipped it [Done, done yesterday]"]
        );
        assert!(
            work.reviews.read.is_empty() && work.reviews.unread.is_empty(),
            "no GitHub is connected, so reviews are not mentioned: {:?}",
            work.reviews
        );

        let result = work.as_tool_result().expect("something was read");
        assert_eq!(result["read_from"], json!(["Linear"]));
        assert_eq!(
            result["my_recently_completed_work_covers"],
            format!("{} to today", last_week(today).format("%Y-%m-%d")),
            "the answer can say how far back it looked"
        );
        assert!(
            !result.to_string().contains("GitHub"),
            "nothing about a tool the user does not have: {result}"
        );

        let sent = server.await.expect("server").join("");
        assert!(
            sent.contains("isMe"),
            "the open read asks for the key holder's issues"
        );
        assert!(
            sent.contains("completedAt"),
            "and the done read for what they finished"
        );
    }

    #[tokio::test]
    async fn a_full_read_of_linear_says_there_may_be_more() {
        let nodes: Vec<Value> = (1..=crate::linear::READ_LIMIT)
            .map(|n| json!({ "identifier": format!("REC-{n}"), "title": "T", "priority": 0 }))
            .collect();
        let answer = |nodes: Vec<Value>| {
            json!({ "data": { "viewer": { "name": "S", "email": "s@example.com" },
                "issues": { "nodes": nodes } } })
            .to_string()
        };
        let (host, _server) = serve(vec![
            ("HTTP/1.1 200 OK", answer(nodes)),
            ("HTTP/1.1 200 OK", answer(Vec::new())),
        ]);
        let context = context_with_linear(&host).await;
        connect_linear(&context).await;

        let work = read(
            &context,
            &Scope {
                done_since: last_week(Local::now().date_naive()),
                day: false,
                limit: usize::MAX,
            },
        )
        .await;

        assert_eq!(work.open.full, ["Linear"]);
        assert!(work.done.full.is_empty(), "nothing finished is not a limit");
    }

    #[tokio::test]
    async fn a_linear_key_that_is_refused_is_said_not_read_as_an_empty_day() {
        let (host, _server) = serve(vec![
            ("HTTP/1.1 401 Unauthorized", "{}".to_string()),
            ("HTTP/1.1 401 Unauthorized", "{}".to_string()),
        ]);
        let context = context_with_linear(&host).await;
        connect_linear(&context).await;

        let work = read(
            &context,
            &Scope {
                done_since: last_week(Local::now().date_naive()),
                day: false,
                limit: MOST,
            },
        )
        .await;

        assert!(work.open.is_unread(), "{:?}", work.open);
        assert!(work.done.is_unread(), "{:?}", work.done);
        assert_eq!(work.open.unread[0].0, "Linear");
        assert!(work.as_tool_result().is_none());
    }

    #[tokio::test]
    async fn every_service_is_read_at_the_same_time_and_the_order_stays() {
        let services = Everything::start();
        let context = Context {
            pool: migrated_pool().await,
            github: github::Client::against(&services.github.host).expect("client"),
            microsoft: microsoft::Client::against(&services.outlook.host).expect("client"),
            calendar: crate::calendar::Client::insecure().expect("client"),
            linear: crate::linear::Client::against(&services.linear.host).expect("client"),
            atlassian: crate::atlassian::Client::new().expect("client"),
            atlassian_rest: crate::atlassian::rest::Rest::new().expect("client"),
        };
        services.connect(&context.pool).await;

        let work = read_together(
            &services,
            read(
                &context,
                &Scope {
                    done_since: last_week(Local::now().date_naive()),
                    day: true,
                    limit: MOST,
                },
            ),
        )
        .await;

        assert_eq!(work.open.read, ["GitHub", "GitHub", "Linear", "Jira"]);
        let starts: Vec<&str> = work
            .open
            .lines
            .iter()
            .filter_map(|line| line.split_whitespace().next())
            .collect();
        assert_eq!(starts, ["My", "An", "REC-42", "PROJ-7"]);
        assert_eq!(work.reviews.lines, ["Review me (acme/api#2)"]);
        assert_eq!(
            work.done.lines,
            ["Merged already (acme/api#3, merged today)"]
        );
        assert_eq!(work.meetings.lines.len(), 2, "{:?}", work.meetings.lines);
        assert_eq!(work.mail.lines.len(), 1, "{:?}", work.mail.lines);
    }
}
