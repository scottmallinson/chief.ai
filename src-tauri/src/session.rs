//! Reading from a connected account with the credentials Chief holds for it.
//!
//! Access tokens expire. Rather than making every caller think about that,
//! [`Session`] renews a rejected credential and retries the read once — so a
//! connection made weeks ago keeps working without the user reconnecting.
//!
//! [`Session`] is generic over the provider because storing, renewing and
//! re-storing a credential is the same work whoever issued it. What is *not*
//! generic is the reading, so each provider keeps a thin wrapper of its own —
//! [`GithubSession`] here. One example is not enough to draw a general reading
//! abstraction from, and guessing at one would cost more than it saves.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use sqlx::SqlitePool;

use crate::atlassian;
use crate::github::{self, Client, PullRequest, State};
use crate::integrations;
use crate::microsoft;
use crate::oauth::Provider;

/// The accounts that have been renewed since Chief started, each with the lock
/// a renewal holds.
static RENEWING: Mutex<BTreeMap<i64, Arc<tokio::sync::Mutex<()>>>> = Mutex::new(BTreeMap::new());

/// The lock one account's renewals take turns on.
///
/// One per account and not one for all of them, so a provider that is slow to
/// answer holds up nobody else's sign-in.
fn renewal_lock(account_id: i64) -> Arc<tokio::sync::Mutex<()>> {
    RENEWING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry(account_id)
        .or_default()
        .clone()
}

/// A conversation with one connected account.
pub struct Session<'a, P: Provider> {
    pool: &'a SqlitePool,
    provider: &'a P,
    account_id: i64,
    /// A registration to renew with, set only where one is being forced —
    /// tests, today. Otherwise the id is resolved when a renewal is actually
    /// needed, so an id the user pasted in Settings after this session was
    /// built is the one it renews with.
    client_id: Option<String>,
}

impl<'a, P: Provider> Session<'a, P> {
    pub fn new(pool: &'a SqlitePool, provider: &'a P, account_id: i64) -> Self {
        Self {
            pool,
            provider,
            account_id,
            client_id: None,
        }
    }

    /// The registration to renew this account with, if there is one.
    ///
    /// Read at renewal rather than at construction: a build that shipped
    /// without a client id can be given one in Settings, and a session created
    /// before that should not go on believing there is nothing to refresh
    /// with. A build with none anywhere simply cannot refresh — which is no
    /// reason to fail a plain read, so this is an `Option` rather than an
    /// error.
    async fn client_id(&self) -> Option<String> {
        if self.client_id.is_some() {
            return self.client_id.clone();
        }

        crate::oauth::registration::resolve(
            self.pool,
            P::SERVICE,
            self.provider.environment_client_id(),
            self.provider.client_id().ok(),
        )
        .await
        .ok()?
        .client_id
    }

    /// A session that renews with a known client id, for tests.
    #[cfg(test)]
    pub fn with_client_id(
        pool: &'a SqlitePool,
        provider: &'a P,
        account_id: i64,
        client_id: &str,
    ) -> Self {
        Self {
            pool,
            provider,
            account_id,
            client_id: Some(client_id.to_string()),
        }
    }

    /// The stored access token, or an error saying to reconnect.
    pub async fn token(&self) -> Result<String, P::Error> {
        Ok(self.credentials().await?.access_token)
    }

    async fn credentials(&self) -> Result<integrations::Credentials, P::Error> {
        integrations::credentials(self.pool, self.account_id)
            .await
            .map_err(P::Error::from)?
            .ok_or_else(|| P::Error::from(crate::db::Error::NotLoaded))
    }

    /// Swap an expired credential for a fresh one and store it.
    ///
    /// Without a refresh token or a client id there is nothing to try, and the
    /// caller reports that the user should reconnect rather than failing
    /// silently.
    ///
    /// **One at a time per account.** A refresh token works once: of two reads
    /// refused at the same moment, such as a question and the background pass,
    /// the second would spend a token the first had already used and be told to
    /// reconnect an account that is fine. So the second waits, sees that the
    /// stored token is no longer the one it was `refused` with, and uses that.
    async fn renew(&self, refused: &str) -> Result<Option<String>, P::Error> {
        let lock = renewal_lock(self.account_id);
        let _turn = lock.lock().await;

        let credentials = self.credentials().await?;

        if credentials.access_token != refused {
            return Ok(Some(credentials.access_token));
        }

        // **The account's own registration wins.** One OAuth client cannot
        // exchange another's refresh token, so a credential that recorded the
        // client it was issued to has to be renewed with that one — whatever
        // this machine has configured since. Until Atlassian there was no such
        // credential and every caller wrote `None`, which is why this used to
        // resolve the registration and nothing else; a client minted per
        // sign-in makes the distinction load-bearing rather than theoretical.
        let registration = match credentials.client_id.clone() {
            minted @ Some(_) => minted,
            None => self.client_id().await,
        };

        let (Some(refresh_token), Some(client_id)) = (&credentials.refresh_token, registration)
        else {
            return Ok(None);
        };

        let tokens = self.provider.refresh(&client_id, refresh_token).await?;

        integrations::store_tokens(
            self.pool,
            self.account_id,
            &tokens.access_token,
            // `store_tokens` writes what it is given, so a `None` here would
            // *clear* the refresh token rather than leave it. GitHub rotates
            // the pair on every renewal, but OAuth only says a provider *may*
            // issue a new refresh token — one that reuses the old one would
            // otherwise lose the only way back on its first renewal.
            tokens
                .refresh_token
                .as_deref()
                .or(credentials.refresh_token.as_deref()),
            // Nothing to record: the only provider here does not report a
            // lifetime for a refreshed token, and a stale expiry copied
            // forward would describe the token that has just been replaced.
            None,
        )
        .await
        .map_err(P::Error::from)?;

        Ok(Some(tokens.access_token))
    }

    /// Run a read with this account's credential, renewing once if the provider
    /// says the credential is no longer usable.
    ///
    /// One refusal, one renewal, one retry is the same policy whoever issued
    /// the token, and it is what [`Provider::is_token_rejected`] exists for:
    /// the shared layer decides *when* to renew, and the provider says only
    /// what a refusal looks like in its own errors. A provider's module is left
    /// with the reading.
    ///
    /// The token comes from the caller, already fetched, so a read that has its
    /// own account of a missing credential — "GitHub is not connected", rather
    /// than whatever the database said — keeps it.
    pub async fn renewing<T, F, Fut>(&self, token: String, read: F) -> Result<T, P::Error>
    where
        F: Fn(String) -> Fut,
        Fut: std::future::Future<Output = Result<T, P::Error>>,
    {
        match read(token.clone()).await {
            Err(refusal) if P::is_token_rejected(&refusal) => {
                // Nothing to renew with — no refresh token, or a build with no
                // client id — leaves the refusal standing, and that is the
                // error that tells the user to reconnect.
                let renewed = self.renew(&token).await?.ok_or(refusal)?;

                read(renewed).await
            }
            other => other,
        }
    }

    /// Record who this account belongs to, the first time we find out.
    pub async fn name_once(&self, identity: &str) -> Result<(), P::Error> {
        integrations::set_identity(self.pool, self.account_id, identity)
            .await
            .map_err(P::Error::from)
    }
}

/// Reading Outlook on behalf of one connected account.
///
/// The same shape as [`GithubSession`]: the session owns renewal, the provider
/// module owns the reading. Two of these now, which is what a third provider
/// would justify collapsing — one example is a guess and two is a pattern, but
/// the bodies here are four lines each and an abstraction over them would be
/// longer than they are.
pub struct OutlookSession<'a> {
    session: Session<'a, microsoft::Client>,
    client: &'a microsoft::Client,
}

impl<'a> OutlookSession<'a> {
    pub fn new(pool: &'a SqlitePool, client: &'a microsoft::Client, account_id: i64) -> Self {
        Self {
            session: Session::new(pool, client, account_id),
            client,
        }
    }

    /// What is in the calendar between two instants.
    pub async fn events(
        &self,
        from: &str,
        to: &str,
        limit: u8,
    ) -> Result<Vec<microsoft::Event>, microsoft::Error> {
        let token = self
            .session
            .token()
            .await
            .map_err(|_| microsoft::Error::NotConnected)?;

        self.session
            .renewing(token, |token| async move {
                self.client.events(&token, from, to, limit).await
            })
            .await
    }

    /// The most recent messages in the inbox.
    pub async fn messages(
        &self,
        limit: u8,
    ) -> Result<Vec<microsoft::MailMessage>, microsoft::Error> {
        let token = self
            .session
            .token()
            .await
            .map_err(|_| microsoft::Error::NotConnected)?;

        self.session
            .renewing(token, |token| async move {
                self.client.messages(&token, limit).await
            })
            .await
    }
}

/// Reading GitHub on behalf of one connected account.
/// Reading Jira for one connected Atlassian account.
///
/// The third of these, which is where the plan said an abstraction would be
/// justified — and it still is not. What differs between them is the reading,
/// and these bodies are the reading. What is shared is renewal, and
/// [`Session`] already holds it.
///
/// Atlassian is the one provider whose renewal needs the account's own client,
/// which [`Session::renew`] now prefers; nothing here has to know that.
pub struct AtlassianSession<'a> {
    session: Session<'a, atlassian::Client>,
    client: &'a atlassian::Client,
}

impl<'a> AtlassianSession<'a> {
    pub fn new(pool: &'a SqlitePool, client: &'a atlassian::Client, account_id: i64) -> Self {
        Self {
            session: Session::new(pool, client, account_id),
            client,
        }
    }

    /// What is assigned to this person and unfinished, across every site the
    /// credential reaches.
    ///
    /// One MCP conversation for all of them: `initialize` is a round trip, and
    /// opening one per site would pay it again for each.
    pub async fn assigned(&self) -> Result<Vec<atlassian::Issue>, atlassian::Error> {
        let token = self.session.token().await?;

        self.session
            .renewing(token, |token| async move {
                let mcp = self.client.connect(&token).await?;
                let mut found = Vec::new();

                for site in mcp.sites().await? {
                    found.extend(mcp.assigned(&site).await?);
                }

                Ok(found)
            })
            .await
    }

    /// What this person resolved since `since`, on the same terms.
    pub async fn completed(
        &self,
        since: chrono::NaiveDate,
    ) -> Result<Vec<atlassian::Issue>, atlassian::Error> {
        let token = self.session.token().await?;

        self.session
            .renewing(token, |token| async move {
                let mcp = self.client.connect(&token).await?;
                let mut found = Vec::new();

                for site in mcp.sites().await? {
                    found.extend(mcp.completed(&site, since).await?);
                }

                Ok(found)
            })
            .await
    }
}

pub struct GithubSession<'a> {
    session: Session<'a, Client>,
    client: &'a Client,
}

impl<'a> GithubSession<'a> {
    pub fn new(pool: &'a SqlitePool, client: &'a Client, account_id: i64) -> Self {
        Self {
            session: Session::new(pool, client, account_id),
            client,
        }
    }

    #[cfg(test)]
    pub fn with_client_id(
        pool: &'a SqlitePool,
        client: &'a Client,
        account_id: i64,
        client_id: &str,
    ) -> Self {
        Self {
            session: Session::with_client_id(pool, client, account_id, client_id),
            client,
        }
    }

    /// The user's pull requests, renewing the token if GitHub says it expired.
    /// Issues assigned to the user, renewing the credential the same way.
    pub async fn assigned_issues(&self, limit: u8) -> Result<Vec<github::Issue>, github::Error> {
        let token = self
            .session
            .token()
            .await
            .map_err(|_| github::Error::NotConnected)?;

        self.session
            .renewing(token, |token| async move {
                self.client.assigned_issues(&token, limit).await
            })
            .await
    }

    /// The open issues assigned to somebody else, renewing the credential the
    /// same way.
    pub async fn assigned_issues_to(
        &self,
        login: &str,
        limit: u8,
    ) -> Result<Vec<github::Issue>, github::Error> {
        let token = self
            .session
            .token()
            .await
            .map_err(|_| github::Error::NotConnected)?;

        self.session
            .renewing(token, |token| async move {
                self.client.assigned_issues_to(&token, login, limit).await
            })
            .await
    }

    /// The user's own pull requests merged on or after `since`.
    pub async fn merged_since(
        &self,
        since: chrono::NaiveDate,
        limit: u8,
    ) -> Result<Vec<PullRequest>, github::Error> {
        let token = self
            .session
            .token()
            .await
            .map_err(|_| github::Error::NotConnected)?;

        self.session
            .renewing(token, |token| async move {
                self.client.merged_since(&token, since, limit).await
            })
            .await
    }

    pub async fn pull_requests(
        &self,
        involvement: github::Involvement,
        state: State,
        limit: u8,
    ) -> Result<Vec<PullRequest>, github::Error> {
        // Any failure to produce a credential — no such account, or a database
        // that will not answer — reads to the user as "GitHub is not
        // connected", which is the sentence that tells them what to do.
        let token = self
            .session
            .token()
            .await
            .map_err(|_| github::Error::NotConnected)?;

        // Renewing is the session's policy, not GitHub's; what is left here is
        // the read.
        self.session
            .renewing(token, |token| async move {
                self.client
                    .pull_requests(&token, involvement, state, limit)
                    .await
            })
            .await
    }

    /// What is holding up the user's own open pull requests, renewing the
    /// credential the same way.
    pub async fn blockers(&self, limit: u8) -> Result<Vec<github::Blockers>, github::Error> {
        let token = self
            .session
            .token()
            .await
            .map_err(|_| github::Error::NotConnected)?;

        self.session
            .renewing(token, |token| async move {
                self.client.blockers(&token, limit).await
            })
            .await
    }

    /// The open pull requests in one repository or by one person, renewing the
    /// credential the same way.
    pub async fn team_pulls(
        &self,
        scope: github::TeamScope<'_>,
        kind: github::TeamKind<'_>,
        limit: u8,
    ) -> Result<Vec<github::TeamPull>, github::Error> {
        let token = self
            .session
            .token()
            .await
            .map_err(|_| github::Error::NotConnected)?;

        self.session
            .renewing(token, |token| async move {
                self.client.team_pulls(&token, scope, kind, limit).await
            })
            .await
    }

    /// A person's public profile name, renewing the credential the same way.
    pub async fn profile_name(&self, login: &str) -> Result<Option<String>, github::Error> {
        let token = self
            .session
            .token()
            .await
            .map_err(|_| github::Error::NotConnected)?;

        self.session
            .renewing(token, |token| async move {
                self.client.profile_name(&token, login).await
            })
            .await
    }

    /// Who reviewed one pull request, renewing the credential the same way.
    pub async fn reviewers(
        &self,
        repository: &str,
        number: i64,
    ) -> Result<Vec<String>, github::Error> {
        let token = self
            .session
            .token()
            .await
            .map_err(|_| github::Error::NotConnected)?;

        self.session
            .renewing(token, |token| async move {
                self.client.reviewers(&token, repository, number).await
            })
            .await
    }

    /// The account's own handle, lower-case, read without recording anything.
    pub async fn login(&self) -> Result<String, github::Error> {
        let token = self
            .session
            .token()
            .await
            .map_err(|_| github::Error::NotConnected)?;

        self.session
            .renewing(
                token,
                |token| async move { self.client.viewer(&token).await },
            )
            .await
            .map(|login| login.to_lowercase())
    }

    /// Who this account belongs to, recorded so the settings screen can say.
    pub async fn name_account(&self) -> Result<String, github::Error> {
        let token = self
            .session
            .token()
            .await
            .map_err(|_| github::Error::NotConnected)?;
        let login = self.client.viewer(&token).await?;
        self.session.name_once(&login).await?;

        Ok(login)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_support::migrated_pool;
    use crate::integrations::{NewAccount, OAUTH};
    use crate::llama::test_support::serve;

    const SEARCH_RESULTS: &str = r#"{
        "total_count": 1,
        "items": [{
            "number": 12,
            "title": "Add the daemon",
            "repository_url": "https://api.github.com/repos/scottmallinson/chief.ai",
            "state": "open",
            "draft": false,
            "html_url": "https://github.com/scottmallinson/chief.ai/pull/12",
            "updated_at": "2026-08-19T14:00:00Z"
        }]
    }"#;

    const EXPIRED: &str = r#"{"message":"Bad credentials"}"#;
    const RENEWED: &str =
        r#"{"access_token":"gho_new","refresh_token":"ghr_new","token_type":"bearer"}"#;

    /// A pool with one connected GitHub account, and that account's id.
    async fn connected(refresh_token: Option<&str>) -> (SqlitePool, i64) {
        let pool = migrated_pool().await;
        let account = integrations::save(
            &pool,
            NewAccount {
                service: integrations::GITHUB,
                account_key: "octocat",
                identity: Some("octocat"),
                credential_kind: OAUTH,
                access_token: "gho_old",
                refresh_token,
                expires_at: None,
                scopes: None,
                client_id: None,
                client_secret: None,
            },
        )
        .await
        .expect("should store credentials");

        (pool, account.id)
    }

    #[tokio::test]
    async fn reads_without_renewing_when_the_token_still_works() {
        let (host, server) = serve(vec![("HTTP/1.1 200 OK", SEARCH_RESULTS)]);
        let (pool, account_id) = connected(Some("ghr_old")).await;
        let client = Client::against(&host).expect("should build a client");

        let prs = GithubSession::with_client_id(&pool, &client, account_id, "Iv1.clientid")
            .pull_requests(github::Involvement::Authored, State::Open, 25)
            .await
            .expect("the stub should answer");

        assert_eq!(prs.len(), 1);
        assert_eq!(
            server.await.expect("the stub should finish").len(),
            1,
            "no renewal should have been attempted"
        );
    }

    #[tokio::test]
    async fn renews_an_expired_token_and_retries() {
        let (host, server) = serve(vec![
            ("HTTP/1.1 401 Unauthorized", EXPIRED),
            ("HTTP/1.1 200 OK", RENEWED),
            ("HTTP/1.1 200 OK", SEARCH_RESULTS),
        ]);
        let (pool, account_id) = connected(Some("ghr_old")).await;
        let client = Client::against(&host).expect("should build a client");

        let prs = GithubSession::with_client_id(&pool, &client, account_id, "Iv1.clientid")
            .pull_requests(github::Involvement::Authored, State::Open, 25)
            .await
            .expect("the read should succeed after renewing");

        assert_eq!(prs.len(), 1);

        let requests = server.await.expect("the stub should finish");
        assert_eq!(requests.len(), 3, "expected read, renew, read");

        let (_, renewal) = crate::llama::test_support::split(&requests[1]);
        assert!(
            renewal.contains("grant_type=refresh_token"),
            "got {renewal}"
        );
        assert!(
            !renewal.contains("client_secret"),
            "a device-flow refresh needs no secret: {renewal}"
        );
        assert!(
            requests[2]
                .to_lowercase()
                .contains("authorization: bearer gho_new"),
            "the retry should use the renewed token"
        );
    }

    #[tokio::test]
    async fn stores_the_renewed_credentials_against_that_account() {
        let (host, server) = serve(vec![
            ("HTTP/1.1 401 Unauthorized", EXPIRED),
            ("HTTP/1.1 200 OK", RENEWED),
            ("HTTP/1.1 200 OK", SEARCH_RESULTS),
        ]);
        let (pool, account_id) = connected(Some("ghr_old")).await;
        let client = Client::against(&host).expect("should build a client");

        GithubSession::with_client_id(&pool, &client, account_id, "Iv1.clientid")
            .pull_requests(github::Involvement::Authored, State::Open, 25)
            .await
            .expect("the read should succeed after renewing");

        let stored = integrations::credentials(&pool, account_id)
            .await
            .expect("should read")
            .expect("should be connected");

        assert_eq!(stored.access_token, "gho_new");
        assert_eq!(stored.refresh_token.as_deref(), Some("ghr_new"));

        server.await.expect("the stub should finish");
    }

    #[tokio::test]
    async fn asks_the_user_to_reconnect_when_there_is_nothing_to_renew_with() {
        let (host, server) = serve(vec![("HTTP/1.1 401 Unauthorized", EXPIRED)]);
        let (pool, account_id) = connected(None).await;
        let client = Client::against(&host).expect("should build a client");

        let error = GithubSession::with_client_id(&pool, &client, account_id, "Iv1.clientid")
            .pull_requests(github::Involvement::Authored, State::Open, 25)
            .await
            .expect_err("without a refresh token there is no way back");

        assert!(
            matches!(error, github::Error::TokenRejected),
            "got {error:?}"
        );
        assert_eq!(server.await.expect("the stub should finish").len(), 1);
    }

    #[tokio::test]
    async fn says_when_the_account_is_not_connected() {
        let pool = migrated_pool().await;
        let client = Client::against("http://127.0.0.1:1").expect("should build a client");

        let error = GithubSession::with_client_id(&pool, &client, 404, "Iv1.clientid")
            .pull_requests(github::Involvement::Authored, State::Open, 25)
            .await
            .expect_err("there is nothing to read with");

        assert!(
            matches!(error, github::Error::NotConnected),
            "got {error:?}"
        );
    }

    /// A provider that renews without issuing a new refresh token, which OAuth
    /// allows and GitHub never does — so only a fake can stand in for it.
    struct Reuser;

    #[derive(Debug, thiserror::Error)]
    #[error("{0}")]
    struct ReuserError(String);

    impl From<crate::db::Error> for ReuserError {
        fn from(error: crate::db::Error) -> Self {
            Self(error.to_string())
        }
    }

    impl Provider for Reuser {
        const SERVICE: &'static str = "reuser";

        type Error = ReuserError;

        fn endpoints(&self) -> crate::oauth::Endpoints {
            crate::oauth::Endpoints {
                authorize: "https://example.invalid/authorize",
                token: "https://example.invalid/token",
                device_code: None,
            }
        }

        fn client_id(&self) -> Result<String, ReuserError> {
            Ok("reuser-client".to_string())
        }

        fn environment_client_id(&self) -> Option<String> {
            None
        }

        fn scopes(&self) -> &'static [&'static str] {
            &[]
        }

        async fn refresh(&self, _: &str, _: &str) -> Result<crate::oauth::Tokens, ReuserError> {
            Ok(crate::oauth::Tokens {
                access_token: "fresh".to_string(),
                refresh_token: None,
                expires_in: None,
            })
        }

        /// The whole point of the trait method: what a refusal looks like is
        /// the provider's to say, and this one does not speak HTTP.
        fn is_token_rejected(error: &ReuserError) -> bool {
            error.0 == "rejected"
        }
    }

    #[tokio::test]
    async fn renews_for_any_provider_that_says_its_credential_was_refused() {
        // The policy lives in the shared layer and reads the provider's own
        // account of a refusal, so a provider that never sees an HTTP status
        // gets the renewal and the retry without writing either.
        let (pool, account_id) = connected(Some("ghr_old")).await;
        let session = Session::with_client_id(&pool, &Reuser, account_id, "reuser-client");
        let reads = std::cell::Cell::new(0);

        let answer = session
            .renewing("gho_old".to_string(), |token| {
                reads.set(reads.get() + 1);

                async move {
                    if token == "gho_old" {
                        Err(ReuserError("rejected".to_string()))
                    } else {
                        Ok(token)
                    }
                }
            })
            .await
            .expect("the retry should have succeeded");

        assert_eq!(answer, "fresh", "the retry should use the renewed token");
        assert_eq!(reads.get(), 2, "once refused, once renewed, and no more");
    }

    #[tokio::test]
    async fn keeps_a_refresh_token_the_provider_did_not_replace() {
        let (pool, account_id) = connected(Some("ghr_old")).await;

        Session::with_client_id(&pool, &Reuser, account_id, "reuser-client")
            .renew("gho_old")
            .await
            .expect("the renewal should succeed");

        let stored = integrations::credentials(&pool, account_id)
            .await
            .expect("should read")
            .expect("should be connected");

        assert_eq!(stored.access_token, "fresh");
        assert_eq!(
            stored.refresh_token.as_deref(),
            Some("ghr_old"),
            "a provider that reuses its refresh token must not lose it"
        );
    }

    /// A provider whose refresh tokens work once, as GitHub's and Atlassian's
    /// do. `slow` is the client id whose renewals never come back.
    struct SingleUse {
        /// Every refresh token it was sent.
        spent: Mutex<Vec<String>>,
    }

    impl SingleUse {
        fn new() -> Self {
            Self {
                spent: Mutex::new(Vec::new()),
            }
        }

        fn spent(&self) -> Vec<String> {
            self.spent.lock().expect("not poisoned").clone()
        }
    }

    impl Provider for SingleUse {
        const SERVICE: &'static str = "single-use";

        type Error = ReuserError;

        fn endpoints(&self) -> crate::oauth::Endpoints {
            Reuser.endpoints()
        }

        fn client_id(&self) -> Result<String, ReuserError> {
            Reuser.client_id()
        }

        fn environment_client_id(&self) -> Option<String> {
            None
        }

        fn scopes(&self) -> &'static [&'static str] {
            &[]
        }

        async fn refresh(
            &self,
            client_id: &str,
            refresh_token: &str,
        ) -> Result<crate::oauth::Tokens, ReuserError> {
            if client_id == "slow" {
                std::future::pending::<()>().await;
            }

            let used = {
                let mut spent = self.spent.lock().expect("not poisoned");
                let used = spent.iter().any(|one| one == refresh_token);
                spent.push(refresh_token.to_string());
                used
            };

            // The reply takes a moment, which is when the other read arrives.
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;

            if used {
                return Err(ReuserError("that refresh token was used".to_string()));
            }

            Ok(crate::oauth::Tokens {
                access_token: "fresh".to_string(),
                refresh_token: Some("ghr_new".to_string()),
                expires_in: None,
            })
        }

        fn is_token_rejected(error: &ReuserError) -> bool {
            Reuser::is_token_rejected(error)
        }
    }

    /// A read that only the renewed token is good for.
    async fn read_with(token: String) -> Result<String, ReuserError> {
        if token == "fresh" {
            Ok(token)
        } else {
            Err(ReuserError("rejected".to_string()))
        }
    }

    #[tokio::test]
    async fn two_reads_refused_at_once_renew_the_account_once() {
        let (pool, account_id) = connected(Some("ghr_old")).await;
        let provider = SingleUse::new();
        // Two sessions, because each read makes its own.
        let question = Session::with_client_id(&pool, &provider, account_id, "client");
        let background = Session::with_client_id(&pool, &provider, account_id, "client");

        let (first, second) = tokio::join!(
            question.renewing("gho_old".to_string(), read_with),
            background.renewing("gho_old".to_string(), read_with),
        );

        assert_eq!(first.expect("the first read should succeed"), "fresh");
        assert_eq!(second.expect("the second read should succeed"), "fresh");
        assert_eq!(provider.spent(), ["ghr_old"], "one renewal for both");
    }

    #[tokio::test]
    async fn a_renewal_that_never_answers_holds_up_no_other_account() {
        let (pool, stuck_id) = connected(Some("ghr_old")).await;
        let other = integrations::save(
            &pool,
            NewAccount {
                service: integrations::GITHUB,
                account_key: "hubot",
                identity: None,
                credential_kind: OAUTH,
                access_token: "gho_old",
                refresh_token: Some("ghr_other"),
                expires_at: None,
                scopes: None,
                client_id: None,
                client_secret: None,
            },
        )
        .await
        .expect("should store credentials");
        let provider = SingleUse::new();
        let stuck = Session::with_client_id(&pool, &provider, stuck_id, "slow");
        let working = Session::with_client_id(&pool, &provider, other.id, "client");

        let answer = tokio::select! {
            // In order, so the stuck renewal is under way before the other starts.
            biased;
            _ = stuck.renewing("gho_old".to_string(), read_with) => {
                panic!("that renewal never answers")
            }
            answer = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                working.renewing("gho_old".to_string(), read_with),
            ) => answer,
        };

        assert_eq!(
            answer
                .expect("the other account should not wait")
                .expect("the other account should renew"),
            "fresh"
        );
    }
}
