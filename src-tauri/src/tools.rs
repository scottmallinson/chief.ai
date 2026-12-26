//! Tools the agent can call.
//!
//! A tool is a schema the model sees plus a function we run on its behalf.
//! Everything runs on the user's terms: a tool either reads their own local
//! database or calls a service they explicitly connected, with their own token.

use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::SqlitePool;

use crate::github::{self, State as PrState};
use crate::integrations;
use crate::llama::{Tool, ToolCall, ToolCallFunction, ToolFunction};
use crate::microsoft;
use crate::session::{GithubSession, OutlookSession};

/// What the tools need to do their work: the user's local database, and a
/// client for the services they have connected.
///
/// Passing this explicitly, rather than reaching into the Tauri app, keeps the
/// tools runnable in tests against an in-memory database and a stub server.
#[derive(Debug, Clone)]
pub struct Context {
    pub pool: SqlitePool,
    pub github: github::Client,
    pub microsoft: microsoft::Client,
    /// The rest are read only for the questions about all of someone's work,
    /// which may live in a tracker that is not GitHub.
    pub calendar: crate::calendar::Client,
    pub linear: crate::linear::Client,
    pub atlassian: crate::atlassian::Client,
    pub atlassian_rest: crate::atlassian::rest::Rest,
}

impl Context {
    /// The same sources a recipe reads, for the code that has one in hand.
    #[cfg(test)]
    pub fn from_recipe(context: &crate::recipe::Context) -> Self {
        Self {
            pool: context.pool.clone(),
            github: context.github.clone(),
            microsoft: context.microsoft.clone(),
            calendar: context.calendar.clone(),
            linear: context.linear.clone(),
            atlassian: context.atlassian.clone(),
            atlassian_rest: context.atlassian_rest.clone(),
        }
    }
}

impl crate::recipe::Reach for Context {
    fn pool(&self) -> &SqlitePool {
        &self.pool
    }
    fn calendar(&self) -> &crate::calendar::Client {
        &self.calendar
    }
    fn linear(&self) -> &crate::linear::Client {
        &self.linear
    }
    fn atlassian(&self) -> &crate::atlassian::Client {
        &self.atlassian
    }
    fn atlassian_rest(&self) -> &crate::atlassian::rest::Rest {
        &self.atlassian_rest
    }
}

/// Names of the tools we advertise, so the dispatcher and the catalogue cannot
/// drift apart.
const FETCH_GITHUB_PRS: &str = "fetch_github_prs";
const FETCH_CALENDAR: &str = "fetch_calendar";
const FETCH_RECENT_MAIL: &str = "fetch_recent_mail";
const FETCH_WORK_OVERVIEW: &str = "fetch_work_overview";

/// Every tool Chief has, connected or not.
const NAMES: [&str; 4] = [
    FETCH_GITHUB_PRS,
    FETCH_CALENDAR,
    FETCH_RECENT_MAIL,
    FETCH_WORK_OVERVIEW,
];

/// Which stretch of calendar the model is asking about.
///
/// A named range rather than two dates. The model is told today's date and is
/// still poor at arithmetic on it, and a range it gets wrong is a confidently
/// empty answer — so Rust resolves these to instants and the model only has to
/// pick which one it meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Range {
    #[default]
    Today,
    Tomorrow,
    Week,
}

impl Range {
    /// The instants Graph is asked for, in this machine's own time zone.
    fn window(self) -> (chrono::NaiveDateTime, chrono::NaiveDateTime) {
        let now = chrono::Local::now();
        let midnight = now.date_naive().and_hms_opt(0, 0, 0).unwrap_or_default();

        let (from, days) = match self {
            Self::Today => (midnight, 1),
            Self::Tomorrow => (midnight + chrono::Duration::days(1), 1),
            Self::Week => (midnight, 7),
        };

        (from, from + chrono::Duration::days(days))
    }
}

/// Arguments to [`FETCH_CALENDAR`].
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct FetchCalendarArgs {
    range: Range,
}

/// Which pull requests the model is asking about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PullRequestState {
    /// Gemma 4 E2B also asks for `reviewing` and `draft`, which are not in the
    /// schema: 9 of 31 measured calls. A pull request in review or in draft is
    /// an open one, so that is what it gets, rather than an error in place of
    /// the list.
    #[default]
    #[serde(alias = "reviewing", alias = "draft")]
    Open,
    Closed,
    Merged,
    All,
}

/// Whose pull requests the model is asking about.
///
/// A parameter rather than a fourth tool. D2 caps the catalogue at 6 tools and
/// 600 tokens, and at three tools it already costs 477 — a sibling tool would
/// have spent the remaining budget on plumbing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Whose {
    /// The user's own pull requests.
    #[default]
    Mine,
    /// Ones waiting on the user's review.
    Reviewing,
}

impl From<Whose> for github::Involvement {
    fn from(whose: Whose) -> Self {
        match whose {
            Whose::Mine => Self::Authored,
            Whose::Reviewing => Self::Reviewing,
        }
    }
}

impl From<PullRequestState> for PrState {
    fn from(state: PullRequestState) -> Self {
        match state {
            PullRequestState::Open => PrState::Open,
            PullRequestState::Closed => PrState::Closed,
            PullRequestState::Merged => PrState::Merged,
            PullRequestState::All => PrState::All,
        }
    }
}

/// How many pull requests to read in one go, from each connected account. A
/// person with two accounts has two lists to answer from, and halving both to
/// keep one total would answer worse than reading each of them properly.
pub(crate) const PR_LIMIT: u8 = 25;

/// Arguments to [`FETCH_GITHUB_PRS`], as the model produced them.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct FetchGithubPrsArgs {
    state: PullRequestState,
    whose: Whose,
    /// How many days of merged pull requests; absent is the latest few.
    days: Option<i64>,
}

/// The most tools that may ever be offered, and the most characters their
/// schemas may take.
///
/// Every tool is prompt: the catalogue is sent on every single turn, before the
/// user's question, and it is paid for in prefill on a CPU. The ceiling exists
/// so that adding a tool is a decision rather than a habit. Characters rather
/// than tokens because a tokenizer here would be a dependency to measure a
/// budget with three digits of slack in it; the ratio is close enough to four.
#[cfg(test)]
const MAX_TOOLS: usize = 6;
#[cfg(test)]
const MAX_SCHEMA_CHARS: usize = 600 * 4;

/// The tools offered to the model on every turn.
pub fn catalog() -> Vec<Tool> {
    vec![
        Tool::function(ToolFunction {
            name: FETCH_GITHUB_PRS.to_string(),
            description: "Fetch the user's GitHub pull requests. Call this whenever they \
             ask about pull requests, code review, or what they shipped. Use state \
             'merged' for what they shipped, and whose 'reviewing' for what is waiting \
             on them. Covers every connected account."
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "days": { "type": "integer" },
                    "state": {
                        "type": "string",
                        "enum": ["open", "closed", "merged", "all"],
                        "description": "Which pull requests to return. Defaults to open.",
                    },
                    "whose": {
                        "type": "string",
                        "enum": ["mine", "reviewing"],
                        "description": "'mine' for the user's own, 'reviewing' for ones \
                         waiting on their review. Defaults to mine.",
                    },
                },
                "required": [],
            }),
        }),
        Tool::function(ToolFunction {
            name: FETCH_CALENDAR.to_string(),
            description: "Fetch the user's calendar: meetings, when they are, and \
                 who is in them. Call this whenever the user asks about their day, their \
                 schedule, a meeting, or who they are seeing."
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "range": {
                        "type": "string",
                        "enum": ["today", "tomorrow", "week"],
                        "description": "Which stretch of calendar to return. Defaults to today.",
                    },
                },
                "required": [],
            }),
        }),
        Tool::function(ToolFunction {
            name: FETCH_RECENT_MAIL.to_string(),
            description: "Fetch the most recent messages in the user's Outlook inbox, with \
                 who sent them and a short preview. Call this whenever the user asks about \
                 email, what has come in, or who is waiting on them."
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {},
                "required": [],
            }),
        }),
        Tool::function(ToolFunction {
            name: FETCH_WORK_OVERVIEW.to_string(),
            description: "The user's work now: pull requests, issues, tickets, reviews, \
                 meetings. Call to prioritise or say what they did."
                .to_string(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "days": { "type": "integer", "description": "Days back. Default 7." },
                },
                "required": [],
            }),
        }),
    ]
}

/// What the model is offered on this machine: the tools whose service the user
/// has connected, and a sentence about the ones they have not.
#[derive(Debug, Clone)]
pub struct Offer {
    pub tools: Vec<Tool>,
    /// Added to the system prompt when something is missing. Hiding a tool
    /// removes the one place a "not connected" answer used to come from, so
    /// the model is told in words instead, for a few dozen tokens rather than
    /// a few hundred.
    pub not_connected: Option<String>,
}

/// [`catalog`], narrowed to the services that are connected.
///
/// A tool for a service nobody signed in to can only fail, and offering it is
/// how a pull request question came to be answered with a calendar call and a
/// calendar error that did not exist. A failed lookup of accounts offers
/// everything, as before: a storage error must not silently remove tools.
pub async fn catalog_for(pool: &SqlitePool) -> Offer {
    let connected = |service| async move {
        integrations::accounts(pool, service)
            .await
            .map(|accounts| !accounts.is_empty())
    };

    match (
        connected(integrations::GITHUB).await,
        connected(integrations::MICROSOFT).await,
        connected(integrations::CALENDAR).await,
    ) {
        (Ok(github), Ok(microsoft), Ok(subscribed)) => {
            offer_for(github, microsoft || subscribed, microsoft)
        }
        _ => offer_for(true, true, true),
    }
}

/// The pure half of [`catalog_for`], so the mapping is tested without a database.
fn offer_for(github: bool, calendar: bool, mail: bool) -> Offer {
    let tools = catalog()
        .into_iter()
        .filter(|tool| match tool.function.name.as_str() {
            FETCH_GITHUB_PRS => github,
            FETCH_CALENDAR => calendar,
            FETCH_RECENT_MAIL => mail,
            _ => true,
        })
        .collect();

    let mut missing = Vec::new();
    if !github {
        missing.push("GitHub pull requests");
    }
    match (calendar, mail) {
        (true, true) => {}
        (true, false) => missing.push("Outlook mail"),
        // A machine with mail has a calendar: the same sign-in reads both.
        (false, _) => missing.push("Outlook calendar and mail"),
    }

    let not_connected = (!missing.is_empty()).then(|| {
        format!(
            "Not connected on this machine: {}. If asked about these, say that \
             it is not connected and that connecting it in Settings would fix \
             that. Do not guess.",
            missing.join("; ")
        )
    });

    Offer {
        tools,
        not_connected,
    }
}

/// What to say when a question routed to `route` names a service nobody has
/// connected, or `None` when it is connected (or cannot be told).
///
/// The router places a question by meaning and the read that follows fails with
/// "not connected". Handing that to the model was the bug: with no Outlook the
/// calendar tool is not offered, the only tool left is the work overview, and
/// the model answered "no meetings" from an overview that never looked. The
/// answer is known before any model runs, so it is written here.
///
/// A subscribed calendar address counts as a calendar, because the overview
/// reads it. A failed lookup of accounts says nothing, as in [`catalog_for`].
pub async fn not_connected_for(pool: &SqlitePool, route: crate::router::Route) -> Option<String> {
    use crate::router::Route;

    let (services, name, what): (&[&str], &str, &str) = match route {
        Route::Github(_) => (&[integrations::GITHUB], "GitHub", "pull requests"),
        Route::Calendar(_) => (
            &[integrations::MICROSOFT, integrations::CALENDAR],
            "Outlook",
            "calendar",
        ),
        Route::Mail => (&[integrations::MICROSOFT], "Outlook", "mail"),
    };

    for service in services {
        match integrations::accounts(pool, service).await {
            Ok(accounts) if accounts.is_empty() => {}
            _ => return None,
        }
    }

    Some(format!(
        "{name} is not connected, so I can't see your {what}. Connecting it in Settings would fix that."
    ))
}

/// The read that answers a question routed to `route`, with what it is called
/// in the material the model is shown.
///
/// **Broader than a model would ask for, except where the router said.** The
/// GitHub view is chosen by the router, so a question about reviews reads only
/// reviews. Calendar takes the week, since nobody has chosen a day, and the
/// clock is already in the prompt to say which day is which.
pub fn calls_for(route: crate::router::Route) -> Vec<(&'static str, ToolCall)> {
    use crate::router::{CalendarRange, GithubView, Route};

    let call = |id: &str, name: &str, arguments: Value| {
        ToolCall::new(
            id,
            ToolCallFunction {
                name: name.to_string(),
                arguments: arguments.to_string(),
            },
        )
    };

    match route {
        Route::Github(view) => {
            let (label, arguments) = match view {
                GithubView::Reviewing => (
                    "Pull requests waiting on my review",
                    json!({ "state": "open", "whose": "reviewing" }),
                ),
                GithubView::Open => (
                    "My open pull requests",
                    json!({ "state": "open", "whose": "mine" }),
                ),
                GithubView::Merged => (
                    "My merged pull requests",
                    json!({ "state": "merged", "whose": "mine" }),
                ),
            };

            vec![(label, call("routed_1", FETCH_GITHUB_PRS, arguments))]
        }
        Route::Calendar(range) => {
            let (label, name) = match range {
                CalendarRange::Today => ("My calendar today", "today"),
                CalendarRange::Tomorrow => ("My calendar tomorrow", "tomorrow"),
                CalendarRange::Week => ("My calendar this week", "week"),
            };

            vec![(
                label,
                call("routed_1", FETCH_CALENDAR, json!({ "range": name })),
            )]
        }
        Route::Mail => vec![(
            "My recent mail",
            call("routed_1", FETCH_RECENT_MAIL, json!({})),
        )],
    }
}

/// A tool call the model wrote out as its answer, rather than the engine
/// recognising it as one.
///
/// Llama 3.2 writes a call as a bare object, `{"name": "...", "parameters":
/// {...}}`, with no wrapper tag. The server's parser does not always catch that
/// form, so the reply arrives as plain content and the loop took it for the
/// answer: Windows showed the JSON itself. Measured on Llama 3.2 3B, which is
/// what that machine runs.
///
/// Only a reply that is *entirely* one such object counts, optionally inside a
/// code fence or `<tool_call>` tags. A sentence that merely contains braces is
/// an answer. Returns the name and the arguments as written, for any name: the
/// caller decides whether it is a tool Chief has.
fn written_call(content: &str) -> Option<(String, Value)> {
    let mut text = content.trim();

    for (open, close) in [
        ("<tool_call>", "</tool_call>"),
        ("```json", "```"),
        ("```", "```"),
    ] {
        if let Some(inner) = text.strip_prefix(open) {
            text = inner.strip_suffix(close).unwrap_or(inner).trim();
            break;
        }
    }

    let object: Value = serde_json::from_str(text).ok()?;
    let name = object.get("name")?.as_str()?.to_string();

    // `name` plus an arguments field is what makes it a call. A bare
    // `{"name": "Sam"}` is somebody's data.
    let arguments = object
        .get("parameters")
        .or_else(|| object.get("arguments"))?
        .clone();

    Some((name, arguments))
}

/// The call a reply is made of, when it is one of Chief's own tools written out
/// as text. `id` is what the result will be returned under.
pub fn call_in_text(content: &str, id: &str) -> Option<ToolCall> {
    let (name, arguments) = written_call(content)?;

    if !NAMES.contains(&name.as_str()) {
        return None;
    }

    Some(ToolCall::new(
        id,
        ToolCallFunction {
            name,
            arguments: arguments.to_string(),
        },
    ))
}

/// Whether a reply opens with the name of one of Chief's tools.
///
/// Gemma 4 E2B describes a call instead of making it: "fetch_calendar with range
/// tomorrow", or the name and then its arguments a line each. No answer to a
/// person starts that way, so it is a call that failed and not a reply. What
/// follows the name is not read: it has no fixed form, and guessing at it could
/// look up the wrong thing.
pub fn describes_a_call(content: &str) -> bool {
    let start = content.trim_start_matches(|letter: char| !letter.is_alphanumeric());

    NAMES.iter().any(|name| start.starts_with(name))
}

/// Whether a reply is a tool call written out as text, of any name — which is
/// never something to show a person.
pub fn is_call_in_text(content: &str) -> bool {
    written_call(content).is_some() || describes_a_call(content)
}

/// Run the tool the model asked for and return the JSON we feed back to it.
///
/// A failure is reported to the model rather than to the user: it gets an
/// `error` payload and can explain itself or try something else, which beats
/// collapsing the whole conversation.
pub async fn dispatch(context: &Context, call: &ToolCall) -> Value {
    match call.function.name.as_str() {
        FETCH_GITHUB_PRS => match parse(&call.function) {
            Ok(args) => {
                let since = args.days.map(|days| {
                    chrono::Local::now().date_naive()
                        - chrono::Duration::days(days.clamp(1, 92) - 1)
                });

                match fetch_github_prs(
                    &context.pool,
                    &context.github,
                    args.state,
                    args.whose,
                    since,
                )
                .await
                {
                    Ok(result) => result,
                    Err(error) => json!({ "error": error.to_string() }),
                }
            }
            Err(message) => json!({ "error": message }),
        },
        FETCH_CALENDAR => match parse_calendar(&call.function) {
            Ok(args) => match fetch_calendar(context, args.range).await {
                Ok(result) => result,
                Err(error) => json!({ "error": error.to_string() }),
            },
            Err(message) => json!({ "error": message }),
        },
        FETCH_RECENT_MAIL => match fetch_recent_mail(context).await {
            Ok(result) => result,
            Err(error) => json!({ "error": error.to_string() }),
        },
        FETCH_WORK_OVERVIEW => {
            let today = chrono::Local::now().date_naive();
            let days = parse_days(&call.function);

            crate::work::read(
                context,
                &crate::work::Scope {
                    done_since: today - chrono::Duration::days(days - 1),
                    day: true,
                    limit: if days > 7 {
                        crate::work::PERIOD
                    } else {
                        crate::work::MOST
                    },
                },
            )
            .await
            .as_tool_result()
            .unwrap_or_else(|| {
                json!({ "error": "nothing the user's work lives in is connected or could be \
                    read. Say so and name Settings as the fix." })
            })
        }
        unknown => json!({
            "error": format!("there is no tool called '{unknown}'"),
        }),
    }
}

/// A period's worth of finished work, ready to be written out in full.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listing {
    pub heading: String,
    pub lines: Vec<String>,
    /// What the reader should know about what was not read or not shown.
    pub notes: Vec<String>,
}

/// One merged pull request as a line, keeping the number a reader looks for.
fn pull_request_line(entry: &Value) -> String {
    let text = |key: &str| entry[key].as_str().unwrap_or_default();
    let merged = entry["merged_at"]
        .as_str()
        .map(|at| format!(", merged {}", at.chars().take(10).collect::<String>()))
        .unwrap_or_default();

    format!(
        "{} ({}#{}{merged})",
        text("title"),
        text("repository"),
        entry["number"].as_i64().unwrap_or_default()
    )
}

/// A long list of finished work for a period the model asked for, as lines.
///
/// Such a list is not handed back to the model to word. It is the reader's
/// whole question ("everything I merged this month"), and a list the length of
/// a month neither fits the window nor ends inside the answer ceiling — it was
/// cut to a handful, oldest first, and then cut off. Short lists, and every
/// question that named no period, go the usual way.
///
/// What triggers it is the period the model chose, never words in the question.
pub fn period_listing(call: &ToolCall, result: &Value) -> Option<Listing> {
    let listing = match call.function.name.as_str() {
        FETCH_GITHUB_PRS => {
            let args = parse(&call.function).ok()?;
            let days = args.days?;
            if args.state != PullRequestState::Merged || args.whose != Whose::Mine {
                return None;
            }
            let since =
                chrono::Local::now().date_naive() - chrono::Duration::days(days.clamp(1, 92) - 1);

            Listing {
                heading: format!("Merged since {}", since.format("%Y-%m-%d")),
                lines: result["pull_requests"]
                    .as_array()?
                    .iter()
                    .map(pull_request_line)
                    .collect(),
                notes: Vec::new(),
            }
        }
        FETCH_WORK_OVERVIEW if parse_days(&call.function) > 7 => {
            const DONE: &str = "my_recently_completed_work";

            let lines = result[DONE]
                .as_array()?
                .iter()
                .filter_map(|line| line.as_str().map(ToString::to_string))
                .collect();
            let mut notes = Vec::new();

            for entry in result["not_read"].as_array().into_iter().flatten() {
                if entry["list"] == DONE {
                    notes.push(format!(
                        "{} could not be read: {}.",
                        entry["source"].as_str().unwrap_or("A source"),
                        entry["why"].as_str().unwrap_or("it did not answer")
                    ));
                }
            }

            match &result["not_shown"][DONE] {
                Value::Number(more) => {
                    notes.push(format!("{more} more were found than are listed here."));
                }
                Value::String(_) => {
                    notes.push("There may be more than are listed here.".to_string());
                }
                _ => {}
            }

            Listing {
                heading: format!(
                    "Completed {}",
                    result["my_recently_completed_work_covers"]
                        .as_str()
                        .unwrap_or("recently")
                ),
                lines,
                notes,
            }
        }
        _ => return None,
    };

    (listing.lines.len() > crate::sections::BATCH).then_some(listing)
}

/// How many days of finished work the model asked for: a week unless it said,
/// and never more than a quarter. The model reads the period out of the
/// question ("over the past month" is 30); nothing here matches words.
fn parse_days(function: &ToolCallFunction) -> i64 {
    function
        .arguments()
        .ok()
        .and_then(|arguments| arguments["days"].as_i64())
        .map_or(7, |days| days.clamp(1, 92))
}

fn parse(function: &ToolCallFunction) -> Result<FetchGithubPrsArgs, String> {
    let arguments = function.arguments()?;

    // Models sometimes send an empty value instead of an empty object.
    if arguments.is_null() {
        return Ok(FetchGithubPrsArgs::default());
    }

    serde_json::from_value(arguments)
        .map_err(|error| format!("could not read the arguments: {error}"))
}

/// What to call an account when the model has to say whose work this is: the
/// name the user gave it, else who the provider says it is, else the key the
/// credential is stored under. Something is always available, and the last of
/// those is still recognisable to the person who connected it.
fn describe(account: &integrations::Account) -> String {
    account
        .label
        .clone()
        .or_else(|| account.identity.clone())
        .unwrap_or_else(|| account.account_key.clone())
}

/// Read the user's pull requests from GitHub with their own token.
///
/// Every connected account, and each pull request says which one it came from.
/// Reading only the first was silently answering about half the work of anyone
/// with a work and a personal account — the model could not tell it had half,
/// and neither could the user. Adding a tool *argument* would only move the
/// guess to the model, which knows less about the user's accounts than this
/// does; reading all of them removes the guess instead.
///
/// An account that will not answer is reported beside the ones that did, so a
/// single revoked token does not cost the user the rest of the answer. Nothing
/// readable at all is an error, which is how "Reconnect GitHub" reaches them.
pub async fn fetch_github_prs(
    pool: &SqlitePool,
    github: &github::Client,
    state: PullRequestState,
    whose: Whose,
    since: Option<chrono::NaiveDate>,
) -> Result<Value, github::Error> {
    let accounts = integrations::accounts(pool, integrations::GITHUB).await?;

    let mut pull_requests = Vec::new();
    let mut reports = Vec::new();
    let mut readable = 0;
    let mut refused = None;

    for account in &accounts {
        let name = describe(account);

        let session = GithubSession::new(pool, github, account.id);

        // A period is asked of GitHub with the date in the search, so a month
        // is a month rather than whichever of the latest few fall inside it.
        let read = match since {
            Some(since) if state == PullRequestState::Merged && whose == Whose::Mine => {
                session.merged_since(since, 100).await
            }
            _ => {
                session
                    .pull_requests(whose.into(), state.into(), PR_LIMIT)
                    .await
            }
        };

        match read {
            Ok(found) => {
                readable += 1;
                reports.push(json!({ "account": name, "count": found.len() }));

                // What is holding the user's own open pull requests up. Only
                // for those: it is one more request, and for somebody else's
                // work or finished work it has nothing to add. Best effort, so
                // a failure here costs the annotation and not the answer.
                let blockers = if whose == Whose::Mine && state == PullRequestState::Open {
                    session.blockers(PR_LIMIT).await.unwrap_or_default()
                } else {
                    Vec::new()
                };

                pull_requests.extend(github::as_tool_entries(&name, &found, &blockers));
            }
            Err(error) => {
                reports.push(json!({ "account": name, "error": error.to_string() }));
                refused = Some(error);
            }
        }
    }

    if readable == 0 {
        // Whatever the last account said, or — with none connected — the
        // sentence that tells the user what to do about it.
        return Err(refused.unwrap_or(github::Error::NotConnected));
    }

    Ok(json!({
        "pull_requests": pull_requests,
        "count": pull_requests.len(),
        "accounts": reports,
    }))
}

/// Which Outlook read to perform.
///
/// Data rather than a closure: both reads want the same "every connected
/// account, saying which is which" loop, and passing what to do into it as a
/// value keeps that loop written once without a higher-ranked lifetime nobody
/// has to think about.
enum OutlookRead {
    Events { from: String, to: String },
    Messages,
}

/// What a calendar read from a pasted address is called in an answer.
const SUBSCRIBED: &str = "Subscribed calendar";

/// Read the user's calendar with their own token.
pub(crate) async fn fetch_calendar(
    context: &Context,
    range: Range,
) -> Result<Value, microsoft::Error> {
    let (from, to) = range.window();
    let stamp = |at: chrono::NaiveDateTime| at.format("%Y-%m-%dT%H:%M:%S").to_string();

    let subscribed = crate::recipe::read_subscriptions_between(context, from, to).await;
    let outlook = read_outlook(
        context,
        &OutlookRead::Events {
            from: stamp(from),
            to: stamp(to),
        },
    )
    .await;

    // Two kinds of calendar, one answer. Outlook having nothing to say is only
    // the answer when no other calendar could be read either.
    let (mut events, mut accounts) = match outlook {
        Ok((Value::Array(events), accounts)) => (events, accounts),
        Ok((_, accounts)) => (Vec::new(), accounts),
        // Nothing could be read at all, which must never look like a free day.
        Err(error) if subscribed.iter().all(|(_, read)| read.is_none()) => {
            return match error {
                microsoft::Error::NotConnected if !subscribed.is_empty() => {
                    Ok(json!({ "error": "the subscribed calendar could not be read" }))
                }
                error => Err(error),
            };
        }
        Err(microsoft::Error::NotConnected) => (Vec::new(), Vec::new()),
        Err(error) => (
            Vec::new(),
            vec![json!({ "account": "Outlook", "error": error.to_string() })],
        ),
    };

    for (_, read) in subscribed {
        // Named for what it is and never by its address, which is a credential.
        accounts.push(match read {
            Some(found) => {
                let report = json!({ "account": SUBSCRIBED, "count": found.len() });
                events.extend(found.into_iter().map(|event| {
                    let mut entry = as_entry(event);
                    entry["account"] = json!(SUBSCRIBED);
                    entry
                }));
                report
            }
            None => json!({ "account": SUBSCRIBED, "error": "it could not be read" }),
        });
    }

    events.sort_by(|one, other| one["start"].as_str().cmp(&other["start"].as_str()));
    Ok(calendar_result(
        &Value::Array(events),
        &accounts,
        matches!(range, Range::Today).then(|| chrono::Local::now().naive_local()),
    ))
}

/// The calendar as the model reads it, with the sums done here rather than by the model: overlaps,
/// gaps and time in meetings, and, when `now` is given because the meetings are today's, which are
/// over, which is on and which is next.
fn calendar_result(
    events: &Value,
    accounts: &[Value],
    now: Option<chrono::NaiveDateTime>,
) -> Value {
    let list = events.as_array().map_or(&[][..], Vec::as_slice);
    let mut result = json!({ "count": list.len(), "accounts": accounts });
    let facts = crate::meeting_facts::facts(events);
    if !facts.is_empty() {
        result["facts"] = json!(facts);
    }
    match now.and_then(|now| crate::meeting_facts::day_so_far(list, now)) {
        Some(day) => {
            for (group, meetings) in day {
                result[group] = meetings;
            }
        }
        None => result["events"] = events.clone(),
    }
    result
}

/// Read the user's inbox with their own token.
async fn fetch_recent_mail(context: &Context) -> Result<Value, microsoft::Error> {
    let (messages, accounts) = read_outlook(context, &OutlookRead::Messages).await?;

    Ok(json!({
        "messages": messages,
        "count": messages.as_array().map_or(0, Vec::len),
        "accounts": accounts,
    }))
}

/// Read every connected Outlook account, saying which is which.
///
/// The same shape as the GitHub read: one account failing is that account's
/// failure, and only every account failing is the tool's.
async fn read_outlook(
    context: &Context,
    what: &OutlookRead,
) -> Result<(Value, Vec<Value>), microsoft::Error> {
    let accounts = integrations::accounts(&context.pool, integrations::MICROSOFT)
        .await
        .map_err(microsoft::Error::Storage)?;

    let mut items: Vec<Value> = Vec::new();
    let mut reports = Vec::new();
    let mut readable = 0;
    let mut refused = None;

    for account in &accounts {
        let name = describe(account);
        let session = OutlookSession::new(&context.pool, &context.microsoft, account.id);

        let found = match what {
            OutlookRead::Events { from, to } => session
                .events(from, to, microsoft::EVENT_LIMIT)
                .await
                .map(|events| events.into_iter().map(as_entry).collect::<Vec<_>>()),
            OutlookRead::Messages => session
                .messages(microsoft::READ_LIMIT)
                .await
                .map(|messages| messages.into_iter().map(as_entry).collect::<Vec<_>>()),
        };

        match found {
            Ok(found) => {
                readable += 1;
                let mut report = json!({ "account": name, "count": found.len() });
                if matches!(what, OutlookRead::Events { .. })
                    && found.len() >= usize::from(microsoft::EVENT_LIMIT)
                {
                    report["not_shown"] = json!("later meetings were not read");
                }
                reports.push(report);

                // Every entry names the account it came from, so an answer
                // about two mailboxes can say which one it means.
                items.extend(found.into_iter().map(|mut entry| {
                    if let Some(object) = entry.as_object_mut() {
                        object.insert("account".to_string(), json!(name));
                    }
                    entry
                }));
            }
            Err(error) => {
                reports.push(json!({ "account": name, "error": error.to_string() }));
                refused = Some(error);
            }
        }
    }

    if readable == 0 {
        // Whatever the last account said, or — with none connected — the
        // sentence that tells the user what to do about it.
        return Err(refused.unwrap_or(microsoft::Error::NotConnected));
    }

    Ok((Value::Array(items), reports))
}

fn as_entry<T: serde::Serialize>(one: T) -> Value {
    serde_json::to_value(one).unwrap_or_else(|_| json!({}))
}

fn parse_calendar(function: &ToolCallFunction) -> Result<FetchCalendarArgs, String> {
    let arguments = function.arguments()?;

    if arguments.is_null() {
        return Ok(FetchCalendarArgs::default());
    }

    serde_json::from_value(arguments)
        .map_err(|error| format!("could not read the arguments: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::migrated_pool;
    use crate::llama::test_support::serve;

    /// One page of GitHub search results, trimmed to the fields we read.
    const SEARCH_RESULTS: &str = r#"{
        "total_count": 1,
        "items": [{
            "number": 12,
            "title": "Add the tool calling orchestrator",
            "repository_url": "https://api.github.com/repos/scottmallinson/chief.ai",
            "state": "open",
            "draft": false,
            "html_url": "https://github.com/scottmallinson/chief.ai/pull/12",
            "updated_at": "2026-08-19T14:00:00Z"
        }]
    }"#;

    /// Only today has a meeting under way. Tomorrow's and the week's stay one
    /// list, and so does a day with nothing timed in it.
    #[test]
    fn only_todays_calendar_is_sorted_by_where_the_day_has_got_to() {
        let events = json!([
            { "subject": "Planning", "start": "2026-12-10T10:00:00", "end": "2026-12-10T11:00:00" },
            { "subject": "Review", "start": "2026-12-10T14:00:00", "end": "2026-12-10T15:00:00" },
        ]);
        let now = chrono::NaiveDate::from_ymd_opt(2026, 12, 10)
            .and_then(|day| day.and_hms_opt(10, 20, 0));

        let today = calendar_result(&events, &[], now);
        assert_eq!(today["in_progress_now"][0]["subject"], "Planning");
        assert_eq!(today["next_meeting"]["subject"], "Review");
        assert_eq!(today["count"], 2);
        assert!(today.get("events").is_none(), "{today}");
        assert!(today["facts"].is_array(), "{today}");

        let tomorrow = calendar_result(&events, &[], None);
        assert_eq!(tomorrow["events"], events);
        assert!(tomorrow.get("next_meeting").is_none(), "{tomorrow}");

        let free = calendar_result(&json!([]), &[], now);
        assert_eq!(free["events"], json!([]));
        assert_eq!(free["count"], 0);
    }

    /// The model reads the period out of the question; the code only keeps it
    /// sane. A missing, malformed or absurd value is a week or a quarter, never
    /// a failure of the whole tool.
    fn work_overview_call(arguments: &str) -> ToolCall {
        ToolCall::new(
            "call_1",
            ToolCallFunction {
                name: FETCH_WORK_OVERVIEW.to_string(),
                arguments: arguments.to_string(),
            },
        )
    }

    fn overview_with(done: usize) -> Value {
        let lines: Vec<String> = (0..done)
            .map(|n| format!("Work item (acme/api#{n})"))
            .collect();

        json!({
            "my_recently_completed_work": lines,
            "my_recently_completed_work_covers": "2026-09-28 to today",
            "not_read": [{ "list": "my_recently_completed_work", "source": "Jira", "why": "timed out" }],
            "not_shown": { "my_recently_completed_work": 4 },
        })
    }

    #[test]
    fn a_long_list_for_a_period_the_model_named_is_written_out_in_full() {
        let listing = period_listing(&work_overview_call(r#"{"days":30}"#), &overview_with(12))
            .expect("twelve lines for a month is a listing");

        assert_eq!(listing.heading, "Completed 2026-09-28 to today");
        assert_eq!(listing.lines.len(), 12);
        assert_eq!(
            listing.notes,
            vec![
                "Jira could not be read: timed out.".to_string(),
                "4 more were found than are listed here.".to_string()
            ],
            "what was not read or not shown is said, not left to look complete"
        );
    }

    #[test]
    fn a_short_list_or_a_question_with_no_period_goes_to_the_model_as_before() {
        assert_eq!(
            period_listing(&work_overview_call(r#"{"days":30}"#), &overview_with(5)),
            None
        );
        assert_eq!(
            period_listing(&work_overview_call("{}"), &overview_with(12)),
            None,
            "no period named, no listing"
        );
    }

    #[test]
    fn the_days_asked_for_are_a_week_unless_the_model_said_and_never_a_year() {
        let days = |arguments: Value| parse_days(&call(FETCH_WORK_OVERVIEW, arguments).function);

        assert_eq!(days(Value::Null), 7);
        assert_eq!(days(json!({})), 7);
        assert_eq!(days(json!({ "days": 30 })), 30);
        assert_eq!(days(json!({ "days": "thirty" })), 7);
        assert_eq!(days(json!({ "days": 0 })), 1);
        assert_eq!(days(json!({ "days": 4000 })), 92);
    }

    /// A call as it arrives from the engine: the arguments are a JSON string,
    /// not an object.
    fn call(name: &str, arguments: Value) -> ToolCall {
        ToolCall::new(
            "call_1",
            ToolCallFunction {
                name: name.to_string(),
                arguments: match arguments {
                    Value::Null => String::new(),
                    other => other.to_string(),
                },
            },
        )
    }

    /// A context whose GitHub client talks to `host`.
    async fn context(host: &str) -> Context {
        Context {
            pool: migrated_pool().await,
            github: github::Client::against(host).expect("should build a client"),
            microsoft: microsoft::Client::against(host).expect("should build a client"),
            calendar: crate::calendar::Client::new().expect("should build a client"),
            linear: crate::linear::Client::new().expect("should build a client"),
            atlassian: crate::atlassian::Client::new().expect("should build a client"),
            atlassian_rest: crate::atlassian::rest::Rest::new().expect("should build a client"),
        }
    }

    /// Connect one more GitHub account, named after itself the way a real
    /// sign-in names one.
    async fn connect(context: &Context, account_key: &str) {
        integrations::save(
            &context.pool,
            integrations::NewAccount {
                service: integrations::GITHUB,
                account_key,
                identity: Some(account_key),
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
    }

    /// The same as [`context`], with one GitHub account connected.
    async fn connected(host: &str) -> Context {
        let context = context(host).await;
        connect(&context, "octocat").await;

        context
    }

    const CALENDAR: &str = r#"{"value":[{
        "subject":"1:1 with Sam",
        "start":{"dateTime":"2026-08-28T10:00:00.0000000","timeZone":"UTC"},
        "end":{"dateTime":"2026-08-28T10:30:00.0000000","timeZone":"UTC"},
        "organizer":{"emailAddress":{"name":"Sam Patel","address":"sam@example.com"}},
        "attendees":[{"emailAddress":{"name":"Sam Patel","address":"sam@example.com"}},
                     {"emailAddress":{"address":"noname@example.com"}}],
        "isOnlineMeeting":true
    }]}"#;

    const INBOX: &str = r#"{"value":[{
        "subject":"Re: the migration",
        "from":{"emailAddress":{"name":"Dana Reid","address":"dana@example.com"}},
        "receivedDateTime":"2026-08-28T08:12:00Z",
        "bodyPreview":"Can you take a look before Friday?",
        "isRead":false
    }]}"#;

    /// A context with one Outlook account connected, talking to `host`.
    async fn outlook(host: &str) -> Context {
        let context = context(host).await;

        integrations::save(
            &context.pool,
            integrations::NewAccount {
                service: integrations::MICROSOFT,
                account_key: "someone@example.com",
                identity: Some("someone@example.com"),
                credential_kind: integrations::OAUTH,
                access_token: "graph_token",
                refresh_token: None,
                expires_at: None,
                scopes: None,
                client_id: None,
                client_secret: None,
            },
        )
        .await
        .expect("should store a credential");

        context
    }

    /// Graph answers in start order, so a cap below the size of the week took the
    /// meetings off its end.
    #[tokio::test]
    async fn a_busy_week_is_read_to_its_end() {
        let events: Vec<Value> = (0..40)
            .map(|n| {
                let at = format!("2026-01-{:02}T{:02}:00:00.0000000", 5 + n / 8, 8 + n % 8);
                json!({ "subject": format!("Meeting {n}"),
                    "start": { "dateTime": at, "timeZone": "UTC" },
                    "end": { "dateTime": at, "timeZone": "UTC" } })
            })
            .collect();
        let (host, server) = serve(vec![(
            "HTTP/1.1 200 OK",
            json!({ "value": events }).to_string(),
        )]);
        let context = outlook(&host).await;

        let result = dispatch(
            &context,
            &call("fetch_calendar", json!({ "range": "week" })),
        )
        .await;

        assert_eq!(result["count"], 40);
        let asked = server.await.expect("server").join("");
        let top: usize = asked
            .split("$top=")
            .nth(1)
            .and_then(|rest| rest.split('&').next())
            .and_then(|top| top.parse().ok())
            .expect("a page size");
        assert!(
            top > 40,
            "the week has 40 meetings and {top} were asked for"
        );
    }

    #[tokio::test]
    async fn reads_the_users_calendar() {
        let (host, server) = serve(vec![("HTTP/1.1 200 OK", CALENDAR)]);
        let context = outlook(&host).await;

        let result = dispatch(
            &context,
            &call("fetch_calendar", json!({ "range": "today" })),
        )
        .await;
        let events = result["finished_today"]
            .as_array()
            .unwrap_or_else(|| panic!("expected a list, got {result}"));

        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["subject"], json!("1:1 with Sam"));
        assert_eq!(events[0]["organiser"], json!("Sam Patel"));
        assert_eq!(events[0]["online"], json!(true));

        // A person with no name falls back to their address rather than being
        // dropped from the meeting.
        assert_eq!(
            events[0]["attendees"],
            json!(["Sam Patel", "noname@example.com"])
        );

        // Every entry says which mailbox it came from.
        assert_eq!(events[0]["account"], json!("someone@example.com"));

        let requests = server.await.expect("the stub should finish");
        let (request_line, _) = crate::llama::test_support::split(&requests[0]);

        assert!(
            request_line.contains("/me/calendarView"),
            "recurrences have to be expanded by Graph, not by us: {request_line}"
        );
        assert!(
            request_line.contains("startDateTime") && request_line.contains("endDateTime"),
            "the window is computed here, not by the model: {request_line}"
        );
        assert!(
            requests[0]
                .to_lowercase()
                .contains("authorization: bearer graph_token"),
            "the stored token should be sent"
        );
    }

    #[tokio::test]
    async fn reads_the_users_inbox() {
        let (host, server) = serve(vec![("HTTP/1.1 200 OK", INBOX)]);
        let context = outlook(&host).await;

        let result = dispatch(&context, &call("fetch_recent_mail", json!({}))).await;
        let messages = result["messages"]
            .as_array()
            .unwrap_or_else(|| panic!("expected a list, got {result}"));

        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0]["from"], json!("Dana Reid"));
        assert_eq!(messages[0]["unread"], json!(true));
        assert_eq!(
            messages[0]["preview"],
            json!("Can you take a look before Friday?")
        );

        let requests = server.await.expect("the stub should finish");
        let (request_line, _) = crate::llama::test_support::split(&requests[0]);

        assert!(
            request_line.contains("bodyPreview"),
            "a preview rather than whole bodies, or one read fills the window: {request_line}"
        );
    }

    #[tokio::test]
    async fn tells_the_model_when_outlook_is_not_connected() {
        // No reply is stubbed, because no request should be made: with no
        // account there is no token, and the read never leaves the machine.
        let (host, _server) = serve(Vec::<(&str, &str)>::new());
        let context = context(&host).await;

        let result = dispatch(&context, &call("fetch_calendar", json!({}))).await;

        assert!(
            result["error"]
                .as_str()
                .unwrap_or_default()
                .contains("connecting again"),
            "the model should be told what is missing, got {result}"
        );
    }

    #[test]
    fn the_catalogue_stays_inside_the_budget_it_is_paid_for_in() {
        let catalogue = catalog();

        assert!(
            catalogue.len() <= MAX_TOOLS,
            "{} tools is more than the {MAX_TOOLS} this prompt has room for",
            catalogue.len()
        );

        // Sent on every single turn, before the user has said anything, and
        // paid for in prefill. A tool added without noticing this is a tax on
        // every question thereafter.
        let rendered = serde_json::to_string(&catalogue).expect("should serialize");
        assert!(
            rendered.len() <= MAX_SCHEMA_CHARS,
            "the catalogue is {} characters, over the {MAX_SCHEMA_CHARS} budget",
            rendered.len()
        );
    }

    #[test]
    fn every_advertised_tool_has_somewhere_to_go() {
        // A name in the catalogue with no arm in the dispatcher is a tool the
        // model will call and be told does not exist.
        for tool in catalog() {
            let name = tool.function.name.clone();
            assert!(
                [
                    FETCH_GITHUB_PRS,
                    FETCH_CALENDAR,
                    FETCH_RECENT_MAIL,
                    FETCH_WORK_OVERVIEW
                ]
                .contains(&name.as_str()),
                "{name} is advertised but the dispatcher does not know it"
            );
        }
    }

    #[test]
    fn a_named_range_becomes_instants_rather_than_leaving_the_model_to_count() {
        let (from, to) = Range::Today.window();
        assert_eq!(from.time(), chrono::NaiveTime::MIN);
        assert!(to > from);

        let (tomorrow_from, _) = Range::Tomorrow.window();
        assert!(tomorrow_from > from, "tomorrow starts after today");

        let (_, week_to) = Range::Week.window();
        assert!(week_to > to, "a week reaches further than a day");
    }

    #[test]
    fn advertises_the_github_tool_in_the_openai_format() {
        let tools = catalog();
        let schema = serde_json::to_value(&tools).expect("should serialize");

        assert_eq!(schema[0]["type"], json!("function"));
        assert_eq!(schema[0]["function"]["name"], json!("fetch_github_prs"));
        assert_eq!(schema[0]["function"]["parameters"]["type"], json!("object"));
        assert_eq!(
            schema[0]["function"]["parameters"]["properties"]["state"]["enum"],
            json!(["open", "closed", "merged", "all"])
        );
    }

    #[tokio::test]
    async fn reads_the_users_pull_requests() {
        let (host, server) = serve(vec![("HTTP/1.1 200 OK", SEARCH_RESULTS)]);
        let context = connected(&host).await;

        let result = dispatch(&context, &call("fetch_github_prs", json!({}))).await;
        let prs = result["pull_requests"]
            .as_array()
            .unwrap_or_else(|| panic!("expected a list, got {result}"));

        assert_eq!(prs.len(), 1);
        assert_eq!(prs[0]["number"], json!(12));
        assert_eq!(prs[0]["repository"], json!("scottmallinson/chief.ai"));
        assert_eq!(prs[0]["state"], json!("open"));

        let requests = server.await.expect("the stub should finish");
        let (request_line, _) = crate::llama::test_support::split(&requests[0]);

        assert!(
            request_line.contains("/search/issues"),
            "unexpected request: {request_line}"
        );
        assert!(
            request_line.contains("is%3Apr") && request_line.contains("is%3Aopen"),
            "the query should ask for the user's open pull requests: {request_line}"
        );
        assert!(
            // Header names arrive lowercased on the wire.
            requests[0]
                .to_lowercase()
                .contains("authorization: bearer gho_token"),
            "the stored token should be sent"
        );
    }

    const BLOCKERS: &str = r#"{"data":{"viewer":{"pullRequests":{"nodes":[
      {"number":12,"isDraft":false,"repository":{"nameWithOwner":"scottmallinson/chief.ai"},
       "reviewDecision":"CHANGES_REQUESTED",
       "commits":{"nodes":[{"commit":{"statusCheckRollup":{"state":"FAILURE"}}}]},
       "reviewThreads":{"nodes":[{"isResolved":false}]}}]}}}}"#;

    #[tokio::test]
    async fn says_what_is_holding_up_the_users_own_open_pull_requests() {
        let (host, server) = serve(vec![
            ("HTTP/1.1 200 OK", SEARCH_RESULTS),
            ("HTTP/1.1 200 OK", BLOCKERS),
        ]);
        let context = connected(&host).await;

        let result = dispatch(&context, &call("fetch_github_prs", json!({}))).await;

        assert_eq!(
            result["pull_requests"][0]["status"],
            json!("checks failing, changes requested, 1 unresolved review comment")
        );

        let requests = server.await.expect("the stub should finish");
        assert_eq!(requests.len(), 2, "one search and one status read");
        let (line, _) = crate::llama::test_support::split(&requests[1]);
        assert!(line.starts_with("POST /graphql"), "{line}");
    }

    #[tokio::test]
    async fn leaves_the_answer_alone_when_the_status_read_fails() {
        let (host, server) = serve(vec![
            ("HTTP/1.1 200 OK", SEARCH_RESULTS),
            ("HTTP/1.1 502 Bad Gateway", "{}"),
        ]);
        let context = connected(&host).await;

        let result = dispatch(&context, &call("fetch_github_prs", json!({}))).await;

        assert_eq!(
            result["count"],
            json!(1),
            "the pull request is still listed"
        );
        assert!(
            result["pull_requests"][0].get("status").is_none(),
            "no status is invented when GitHub would not say: {result}"
        );
        server.await.expect("the stub should finish");
    }

    #[tokio::test]
    async fn does_not_ask_for_status_of_anything_but_the_users_own_open_work() {
        // Review requests are somebody else's; a closed one has nothing left
        // to be blocked on. Either would be a request that adds nothing.
        for arguments in [
            json!({ "whose": "reviewing" }),
            json!({ "state": "merged" }),
        ] {
            // A second reply is on offer. A stub that has answered everything
            // it was given simply stops listening, so an unwanted second
            // request would otherwise go nowhere and prove nothing: here it
            // would be answered, and the stub would be finished.
            let (host, server) = serve(vec![
                ("HTTP/1.1 200 OK", SEARCH_RESULTS),
                ("HTTP/1.1 200 OK", BLOCKERS),
            ]);
            let context = connected(&host).await;

            dispatch(&context, &call("fetch_github_prs", arguments.clone())).await;

            assert!(
                !server.is_finished(),
                "{arguments} should make one request, not ask for status as well"
            );
            server.abort();
        }
    }

    #[tokio::test]
    async fn asks_github_for_the_requested_state() {
        let (host, server) = serve(vec![("HTTP/1.1 200 OK", SEARCH_RESULTS)]);
        let context = connected(&host).await;

        dispatch(
            &context,
            &call("fetch_github_prs", json!({ "state": "closed" })),
        )
        .await;

        let requests = server.await.expect("the stub should finish");
        let (request_line, _) = crate::llama::test_support::split(&requests[0]);

        assert!(
            request_line.contains("is%3Aclosed"),
            "unexpected request: {request_line}"
        );
    }

    #[tokio::test]
    async fn reads_every_account_and_says_which_is_which() {
        // Answering out of one account was answering about half of a two-account
        // user's work, confidently and with nothing to say so.
        // Each account is a search and then a status read, in that order.
        const NOTHING_WRONG: &str = r#"{"data":{"viewer":{"pullRequests":{"nodes":[]}}}}"#;
        let (host, server) = serve(vec![
            ("HTTP/1.1 200 OK", SEARCH_RESULTS),
            ("HTTP/1.1 200 OK", NOTHING_WRONG),
            ("HTTP/1.1 200 OK", SEARCH_RESULTS),
            ("HTTP/1.1 200 OK", NOTHING_WRONG),
        ]);
        let context = connected(&host).await;
        connect(&context, "hubot").await;

        let result = dispatch(&context, &call("fetch_github_prs", json!({}))).await;
        let prs = result["pull_requests"]
            .as_array()
            .unwrap_or_else(|| panic!("expected a list, got {result}"));

        assert_eq!(prs.len(), 2, "both accounts should have been read");
        assert_eq!(result["count"], json!(2));
        assert_eq!(prs[0]["account"], json!("octocat"));
        assert_eq!(prs[1]["account"], json!("hubot"));

        // And a per-account tally, so the model can say what it looked at even
        // when an account has nothing to report.
        let accounts = result["accounts"]
            .as_array()
            .unwrap_or_else(|| panic!("expected a report per account, got {result}"));

        assert_eq!(accounts.len(), 2);
        assert_eq!(accounts[0]["account"], json!("octocat"));
        assert_eq!(accounts[0]["count"], json!(1));

        assert_eq!(
            server.await.expect("the stub should finish").len(),
            4,
            "each account is a search and a status read of its own, with its own token"
        );
    }

    #[tokio::test]
    async fn answers_with_the_accounts_it_could_read() {
        // One connection needing attention is worth saying; it is not worth
        // withholding the work the other account did answer for.
        let (host, server) = serve(vec![
            (
                "HTTP/1.1 401 Unauthorized",
                r#"{"message":"Bad credentials"}"#,
            ),
            ("HTTP/1.1 200 OK", SEARCH_RESULTS),
        ]);
        let context = connected(&host).await;
        connect(&context, "hubot").await;

        let result = dispatch(&context, &call("fetch_github_prs", json!({}))).await;
        let prs = result["pull_requests"]
            .as_array()
            .unwrap_or_else(|| panic!("expected a list, got {result}"));

        assert_eq!(prs.len(), 1);
        assert_eq!(prs[0]["account"], json!("hubot"));

        let accounts = result["accounts"]
            .as_array()
            .unwrap_or_else(|| panic!("expected a report per account, got {result}"));

        assert!(
            accounts[0]["error"]
                .as_str()
                .is_some_and(|message| message.contains("Reconnect GitHub")),
            "the refused account should say so: {result}"
        );

        server.await.expect("the stub should finish");
    }

    #[tokio::test]
    async fn calls_an_account_what_the_user_called_it() {
        let (host, server) = serve(vec![("HTTP/1.1 200 OK", SEARCH_RESULTS)]);
        let context = connected(&host).await;
        let account = integrations::accounts(&context.pool, integrations::GITHUB)
            .await
            .expect("should read")[0]
            .id;

        integrations::set_label(&context.pool, account, Some("Work"))
            .await
            .expect("should label");

        let result = dispatch(&context, &call("fetch_github_prs", json!({}))).await;

        assert_eq!(
            result["pull_requests"][0]["account"],
            json!("Work"),
            "a name the user gave the account is the one they will recognise"
        );

        server.await.expect("the stub should finish");
    }

    #[tokio::test]
    async fn asks_github_for_merged_pull_requests() {
        let (host, server) = serve(vec![("HTTP/1.1 200 OK", SEARCH_RESULTS)]);
        let context = connected(&host).await;

        dispatch(
            &context,
            &call("fetch_github_prs", json!({ "state": "merged" })),
        )
        .await;

        let requests = server.await.expect("the stub should finish");
        let (request_line, _) = crate::llama::test_support::split(&requests[0]);

        assert!(
            request_line.contains("is%3Amerged"),
            "unexpected request: {request_line}"
        );
    }

    /// "Merged over the past month" puts the date in the search. Without it the
    /// answer is the latest few merges, which on a quiet week reach back a month
    /// and on a busy one do not, and nothing says which.
    ///
    /// Proved by ignoring `days`: the request has no `merged:>=`.
    #[tokio::test]
    async fn a_period_of_merged_pull_requests_is_asked_of_github_by_date() {
        let (host, server) = serve(vec![("HTTP/1.1 200 OK", SEARCH_RESULTS)]);
        let context = connected(&host).await;
        let since = chrono::Local::now().date_naive() - chrono::Duration::days(29);

        dispatch(
            &context,
            &call("fetch_github_prs", json!({ "state": "merged", "days": 30 })),
        )
        .await;

        let requests = server.await.expect("the stub should finish");
        let (request_line, _) = crate::llama::test_support::split(&requests[0]);

        assert!(
            request_line.contains(&format!("merged%3A%3E%3D{}", since.format("%Y-%m-%d"))),
            "the date was not part of the search: {request_line}"
        );
        assert!(
            request_line.contains("per_page=100"),
            "a month is asked for a full page: {request_line}"
        );
    }

    #[tokio::test]
    async fn tells_the_model_when_github_is_not_connected() {
        let context = context("http://127.0.0.1:1").await;

        let result = dispatch(&context, &call("fetch_github_prs", json!({}))).await;

        assert!(
            result["error"]
                .as_str()
                .is_some_and(|message| message.contains("not connected")),
            "got {result}"
        );
    }

    #[tokio::test]
    async fn tells_the_model_when_the_token_was_rejected() {
        let (host, server) = serve(vec![(
            "HTTP/1.1 401 Unauthorized",
            r#"{"message":"Bad credentials"}"#,
        )]);
        let context = connected(&host).await;

        let result = dispatch(&context, &call("fetch_github_prs", json!({}))).await;

        assert!(
            result["error"]
                .as_str()
                .is_some_and(|message| message.contains("Reconnect GitHub")),
            "got {result}"
        );

        server.await.expect("the stub should finish");
    }

    #[tokio::test]
    async fn copes_with_missing_arguments() {
        let (host, server) = serve(vec![("HTTP/1.1 200 OK", SEARCH_RESULTS)]);
        let context = connected(&host).await;

        let result = dispatch(&context, &call("fetch_github_prs", Value::Null)).await;

        assert!(result["pull_requests"].is_array(), "got {result}");
        server.await.expect("the stub should finish");
    }

    #[tokio::test]
    async fn tells_the_model_when_arguments_make_no_sense() {
        let context = context("http://127.0.0.1:1").await;

        let result = dispatch(
            &context,
            &call("fetch_github_prs", json!({ "state": "sideways" })),
        )
        .await;

        assert!(
            result["error"].is_string(),
            "expected an error payload, got {result}"
        );
    }

    #[tokio::test]
    async fn tells_the_model_when_a_tool_does_not_exist() {
        let context = context("http://127.0.0.1:1").await;

        let result = dispatch(&context, &call("send_everything_to_the_cloud", json!({}))).await;

        assert!(
            result["error"]
                .as_str()
                .is_some_and(|message| message.contains("no tool called")),
            "got {result}"
        );
    }

    #[test]
    fn reads_the_call_llama_writes_as_text() {
        let call = call_in_text(
            r#"{"name": "fetch_calendar", "parameters": {"range": "week"}}"#,
            "t",
        )
        .expect("a bare call should be read");
        assert_eq!(call.function.name, "fetch_calendar");
        assert_eq!(call.function.arguments, r#"{"range":"week"}"#);

        assert!(call_in_text(
            "```json\n{\"name\": \"fetch_recent_mail\", \"arguments\": {}}\n```",
            "t"
        )
        .is_some());
        assert!(call_in_text(
            "<tool_call>{\"name\": \"fetch_recent_mail\", \"arguments\": {}}</tool_call>",
            "t"
        )
        .is_some());
    }

    #[test]
    fn reads_a_pull_request_in_review_or_in_draft_as_an_open_one() {
        let state = |written: &str| {
            serde_json::from_value::<FetchGithubPrsArgs>(json!({
                "state": written, "whose": "reviewing",
            }))
            .map(|args| (args.state, args.whose))
        };

        for written in ["open", "reviewing", "draft"] {
            assert_eq!(
                state(written).expect("should be understood"),
                (PullRequestState::Open, Whose::Reviewing)
            );
        }

        // Anything else is still the model's to put right, not Chief's to guess.
        assert!(state("shipped").is_err());
    }

    #[test]
    fn tells_a_described_call_from_an_answer_about_one() {
        // As Gemma 4 E2B wrote them.
        for text in [
            "fetch_github_prs with state open",
            "fetch_github_prs\nstate: open\nwhose: mine",
            "`fetch_calendar` with range tomorrow",
            "fetch_github_prs\n",
        ] {
            assert!(describes_a_call(text), "{text:?}");
        }

        for text in [
            "",
            "You have two pull requests open.",
            "I could not reach GitHub, so fetch_github_prs returned nothing.",
            "Fetch the calendar from Outlook first.",
        ] {
            assert!(!describes_a_call(text), "{text:?}");
        }
    }

    #[test]
    fn does_not_mistake_prose_or_data_for_a_call() {
        for text in [
            "I will call {\"name\": \"fetch_calendar\", \"parameters\": {}} for you.",
            r#"{"name": "Sam"}"#,
            "Hello",
            "",
        ] {
            assert!(!is_call_in_text(text), "{text:?}");
        }
        // A tool Chief does not have is recognised as a call, and not run.
        assert!(is_call_in_text(
            r#"{"name": "fetch_weather", "parameters": {}}"#
        ));
        assert!(call_in_text(r#"{"name": "fetch_weather", "parameters": {}}"#, "t").is_none());
    }

    fn names(offer: &Offer) -> Vec<&str> {
        offer
            .tools
            .iter()
            .map(|tool| tool.function.name.as_str())
            .collect()
    }

    #[test]
    fn offers_every_tool_when_everything_is_connected() {
        let offer = offer_for(true, true, true);

        assert_eq!(
            names(&offer),
            [
                FETCH_GITHUB_PRS,
                FETCH_CALENDAR,
                FETCH_RECENT_MAIL,
                FETCH_WORK_OVERVIEW
            ]
        );
        assert!(offer.not_connected.is_none());
    }

    #[test]
    fn leaves_out_the_tools_of_a_service_that_is_not_connected() {
        let github_only = offer_for(true, false, false);
        assert_eq!(names(&github_only), [FETCH_GITHUB_PRS, FETCH_WORK_OVERVIEW]);
        let note = github_only
            .not_connected
            .expect("should say what is missing");
        assert!(note.contains("Outlook"), "{note}");
        assert!(!note.contains("GitHub"), "{note}");

        let outlook_only = offer_for(false, true, true);
        assert_eq!(
            names(&outlook_only),
            [FETCH_CALENDAR, FETCH_RECENT_MAIL, FETCH_WORK_OVERVIEW]
        );
        let note = outlook_only
            .not_connected
            .expect("should say what is missing");
        assert!(note.contains("GitHub"), "{note}");
        assert!(!note.contains("Outlook"), "{note}");

        let nothing = offer_for(false, false, false);
        assert_eq!(names(&nothing), [FETCH_WORK_OVERVIEW]);
        let note = nothing.not_connected.expect("should say what is missing");
        assert!(
            note.contains("GitHub") && note.contains("Outlook"),
            "{note}"
        );
    }

    /// The reason for the note: a hidden tool can no longer return "not
    /// connected", so the sentence has to be in the prompt instead.
    #[test]
    fn the_note_tells_the_model_what_to_say_and_not_to_guess() {
        let note = offer_for(false, false, false)
            .not_connected
            .expect("a note");
        assert!(note.contains("not connected"), "{note}");
        assert!(note.contains("Settings"), "{note}");
        assert!(note.contains("Do not guess"), "{note}");
    }

    #[tokio::test]
    async fn reads_which_services_are_connected_from_the_accounts() {
        let pool = migrated_pool().await;

        let none = catalog_for(&pool).await;
        assert_eq!(
            none.tools.len(),
            1,
            "nothing is connected yet, so only the overview is offered"
        );

        for (service, key) in [
            (integrations::GITHUB, "octocat"),
            (integrations::MICROSOFT, "me@example.com"),
        ] {
            integrations::save(
                &pool,
                integrations::NewAccount {
                    service,
                    account_key: key,
                    identity: Some(key),
                    credential_kind: integrations::OAUTH,
                    access_token: "token",
                    refresh_token: None,
                    expires_at: None,
                    scopes: None,
                    client_id: None,
                    client_secret: None,
                },
            )
            .await
            .expect("should store a credential");
        }

        let both = catalog_for(&pool).await;
        assert_eq!(both.tools.len(), catalog().len());
        assert!(both.not_connected.is_none());
    }

    async fn connect_service(pool: &SqlitePool, service: &'static str) {
        integrations::save(
            pool,
            integrations::NewAccount {
                service,
                account_key: "someone",
                identity: Some("someone"),
                credential_kind: integrations::OAUTH,
                access_token: "token",
                refresh_token: None,
                expires_at: None,
                scopes: None,
                client_id: None,
                client_secret: None,
            },
        )
        .await
        .expect("should store a credential");
    }

    #[tokio::test]
    async fn says_in_code_which_routed_service_is_not_connected() {
        use crate::router::{CalendarRange, GithubView, Route};

        let pool = migrated_pool().await;

        for (route, name, what) in [
            (
                Route::Calendar(CalendarRange::Tomorrow),
                "Outlook",
                "calendar",
            ),
            (Route::Mail, "Outlook", "mail"),
            (Route::Github(GithubView::Open), "GitHub", "pull requests"),
        ] {
            let said = not_connected_for(&pool, route)
                .await
                .expect("nothing is connected, so it should say so");
            assert!(said.contains(name) && said.contains(what), "{said}");
            assert!(
                said.contains("not connected") && said.contains("Settings"),
                "{said}"
            );
        }

        connect_service(&pool, integrations::MICROSOFT).await;
        assert_eq!(
            not_connected_for(&pool, Route::Mail).await,
            None,
            "Outlook is connected now"
        );
        assert_eq!(
            not_connected_for(&pool, Route::Calendar(CalendarRange::Week)).await,
            None
        );
        assert!(
            not_connected_for(&pool, Route::Github(GithubView::Open))
                .await
                .is_some(),
            "GitHub still is not"
        );
    }

    /// The work overview reads a subscribed calendar, so a person with only an
    /// address pasted in has a calendar and must not be told they have none.
    #[tokio::test]
    async fn a_subscribed_calendar_counts_as_a_calendar_but_not_as_mail() {
        use crate::router::{CalendarRange, Route};

        let pool = migrated_pool().await;
        connect_service(&pool, integrations::CALENDAR).await;

        assert_eq!(
            not_connected_for(&pool, Route::Calendar(CalendarRange::Today)).await,
            None
        );
        assert!(not_connected_for(&pool, Route::Mail).await.is_some());
    }

    /// A person whose only calendar is a pasted address can ask about tomorrow
    /// and about the week, not only about today.
    #[tokio::test]
    async fn a_subscribed_calendar_answers_for_tomorrow_and_for_the_week() {
        let tomorrow = chrono::Local::now().date_naive() + chrono::Duration::days(1);
        let file: &'static str = Box::leak(
            format!(
                "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a\r\nSUMMARY:Planning\r\n\
                 DTSTART:{}T093000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
                tomorrow.format("%Y%m%d")
            )
            .into_boxed_str(),
        );
        let (host, _server) = serve(vec![("HTTP/1.1 200 OK", file); 3]);
        let mut context = context(&host).await;
        context.calendar = crate::calendar::Client::insecure().expect("client");
        integrations::save(
            &context.pool,
            integrations::NewAccount {
                service: integrations::CALENDAR,
                account_key: &host,
                identity: None,
                credential_kind: integrations::SUBSCRIPTION,
                access_token: &host,
                refresh_token: None,
                expires_at: None,
                scopes: None,
                client_id: None,
                client_secret: None,
            },
        )
        .await
        .expect("saved");

        for (range, expected) in [("today", 0), ("tomorrow", 1), ("week", 1)] {
            let result =
                dispatch(&context, &call("fetch_calendar", json!({ "range": range }))).await;
            assert_eq!(result["count"], json!(expected), "{range}: {result}");
            assert!(
                !result.to_string().contains(&host),
                "the address is a credential: {result}"
            );
        }

        let offer = catalog_for(&context.pool).await;
        assert!(offer
            .tools
            .iter()
            .any(|tool| tool.function.name == FETCH_CALENDAR));
        let missing = offer.not_connected.expect("a note");
        assert!(!missing.contains("calendar"), "{missing}");

        // The stub has nothing left to say, so the calendar cannot be read. That
        // must never look like a free day.
        let unread = dispatch(&context, &call("fetch_calendar", json!({}))).await;
        assert!(unread["error"].is_string(), "{unread}");
    }
}
