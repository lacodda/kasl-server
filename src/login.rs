//! The login endpoints and the extractor that guards everything behind them.
//!
//! Only the browser goes through here. kasl agents keep presenting their bearer
//! token to the ingest routes and are unaffected by any of this - a working
//! agent must keep working across a server upgrade (ADR 0004).

use axum::{
    Json,
    extract::{FromRequestParts, State},
    http::{StatusCode, header, request::Parts},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    admin::Reader,
    app::AppState,
    audit,
    error::ApiError,
    guesses::{self, Verdict},
    model::UserRole,
    session::{self, SESSION_COOKIE},
};

#[derive(Debug, Deserialize)]
pub struct Credentials {
    pub email: String,
    pub password: String,
}

/// Who the caller is, as the UI needs to know it.
#[derive(Debug, Serialize)]
pub struct Identity {
    pub id: Uuid,
    pub email: String,
    pub display_name: String,
    pub role: UserRole,
    /// Whether they may read and write other people's money (ADR 0033).
    pub finance: bool,
    /// Whether they may give that to somebody now: they hold it, or they
    /// administer an installation where nobody active does.
    pub may_give_finance: bool,
    /// Whether days are kept of them, or could be: a machine reports for them
    /// or did, or their history was imported. Whoever only runs the server has
    /// none, and a page of their own hours to open on would always be empty.
    pub has_days: bool,
}

/// An authenticated person, taken as a handler argument.
///
/// A route that omits it has no user to act for, which makes forgetting the
/// check a compile error rather than a security hole.
#[derive(Debug, Clone)]
pub struct CurrentUser {
    pub session_id: Uuid,
    /// What the browser presented, to hand it back with a longer life.
    token: Token,
    pub user_id: Uuid,
    pub role: UserRole,
    /// The finance privilege, which no role implies (ADR 0033).
    pub finance: bool,
    /// Carried so an audit entry can name who acted without a second query on
    /// every recorded action, and stay readable after a rename.
    pub email: String,
}

/// A session's token, which no log line has any business printing.
#[derive(Clone)]
struct Token(String);

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Token(..)")
    }
}

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        let own = state.cookie.get(&state.pool).await?;
        let mut tokens = session_cookies(parts, own).into_iter().peekable();
        if tokens.peek().is_none() {
            return Err(ApiError::new(StatusCode::UNAUTHORIZED, "not signed in"));
        }
        // More than one is another installation's on the same machine, and which
        // is whose is a question the sessions here answer.
        let mut found = None;
        for token in tokens {
            if let Some(user) = session::authenticate(&state.pool, &token).await? {
                found = Some((user, Token(token)));
                break;
            }
        }
        let (user, token) = found.ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "the session has expired or been ended"))?;

        Ok(Self {
            session_id: user.session_id,
            token,
            user_id: user.user_id,
            role: user.role,
            finance: user.finance,
            email: user.email,
        })
    }
}

impl CurrentUser {
    /// Somebody for a test that asks only what they may do.
    #[cfg(test)]
    pub fn stand_in(role: UserRole, finance: bool) -> Self {
        Self {
            session_id: Uuid::nil(),
            token: Token("a secret".to_string()),
            user_id: Uuid::nil(),
            role,
            finance,
            email: "someone@example.test".to_string(),
        }
    }

    /// The reader this person is, for the reads scoped by who sees whom.
    pub fn reader(&self) -> Reader {
        Reader {
            user_id: self.user_id,
            role: self.role,
        }
    }

    /// Refuses anyone who is not an administrator.
    ///
    /// Roles get their own milestone; this is the one check that cannot wait,
    /// because the account-management routes arrive with it.
    pub fn require_admin(&self) -> Result<(), ApiError> {
        if self.role == UserRole::Admin {
            return Ok(());
        }
        // Deliberately not "you are not an admin": whether a route exists is
        // not something a signed-in employee needs confirmed.
        Err(ApiError::new(StatusCode::FORBIDDEN, "not allowed"))
    }

    /// Refuses anyone who does not hold the finance privilege.
    ///
    /// Asked by every route that reads or writes somebody else's money, and
    /// by the pay periods. Not by the role: running the installation and
    /// reading everybody's pay are different duties, and an administrator
    /// holds the second only when it was given to them (ADR 0033).
    pub fn require_finance(&self) -> Result<(), ApiError> {
        if self.finance {
            return Ok(());
        }
        // The same words as every other refusal: an administrator is told no
        // more about a money route than an employee is.
        Err(ApiError::new(StatusCode::FORBIDDEN, "not allowed"))
    }
}

/// How many cookies of ours are looked at: each is a question to the database,
/// and a header is a stranger's to write.
const COOKIES_READ: usize = 8;

/// Reads our cookies out of the `Cookie` header, this installation's `own`
/// first.
///
/// The others are read too. One without an installation in its name is from
/// before 0.39, or typed by hand; one with another's is a neighbour's on the
/// same machine - or this one's, from before its data moved to a new server.
fn session_cookies(parts: &Parts, own: &str) -> Vec<String> {
    let Some(header) = parts.headers.get(header::COOKIE).and_then(|header| header.to_str().ok()) else {
        return Vec::new();
    };
    let mut ours: Vec<(bool, String)> = header
        .split(';')
        .filter_map(|pair| {
            let (name, value) = pair.split_once('=')?;
            let name = name.trim();
            let rest = name.strip_prefix(SESSION_COOKIE)?;
            (rest.is_empty() || rest.starts_with('_')).then(|| (name == own, value.trim().to_string()))
        })
        .collect();
    // Before the cut, or a neighbourhood of nine would sign somebody out.
    ours.sort_by_key(|(own, _)| !own);
    ours.truncate(COOKIES_READ);
    ours.into_iter().map(|(_, token)| token).collect()
}

/// Signs in, or refuses without saying which half was wrong.
pub async fn login(State(state): State<AppState>, Json(credentials): Json<Credentials>) -> Result<Response, ApiError> {
    // Before anything is looked up, and for an address nobody has as for one
    // somebody does: that attempts have run out must not say it exists.
    let verdict = state.guesses.attempt(&credentials.email);
    if let Verdict::Wait(seconds) = verdict {
        return Err(ApiError::wait(seconds, "too many attempts to sign in to this account"));
    }
    let row: Option<(Uuid, Option<String>)> = sqlx::query_as("SELECT id, password_hash FROM users WHERE lower(email) = lower($1) AND active")
        .bind(&credentials.email)
        .fetch_optional(&state.pool)
        .await?;

    // An unknown email, a deactivated account and a wrong password are one
    // answer. Distinguishing them would turn the login form into a way to
    // enumerate who works here.
    let refused = || ApiError::new(StatusCode::UNAUTHORIZED, "wrong email or password");

    let Some((user_id, Some(hash))) = row else {
        // An account with no password set cannot be logged into - and the work
        // to verify a password is done anyway, so that "no such user" and
        // "wrong password" do not differ by a measurable pause.
        guesses::verify(credentials.password, DUMMY_HASH.to_string()).await?;
        record_failure(&state.pool, &credentials.email, verdict).await;
        return Err(refused());
    };

    if !guesses::verify(credentials.password, hash).await? {
        record_failure(&state.pool, &credentials.email, verdict).await;
        return Err(refused());
    }
    state.guesses.forget(&credentials.email);

    let cookie = state.cookie.get(&state.pool).await?;
    let issued = session::issue(&state.pool, user_id).await?;
    tracing::info!(%user_id, "signed in");
    audit::Entry::new(audit::action::LOGIN_SUCCEEDED)
        .by(user_id)
        .by_email(&credentials.email)
        .on(user_id)
        .record(&state.pool)
        .await;

    Ok((
        StatusCode::OK,
        [(header::SET_COOKIE, cookie_for(cookie, &issued.token, state.secure_cookies))],
        Json(serde_json::json!({"status": "ok"})),
    )
        .into_response())
}

/// Signs out of this session only.
pub async fn logout(State(state): State<AppState>, user: CurrentUser) -> Result<Response, ApiError> {
    session::revoke(&state.pool, user.session_id).await?;
    let cookie = state.cookie.get(&state.pool).await?;
    Ok((
        StatusCode::OK,
        [(header::SET_COOKIE, expired_cookie(cookie, state.secure_cookies))],
        Json(serde_json::json!({"status": "ok"})),
    )
        .into_response())
}

/// Signs out everywhere - the answer to a laptop left on a train.
pub async fn logout_everywhere(State(state): State<AppState>, user: CurrentUser) -> Result<Response, ApiError> {
    let ended = session::revoke_all(&state.pool, user.user_id).await?;
    tracing::info!(user_id = %user.user_id, ended, "ended every session");
    audit::Entry::new(audit::action::SESSIONS_ENDED)
        .by(user.user_id)
        .by_email(&user.email)
        .on(user.user_id)
        .with(serde_json::json!({"ended": ended}))
        .record(&state.pool)
        .await;
    let cookie = state.cookie.get(&state.pool).await?;
    Ok((
        StatusCode::OK,
        [(header::SET_COOKIE, expired_cookie(cookie, state.secure_cookies))],
        Json(serde_json::json!({"status": "ok", "ended": ended})),
    )
        .into_response())
}

/// Who am I - what the SPA calls on load to decide whether to show the login.
///
/// Answered with the cookie again, its fortnight begun anew. The session is
/// pushed out by every request, and a browser that was given the cookie once
/// would drop it a fortnight after the sign-in all the same.
pub async fn me(State(state): State<AppState>, user: CurrentUser) -> Result<impl IntoResponse, ApiError> {
    let (display_name, has_days): (String, bool) = sqlx::query_as(
        "SELECT display_name,
                EXISTS (SELECT 1 FROM agents WHERE user_id = users.id AND revoked_at IS NULL)
                OR EXISTS (SELECT 1 FROM workdays WHERE user_id = users.id)
         FROM users WHERE id = $1",
    )
    .bind(user.user_id)
    .fetch_one(&state.pool)
    .await?;

    let cookie = state.cookie.get(&state.pool).await?;
    let renewed = [(header::SET_COOKIE, cookie_for(cookie, &user.token.0, state.secure_cookies))];
    let identity = Identity {
        id: user.user_id,
        email: user.email.clone(),
        display_name,
        role: user.role,
        finance: user.finance,
        may_give_finance: crate::pay::access::may_give(&state.pool, &user).await?,
        has_days,
    };
    Ok((renewed, Json(identity)))
}

/// Records a refused sign-in.
///
/// The attempted address is kept because a run of failures against one account
/// is the thing worth seeing; the password never is, not even its length. The
/// one after which attempts begin to wait is followed by an entry saying so:
/// the refusals themselves are not recorded, or the log would be as long as
/// the guesser is patient.
async fn record_failure(pool: &sqlx::PgPool, attempted_email: &str, verdict: Verdict) {
    audit::Entry::new(audit::action::LOGIN_FAILED).by_email(attempted_email).record(pool).await;
    if verdict == Verdict::LastFree {
        tracing::warn!("ten wrong passwords in a row for one address; its attempts now wait");
        audit::Entry::new(audit::action::LOGIN_SLOWED).by_email(attempted_email).record(pool).await;
    }
}

/// Builds the session cookie.
///
/// `HttpOnly` so no script can read the token even if one is injected;
/// `SameSite=Strict` because every caller is our own page on our own origin,
/// which also makes CSRF tokens unnecessary; `Secure` unless the operator is on
/// plain HTTP, where an unconditional flag would silently break every login.
fn cookie_for(name: &str, token: &str, secure: bool) -> String {
    let max_age = session::SESSION_LIFETIME_DAYS * 24 * 60 * 60;
    let secure = if secure { "; Secure" } else { "" };
    format!("{name}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}{secure}")
}

/// The same cookie, already expired: what tells the browser to forget it.
fn expired_cookie(name: &str, secure: bool) -> String {
    let secure = if secure { "; Secure" } else { "" };
    format!("{name}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0{secure}")
}

/// A real Argon2 hash of a value nobody knows, verified against when the email
/// is unknown so that the refusal costs the same either way.
const DUMMY_HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHR2YWx1ZQ$K7gNU3sdo+OL0wNhqoVWhr3g6s1xYv72ol/pe/Unols";

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::{HeaderValue, Request, header::COOKIE};

    fn parts_with(cookie: &str) -> Parts {
        let mut request = Request::new(());
        request.headers_mut().insert(COOKIE, HeaderValue::from_str(cookie).unwrap());
        request.into_parts().0
    }

    #[test]
    fn finds_our_cookie_among_the_others() {
        for header in ["kasl_session_1f0c9a3e=abc", "theme=dark; kasl_session=abc; lang=en", "kasl_session=abc "] {
            assert_eq!(
                session_cookies(&parts_with(header), "kasl_session_1f0c9a3e"),
                ["abc"],
                "a browser sends everything it has for the host: {header}"
            );
        }
    }

    #[test]
    fn a_neighbours_cookie_is_read_too_and_our_own_first() {
        let own = "kasl_session_77aa77aa";
        let all = parts_with("kasl_session=old; kasl_session_1f0c9a3e=there; kasl_session_77aa77aa=here");
        assert_eq!(session_cookies(&all, own), ["here", "old", "there"]);

        let many = (0..50)
            .map(|index| format!("kasl_session_{index}=t{index}"))
            .chain([format!("{own}=here")])
            .collect::<Vec<_>>()
            .join("; ");
        let read = session_cookies(&parts_with(&many), own);
        assert_eq!(read.len(), COOKIES_READ, "a header is not a way to ask the database fifty questions");
        assert_eq!(read[0], "here");
    }

    #[test]
    fn ignores_cookies_that_are_not_ours() {
        for header in ["theme=dark", "kasl_sessions=abc", "my_kasl_session=abc", "kasl_session"] {
            assert!(session_cookies(&parts_with(header), "kasl_session_1f0c9a3e").is_empty(), "{header}");
        }
    }

    #[test]
    fn the_cookie_cannot_be_read_by_script_or_sent_across_sites() {
        let cookie = cookie_for("kasl_session_1f0c9a3e", "token-value", true);
        assert!(cookie.contains("HttpOnly"), "a readable token is a stealable token: {cookie}");
        assert!(cookie.contains("SameSite=Strict"), "{cookie}");
        assert!(cookie.contains("Secure"), "{cookie}");
        assert!(cookie.contains("Max-Age=1209600"), "fourteen days in seconds: {cookie}");
    }

    #[test]
    fn plain_http_gets_a_cookie_without_secure() {
        // A Secure cookie on http:// is silently dropped by the browser, which
        // looks exactly like "login does nothing".
        let cookie = cookie_for("kasl_session_1f0c9a3e", "token-value", false);
        assert!(!cookie.contains("Secure"), "{cookie}");
        assert!(cookie.contains("HttpOnly"), "the rest of the protection stays: {cookie}");
    }

    #[test]
    fn logging_out_clears_the_cookie() {
        let cookie = expired_cookie("kasl_session_1f0c9a3e", true);
        assert!(cookie.contains("Max-Age=0"), "{cookie}");
        assert!(cookie.starts_with("kasl_session_1f0c9a3e=;"), "with no value left behind: {cookie}");
    }

    #[test]
    fn the_dummy_hash_is_a_real_hash_that_matches_nothing() {
        // If this stopped parsing, the unknown-email path would return early
        // from a parse error instead of doing the work it exists to do.
        assert!(!crate::session::verify_password("", DUMMY_HASH));
        assert!(!crate::session::verify_password("password", DUMMY_HASH));
    }

    #[test]
    fn a_person_printed_to_a_log_keeps_their_token() {
        let printed = format!("{:?}", CurrentUser::stand_in(UserRole::Employee, false));
        assert!(!printed.contains("a secret"), "{printed}");
    }

    #[test]
    fn only_the_privilege_passes_the_finance_check() {
        // Every role with it passes, and none without it - the administrator
        // above all, whose role used to be the whole of the check.
        for role in [UserRole::Admin, UserRole::Manager, UserRole::Employee] {
            assert!(CurrentUser::stand_in(role, true).require_finance().is_ok(), "{role:?} holding the privilege");
            let refused = CurrentUser::stand_in(role, false).require_finance().unwrap_err();
            assert_eq!(refused.to_string(), "not allowed", "{role:?} without it");
        }
    }

    #[test]
    fn only_an_admin_passes_the_admin_check() {
        // The finance privilege gives nothing here: money is not the
        // installation.
        let user = |role| CurrentUser::stand_in(role, true);
        assert!(user(UserRole::Admin).require_admin().is_ok());
        assert!(user(UserRole::Manager).require_admin().is_err());
        assert!(user(UserRole::Employee).require_admin().is_err());
        assert_eq!(
            user(UserRole::Employee).require_admin().unwrap_err().to_string(),
            "not allowed",
            "the refusal must not confirm what the route is"
        );
    }
}
