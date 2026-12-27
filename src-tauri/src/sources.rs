//! The trackers and calendars a user has connected, each read the same way.
//!
//! "What should I prioritise?" and "draft my standup" are about the user's
//! work, and which tools that work lives in is the user's choice: some have
//! GitHub, some Linear or Jira, some only a calendar. So nothing that answers
//! them may assume one. Each read here reports whether anything of its kind is
//! connected, whether anything answered, and what failed — three different
//! statements that an empty list would run together.
//!
//! **Everything that reads a tracker reads it here**: the brief, the questions
//! about "my work", the standup and `/items`. What to do about a source that
//! failed is the caller's: a brief leaves it out, because a brief with a
//! calendar and no mail is worth having, and a question says what it could not
//! read.

use chrono::NaiveDate;

use crate::atlassian;
use crate::integrations::{self, Account, Credentials};
use crate::linear;
use crate::microsoft;
use crate::recipe::{self, Reach, Route};
use crate::session::AtlassianSession;

/// What reading one kind of source found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found<T> {
    pub items: Vec<T>,
    /// An account of this kind is connected. Without one the source is simply
    /// not part of the user's setup and is not mentioned.
    pub connected: bool,
    /// At least one account answered, so an empty `items` means "nothing".
    pub answered: bool,
    /// Why each account that did not answer could not be read. Never carries a
    /// credential: every error type involved is written not to.
    pub failed: Vec<String>,
    /// A read came back as full as it can be, so there may be more than this.
    /// Said wherever the items are, because a list that stops at a limit looks
    /// exactly like a complete one.
    pub full: bool,
}

impl<T> Default for Found<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            connected: false,
            answered: false,
            failed: Vec::new(),
            full: false,
        }
    }
}

impl<T> Found<T> {
    /// One account's answer, and the most that read could have returned.
    pub(crate) fn ok_up_to(&mut self, items: Vec<T>, limit: u8) {
        self.full |= items.len() >= usize::from(limit);
        self.ok(items);
    }

    pub(crate) fn ok(&mut self, mut items: Vec<T>) {
        self.answered = true;
        self.items.append(&mut items);
    }

    pub(crate) fn fail(&mut self, why: impl ToString) {
        self.failed.push(why.to_string());
    }
}

/// The connected accounts of one service, each with its credential, and what to
/// add their answers to. An account with no credential is already a failure in
/// it, worded by `missing`.
async fn connected<T>(
    context: &impl Reach,
    service: &str,
    missing: &str,
) -> (Found<T>, Vec<(Account, Credentials)>) {
    let mut found = Found::default();
    let mut ready = Vec::new();

    for account in integrations::accounts(context.pool(), service)
        .await
        .unwrap_or_default()
    {
        found.connected = true;

        match integrations::credentials(context.pool(), account.id).await {
            Ok(Some(credentials)) => ready.push((account, credentials)),
            _ => found.fail(missing),
        }
    }

    (found, ready)
}

async fn linear_workspaces<T>(context: &impl Reach) -> (Found<T>, Vec<(Account, Credentials)>) {
    connected(context, integrations::LINEAR, "Linear has no key saved").await
}

async fn atlassian_sites<T>(context: &impl Reach) -> (Found<T>, Vec<(Account, Credentials)>) {
    connected(
        context,
        integrations::ATLASSIAN,
        "Jira has no credential saved",
    )
    .await
}

/// Linear issues: what is assigned and open, or, given a date, what the user
/// completed on or after it.
pub async fn linear(context: &impl Reach, since: Option<NaiveDate>) -> Found<linear::Issue> {
    let (mut found, workspaces) = linear_workspaces(context).await;

    for (_, Credentials { access_token, .. }) in workspaces {
        let (read, limit) = match since {
            None => (
                context.linear().assigned(&access_token).await,
                linear::READ_LIMIT,
            ),
            Some(day) => (
                context
                    .linear()
                    .completed(&access_token, &day.format("%Y-%m-%d").to_string())
                    .await,
                linear::COMPLETED_LIMIT,
            ),
        };

        match read {
            Ok(read) => found.ok_up_to(read.issues, limit),
            Err(error) => found.fail(error),
        }
    }

    found
}

/// Open Linear issues with their detail and history: the user's own, or, given
/// a name, those of the person called exactly that.
pub async fn linear_items(context: &impl Reach, person: Option<&str>) -> Found<linear::Item> {
    let (mut found, workspaces) = linear_workspaces(context).await;

    for (_, Credentials { access_token, .. }) in workspaces {
        let read = match person {
            None => context.linear().items(&access_token).await,
            Some(name) => context.linear().items_of(&access_token, name).await,
        };

        match read {
            Ok(read) => found.ok_up_to(read, linear::ITEMS_LIMIT),
            Err(error) => found.fail(error),
        }
    }

    found
}

/// Which of somebody's Jira issues to read.
#[derive(Debug, Clone, Copy)]
pub enum JiraIssues<'a> {
    /// Assigned to the user and not finished.
    Assigned,
    /// The user's, resolved on or after this day.
    ResolvedSince(NaiveDate),
    /// Assigned to the person called exactly this, and not finished.
    ///
    /// Only over a pasted token: finding a person by name is a lookup the
    /// Remote MCP route has no deterministic tool for, so an account connected
    /// that way is said to be unable rather than asked something it would send
    /// to Rovo.
    AssignedTo(&'a str),
}

/// Jira issues, by whichever route each account was connected.
pub async fn jira(context: &impl Reach, which: JiraIssues<'_>) -> Found<atlassian::Issue> {
    let (mut found, sites) = atlassian_sites(context).await;

    for (account, credentials) in sites {
        let read = match recipe::route(&account, &credentials) {
            Route::Mcp => {
                let session =
                    AtlassianSession::new(context.pool(), context.atlassian(), account.id);

                match which {
                    JiraIssues::Assigned => session.assigned().await,
                    JiraIssues::ResolvedSince(day) => session.completed(day).await,
                    JiraIssues::AssignedTo(_) => {
                        found.fail(
                            "Jira is connected by sign-in, which cannot look up other people; \
                             connect it with an API token to read theirs",
                        );
                        continue;
                    }
                }
                .map_err(|error| error.to_string())
            }
            Route::Rest { site, email } => {
                let rest = context.atlassian_rest();
                let token = &credentials.access_token;

                match which {
                    JiraIssues::Assigned => rest.assigned(&site, &email, token).await,
                    JiraIssues::ResolvedSince(day) => {
                        rest.completed(&site, &email, token, day).await
                    }
                    JiraIssues::AssignedTo(name) => {
                        rest.assigned_to(&site, &email, token, name).await
                    }
                }
                .map_err(|error| error.to_string())
            }
        };

        match read {
            Ok(issues) => found.ok_up_to(issues, atlassian::READ_LIMIT),
            Err(error) => found.fail(error),
        }
    }

    found
}

/// Confluence pages the user has been writing.
///
/// Only over a pasted token: the MCP route does not ask for Confluence's
/// scopes, so an account connected that way takes no part. Read apart from
/// [`jira`] because it is a separate product and a separate permission: a token
/// that reads Jira may not reach it, and neither may cost the other.
pub async fn confluence(context: &impl Reach) -> Found<atlassian::rest::Page> {
    let (mut found, sites) = atlassian_sites(context).await;

    for (account, credentials) in sites {
        let Route::Rest { site, email } = recipe::route(&account, &credentials) else {
            continue;
        };

        match context
            .atlassian_rest()
            .pages(&site, &email, &credentials.access_token)
            .await
        {
            Ok(pages) => found.ok_up_to(pages, atlassian::READ_LIMIT),
            Err(error) => found.fail(error),
        }
    }

    found
}

/// Today's events from the calendars subscribed to by address.
pub async fn subscribed(
    context: &impl Reach,
    now: chrono::DateTime<chrono::Local>,
) -> Found<microsoft::Event> {
    let mut found = Found::default();

    for (_, read) in recipe::read_subscriptions_at(context, now).await {
        found.connected = true;

        match read {
            Some(events) => found.ok(events),
            None => found.fail("a subscribed calendar could not be read"),
        }
    }

    found
}

/// Every service at once, for the tests of what reads them all.
#[cfg(test)]
pub(crate) mod test_support {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use sqlx::SqlitePool;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use tokio::sync::Barrier;

    use crate::integrations::{self, NewAccount};
    use crate::llama::test_support::reserve;

    /// One stand-in service, and what it saw.
    pub struct Service {
        pub host: String,
        asked: Arc<AtomicUsize>,
        most: Arc<AtomicUsize>,
    }

    impl Service {
        /// How many requests it was sent.
        pub fn asked(&self) -> usize {
            self.asked.load(Ordering::SeqCst)
        }

        /// The most requests it had in hand at the same moment.
        pub fn most_at_once(&self) -> usize {
            self.most.load(Ordering::SeqCst)
        }
    }

    /// The services, which **answer nothing until all of them have been asked**.
    ///
    /// Reading one after another therefore never finishes, however quick the
    /// machine, so a test of reading them together needs no stopwatch. GitHub
    /// is also the slowest to answer, so an answer put together in the order
    /// the replies came in has GitHub last.
    pub struct Everything {
        pub github: Service,
        pub outlook: Service,
        pub calendar: Service,
        pub linear: Service,
        pub atlassian: Service,
        /// Whether Outlook and the calendar are connected at all.
        calendars: bool,
    }

    impl Everything {
        pub fn start() -> Self {
            Self::new(true)
        }

        /// GitHub and the trackers, for what reads only work items.
        pub fn without_calendars() -> Self {
            Self::new(false)
        }

        fn new(calendars: bool) -> Self {
            let all_asked = Arc::new(Barrier::new(if calendars { 5 } else { 3 }));
            let service = |answer, delay| start(answer, delay, all_asked.clone());

            Self {
                github: service(github, 60),
                outlook: service(outlook, 5),
                calendar: service(calendar, 5),
                linear: service(linear, 5),
                atlassian: service(atlassian, 5),
                calendars,
            }
        }

        fn connected(&self) -> Vec<(&'static str, &Service)> {
            let mut connected = vec![
                (integrations::GITHUB, &self.github),
                (integrations::LINEAR, &self.linear),
                (integrations::ATLASSIAN, &self.atlassian),
            ];
            if self.calendars {
                connected.push((integrations::MICROSOFT, &self.outlook));
                connected.push((integrations::CALENDAR, &self.calendar));
            }

            connected
        }

        /// Connect one account of each.
        pub async fn connect(&self, pool: &SqlitePool) {
            for (service, stub) in self.connected() {
                // An Atlassian account is keyed by its site, and a calendar's
                // credential is its address.
                let key = stub.host.trim_start_matches("http://");
                let kind = match service {
                    integrations::GITHUB | integrations::MICROSOFT => integrations::OAUTH,
                    _ => integrations::API_KEY,
                };

                integrations::save(
                    pool,
                    NewAccount {
                        service,
                        account_key: key,
                        identity: Some("sam@example.com"),
                        credential_kind: kind,
                        access_token: &stub.host,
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
        }
    }

    /// Wait for a read of [`Everything`], and check how it was asked.
    pub async fn read_together<T>(
        services: &Everything,
        read: impl std::future::Future<Output = T>,
    ) -> T {
        let found = tokio::time::timeout(Duration::from_secs(10), read)
            .await
            .expect("every service should be asked before any of them has answered");

        for (name, service) in services.connected() {
            assert!(service.asked() > 0, "{name} was not asked");
            assert_eq!(
                service.most_at_once(),
                1,
                "{name} should be asked one thing at a time"
            );
        }

        found
    }

    fn start(answer: fn(&str) -> String, delay: u64, all_asked: Arc<Barrier>) -> Service {
        let (host, listener) = reserve();
        let asked = Arc::new(AtomicUsize::new(0));
        let most = Arc::new(AtomicUsize::new(0));
        let service = Service {
            host,
            asked: asked.clone(),
            most: most.clone(),
        };

        tokio::spawn(async move {
            let listener = TcpListener::from_std(listener).expect("should adopt the listener");
            let in_hand = Arc::new(AtomicUsize::new(0));

            while let Ok((mut socket, _)) = listener.accept().await {
                let (asked, most) = (asked.clone(), most.clone());
                let (in_hand, all_asked) = (in_hand.clone(), all_asked.clone());

                tokio::spawn(async move {
                    let request = request(&mut socket).await;
                    let first = asked.fetch_add(1, Ordering::SeqCst) == 0;
                    most.fetch_max(in_hand.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);

                    if first {
                        all_asked.wait().await;
                    }
                    tokio::time::sleep(Duration::from_millis(delay)).await;

                    let body = answer(&request);
                    // Before the reply goes, or the next request could arrive
                    // while this one still counts.
                    in_hand.fetch_sub(1, Ordering::SeqCst);
                    let _ = socket
                        .write_all(
                            format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\
                                 Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                                body.len()
                            )
                            .as_bytes(),
                        )
                        .await;
                });
            }
        });

        service
    }

    /// One request, headers and body.
    async fn request(socket: &mut TcpStream) -> String {
        let mut request = String::new();
        let mut chunk = [0_u8; 4096];

        loop {
            let read = socket.read(&mut chunk).await.unwrap_or(0);
            request.push_str(&String::from_utf8_lossy(&chunk[..read]));

            if read == 0 {
                return request;
            }
            if let Some((headers, body)) = request.split_once("\r\n\r\n") {
                let expected = headers
                    .to_lowercase()
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length:")?.trim().parse().ok())
                    .unwrap_or(0);

                if body.len() >= expected {
                    return request;
                }
            }
        }
    }

    fn github(request: &str) -> String {
        // The search for issues, by what it was asked for.
        let (number, title) = if request.contains("review-requested") {
            (2, "Review me")
        } else if request.contains("is%3Amerged") || request.contains("merged%3A") {
            (3, "Merged already")
        } else if request.contains("is%3Aissue") {
            (4, "An issue")
        } else if request.starts_with("GET /search/issues") {
            (1, "My pull request")
        } else {
            // The GraphQL searches: what holds a pull request up, and a
            // listed person's own.
            return r#"{"data":{"search":{"nodes":[]}}}"#.to_string();
        };
        let now = chrono::Utc::now().to_rfc3339();

        format!(
            r#"{{ "total_count": 1, "items": [{{
                "number": {number}, "title": "{title}", "state": "open",
                "html_url": "https://github.com/acme/api/pull/{number}",
                "repository_url": "https://api.github.com/repos/acme/api",
                "created_at": "{now}", "updated_at": "{now}",
                "pull_request": {{ "merged_at": "{now}" }} }}] }}"#
        )
    }

    fn outlook(request: &str) -> String {
        if request.contains("calendarView") {
            // All day, so it is on the agenda whatever the time is.
            let today = chrono::Local::now().date_naive();

            format!(
                r#"{{"value":[{{"subject":"Offsite","isAllDay":true,
                    "start":{{"dateTime":"{today}T00:00:00.0000000","timeZone":"UTC"}},
                    "end":{{"dateTime":"{}T00:00:00.0000000","timeZone":"UTC"}}}}]}}"#,
                today + chrono::Duration::days(1)
            )
        } else {
            r#"{"value":[{"subject":"Budget","isRead":false,
                "from":{"emailAddress":{"name":"Priya"}},
                "receivedDateTime":"2026-08-28T07:00:00Z"}]}"#
                .to_string()
        }
    }

    fn calendar(_: &str) -> String {
        let today = chrono::Local::now().date_naive();

        [
            "BEGIN:VCALENDAR".to_string(),
            "BEGIN:VEVENT".to_string(),
            "UID:1".to_string(),
            format!("DTSTART;VALUE=DATE:{}", today.format("%Y%m%d")),
            "SUMMARY:School holiday".to_string(),
            "END:VEVENT".to_string(),
            "END:VCALENDAR".to_string(),
            String::new(),
        ]
        .join("\r\n")
    }

    fn linear(_: &str) -> String {
        r#"{"data":{"viewer":{"name":"Sam","email":"sam@example.com"},"issues":{"nodes":[
            {"identifier":"REC-42","title":"Read Linear","priority":0,
             "state":{"name":"In Progress","type":"started"}}]}}}"#
            .to_string()
    }

    fn atlassian(request: &str) -> String {
        if request.contains("/wiki/") {
            r#"{"results":[{"title":"Runbook","url":"/x",
                "resultGlobalContainer":{"title":"Platform"}}]}"#
                .to_string()
        } else if request.contains("/user/search") {
            r#"[{"accountId":"5b10","displayName":"Dana Vance","active":true,
                "accountType":"atlassian"}]"#
                .to_string()
        } else {
            r#"{"issues":[{"key":"PROJ-7","fields":{"summary":"Migrate the tenant",
                "status":{"name":"In Review"}}}]}"#
                .to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::migrated_pool;

    /// Signed in rather than given a token. The clients are the real ones, so a
    /// read that got as far as a request would fail differently or not at all.
    #[tokio::test]
    async fn a_signed_in_site_is_asked_for_neither_other_people_nor_pages() {
        let pool = migrated_pool().await;
        integrations::save(
            &pool,
            integrations::NewAccount {
                service: integrations::ATLASSIAN,
                account_key: "acme.atlassian.net",
                identity: Some("sam@example.com"),
                credential_kind: integrations::DCR,
                access_token: "token",
                refresh_token: None,
                expires_at: None,
                scopes: None,
                client_id: Some("minted"),
                client_secret: None,
            },
        )
        .await
        .expect("should store a credential");
        let context = crate::tools::Context {
            pool,
            github: crate::github::Client::against("127.0.0.1:1").expect("client"),
            microsoft: microsoft::Client::against("127.0.0.1:1").expect("client"),
            calendar: crate::calendar::Client::new().expect("client"),
            linear: linear::Client::new().expect("client"),
            atlassian: atlassian::Client::new().expect("client"),
            atlassian_rest: atlassian::rest::Rest::new().expect("client"),
        };

        let theirs = jira(&context, JiraIssues::AssignedTo("Dana Vance")).await;
        assert!(theirs.connected && !theirs.answered);
        assert_eq!(theirs.failed.len(), 1, "{:?}", theirs.failed);
        assert!(
            theirs.failed[0].contains("connect it with an API token"),
            "{:?}",
            theirs.failed
        );

        let pages = confluence(&context).await;
        assert!(pages.connected && !pages.answered);
        assert_eq!(pages.failed, Vec::<String>::new(), "no reason to report it");
    }
}
