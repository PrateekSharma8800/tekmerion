//! Accounts and sign-in. A report belongs to one user, and nobody else can
//! tell that it exists.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use axum::extract::{RawPathParams, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tekmerion_core::Problem;
use tokio::sync::Semaphore;

use crate::store::{Error, Store, erase};
use crate::{AppState, Body, Result, run};

const COOKIE: &str = "tekmerion_session";
const SESSION_SECONDS: i64 = 30 * 24 * 60 * 60;
/// How soon after signing in someone without a password can delete the account
/// or set a password.
const JUST_NOW: i64 = 10 * 60;
const MAX_EMAIL: usize = 254;
const MIN_PASSWORD: usize = 10;
const MAX_PASSWORD: usize = 200;

/// Wrong passwords for one email before it has to wait.
const MAX_TRIES: u32 = 10;
const TRY_AGAIN_AFTER: Duration = Duration::from_secs(15 * 60);
/// New accounts in an hour, for everyone together. The website passes requests
/// on, so we can't tell one visitor from another here.
const MAX_NEW: u32 = 60;
const NEW_AGAIN_AFTER: Duration = Duration::from_secs(60 * 60);
/// One hash takes 19 MB, so only a few run at once.
const HASHES_AT_ONCE: usize = 4;
/// How long a link for a forgotten password works, and how many of them one
/// user gets in that time, so nobody can fill a stranger's mailbox.
const RESET_SECONDS: i64 = 60 * 60;
const MAX_RESETS: i64 = 3;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct User {
    #[serde(skip)]
    pub id: String,
    pub email: String,
}

impl Store {
    pub fn sign_up(&self, email: &str, password: &str) -> Result<User> {
        let email = tidy_email(email)?;
        let hash = new_hash(password)?;
        self.write(|tx| {
            let (taken, new): (bool, u32) = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM users WHERE email = ?1),
                    (SELECT count(*) FROM users
                     WHERE unixepoch(created_at) > unixepoch() - ?2)",
                params![email, NEW_AGAIN_AFTER.as_secs() as i64],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            if new >= MAX_NEW {
                return Err(Error::TooManyAccounts);
            }
            if taken {
                let why = "there is already an account with this email".to_string();
                return Err(Problem::Invalid(why).into());
            }
            let id = uuid::Uuid::new_v4().to_string();
            tx.execute(
                "INSERT INTO users (id, email, password, created_at)
                 VALUES (?1, ?2, ?3, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))",
                params![id, email, hash],
            )?;
            Ok(User { id, email })
        })
    }

    /// `None` if the email or the password is wrong, without saying which.
    pub fn check_password(&self, email: &str, password: &str) -> Result<Option<User>> {
        // As slow for an unknown email as for a known one, so the time it takes
        // doesn't show who has an account.
        static NOBODY: LazyLock<Option<String>> = LazyLock::new(|| hash(&secret_key().ok()?).ok());

        let email = email.trim().to_lowercase();
        let found: Option<(String, String)> = self
            .db()
            .query_row(
                "SELECT id, password FROM users WHERE email = ?1",
                [&email],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        // Someone who only signs in with Google has no password.
        let found = found.filter(|(_, hash)| !hash.is_empty());
        let saved = found.as_ref().map(|(_, hash)| hash).or(NOBODY.as_ref());
        let right = saved
            .and_then(|hash| PasswordHash::new(hash).ok())
            .is_some_and(|hash| {
                Argon2::default()
                    .verify_password(password.as_bytes(), &hash)
                    .is_ok()
            });
        Ok(found.filter(|_| right).map(|(id, _)| User { id, email }))
    }

    /// The user with this Google id, or a new one. `None` if someone has an
    /// account with this email and a password. We never checked that the email
    /// is theirs, so the two are not joined.
    pub fn google_user(&self, google: &str, email: &str) -> Result<Option<User>> {
        let email = tidy_email(email)?;
        self.write(|tx| {
            let known = tx
                .query_row(
                    "SELECT id, email FROM users WHERE google = ?1",
                    [google],
                    |r| {
                        Ok(User {
                            id: r.get(0)?,
                            email: r.get(1)?,
                        })
                    },
                )
                .optional()?;
            if known.is_some() {
                return Ok(known);
            }
            let (taken, new): (bool, u32) = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM users WHERE email = ?1),
                    (SELECT count(*) FROM users
                     WHERE unixepoch(created_at) > unixepoch() - ?2)",
                params![email, NEW_AGAIN_AFTER.as_secs() as i64],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            if taken {
                return Ok(None);
            }
            if new >= MAX_NEW {
                return Err(Error::TooManyAccounts);
            }
            let id = uuid::Uuid::new_v4().to_string();
            tx.execute(
                "INSERT INTO users (id, email, password, google, created_at)
                 VALUES (?1, ?2, '', ?3, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))",
                params![id, email, google],
            )?;
            Ok(Some(User { id, email }))
        })
    }

    pub fn has_password(&self, user: &User) -> Result<bool> {
        let sql = "SELECT password <> '' FROM users WHERE id = ?1";
        let has = self.db().query_row(sql, [&user.id], |r| r.get(0));
        Ok(has.optional()?.unwrap_or(false))
    }

    /// Makes sure that it is really them: by the password, or without one by
    /// having signed in just now.
    fn prove(&self, user: &User, password: &str, session: Option<&str>) -> Result<()> {
        if self.has_password(user)? {
            let right = self.check_password(&user.email, password)?;
            return right.map(|_| ()).ok_or(Error::WrongPassword);
        }
        let now: bool = self.db().query_row(
            "SELECT EXISTS (SELECT 1 FROM sessions WHERE secret = ?1 AND user_id = ?2
                AND expires_at > unixepoch() + ?3)",
            params![
                hex(&Sha256::digest(session.unwrap_or_default())),
                user.id,
                SESSION_SECONDS - JUST_NOW
            ],
            |r| r.get(0),
        )?;
        now.then_some(()).ok_or(Error::SignInAgain)
    }

    /// Returns the secret for the cookie. Only its hash is saved, so the file
    /// alone doesn't let anyone in.
    pub fn start_session(&self, user: &User) -> Result<String> {
        let secret = secret_key()?;
        self.write(|tx| {
            tx.execute("DELETE FROM sessions WHERE expires_at <= unixepoch()", [])?;
            tx.execute(
                "INSERT INTO sessions (secret, user_id, expires_at)
                 VALUES (?1, ?2, unixepoch() + ?3)",
                params![hex(&Sha256::digest(&secret)), user.id, SESSION_SECONDS],
            )?;
            Ok(())
        })?;
        Ok(secret)
    }

    pub fn session_user(&self, secret: &str) -> Result<Option<User>> {
        let user = self
            .db()
            .query_row(
                "SELECT users.id, email FROM sessions JOIN users ON users.id = user_id
                 WHERE secret = ?1 AND expires_at > unixepoch()",
                [hex(&Sha256::digest(secret))],
                |r| {
                    Ok(User {
                        id: r.get(0)?,
                        email: r.get(1)?,
                    })
                },
            )
            .optional()?;
        Ok(user)
    }

    pub fn end_session(&self, secret: &str) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                "DELETE FROM sessions WHERE secret = ?1",
                [hex(&Sha256::digest(secret))],
            )?;
            Ok(())
        })
    }
}

impl Store {
    /// Takes away the account and everything that belongs to it: the reports,
    /// the questions and every session. Work that is still going stops at its
    /// next step, because it has nowhere to save.
    pub fn delete_account(&self, user: &User) -> Result<()> {
        self.write(|tx| {
            let reports: Vec<String> = tx
                .prepare("SELECT id FROM reports WHERE owner = ?1")?
                .query_map([&user.id], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for report in &reports {
                erase(tx, report)?;
            }
            tx.execute("DELETE FROM jobs WHERE owner = ?1", [&user.id])?;
            tx.execute("DELETE FROM sessions WHERE user_id = ?1", [&user.id])?;
            tx.execute("DELETE FROM resets WHERE user_id = ?1", [&user.id])?;
            tx.execute("DELETE FROM users WHERE id = ?1", [&user.id])?;
            Ok(())
        })?;
        self.empty_wal()
    }

    /// Ends every session, so someone who had the old password is out.
    pub fn change_password(&self, user: &User, new: &str) -> Result<()> {
        let hash = new_hash(new)?;
        self.write(|tx| set_password(tx, &user.id, &hash))
    }

    /// A key for the link in the email. `None` if nobody has this email, or if
    /// they asked too often.
    pub fn start_reset(&self, email: &str) -> Result<Option<(User, String)>> {
        let email = email.trim().to_lowercase();
        let secret = secret_key()?;
        self.write(|tx| {
            tx.execute(
                "DELETE FROM resets WHERE made_at <= unixepoch() - ?1",
                [RESET_SECONDS],
            )?;
            let id: Option<String> = tx
                .query_row("SELECT id FROM users WHERE email = ?1", [&email], |r| {
                    r.get(0)
                })
                .optional()?;
            let Some(id) = id else {
                return Ok(None);
            };
            let made = tx.execute(
                "INSERT INTO resets (secret, user_id, made_at)
                 SELECT ?1, ?2, unixepoch()
                 WHERE (SELECT count(*) FROM resets WHERE user_id = ?2) < ?3",
                params![hex(&Sha256::digest(&secret)), id, MAX_RESETS],
            )?;
            Ok((made == 1).then_some((User { id, email }, secret)))
        })
    }

    /// Sets a new password with the key from the email, and uses the key up.
    pub fn reset_password(&self, key: &str, new: &str) -> Result<User> {
        let key = hex(&Sha256::digest(key));
        // Looked up first, because a wrong key must not cost us a hash.
        reset_user(&self.db(), &key)?;
        let hash = new_hash(new)?;
        self.write(|tx| {
            let user = reset_user(tx, &key)?;
            set_password(tx, &user.id, &hash)?;
            Ok(user)
        })
    }
}

fn reset_user(db: &Connection, key: &str) -> Result<User> {
    db.query_row(
        "SELECT users.id, email FROM resets JOIN users ON users.id = user_id
         WHERE secret = ?1 AND made_at > unixepoch() - ?2",
        params![key, RESET_SECONDS],
        |r| {
            Ok(User {
                id: r.get(0)?,
                email: r.get(1)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| {
        let why = "this link is too old or was already used. Ask for a new one";
        Problem::Invalid(why.to_string()).into()
    })
}

fn set_password(tx: &Connection, user: &str, hash: &str) -> Result<()> {
    tx.execute(
        "UPDATE users SET password = ?2 WHERE id = ?1",
        params![user, hash],
    )?;
    tx.execute("DELETE FROM sessions WHERE user_id = ?1", [user])?;
    tx.execute("DELETE FROM resets WHERE user_id = ?1", [user])?;
    Ok(())
}

/// Too long to guess.
pub fn secret_key() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| Error::Database(e.to_string()))?;
    Ok(hex(&bytes))
}

fn tidy_email(email: &str) -> Result<String> {
    let email = email.trim().to_lowercase();
    let whole = email
        .split_once('@')
        .is_some_and(|(name, place)| !name.is_empty() && !place.is_empty() && !place.contains('@'));
    if !whole || email.chars().count() > MAX_EMAIL || email.contains(char::is_whitespace) {
        return Err(Problem::Invalid("that is not an email address".to_string()).into());
    }
    Ok(email)
}

fn new_hash(password: &str) -> Result<String> {
    right_length(password)?;
    hash(password)
}

fn right_length(password: &str) -> Result<()> {
    let length = password.chars().count();
    if !(MIN_PASSWORD..=MAX_PASSWORD).contains(&length) {
        let why = format!("a password needs {MIN_PASSWORD} to {MAX_PASSWORD} characters");
        return Err(Problem::Invalid(why).into());
    }
    Ok(())
}

fn hash(password: &str) -> Result<String> {
    let made: PasswordHash = Argon2::default()
        .hash_password(password.as_bytes())
        .map_err(|e| Error::Database(e.to_string()))?;
    Ok(made.to_string())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Slows down password guessing. Kept in memory, so a restart forgets it.
pub(crate) struct Guard {
    tries: Mutex<HashMap<String, (u32, Instant)>>,
    new: Mutex<Option<(u32, Instant)>>,
    hashes: Semaphore,
}

impl Guard {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            tries: Mutex::default(),
            new: Mutex::default(),
            hashes: Semaphore::new(HASHES_AT_ONCE),
        })
    }

    /// Counts a try before it is checked, so many at once are counted too.
    fn count(&self, email: &str) -> Result<()> {
        let mut tries = self.tries.lock().unwrap_or_else(|e| e.into_inner());
        tries.retain(|_, (_, first)| first.elapsed() < TRY_AGAIN_AFTER);
        let (count, _) = tries
            .entry(email.to_string())
            .or_insert((0, Instant::now()));
        if *count >= MAX_TRIES {
            return Err(Error::TooManyTries);
        }
        *count += 1;
        Ok(())
    }

    /// Refuses a new account when there were too many in the last hour.
    fn count_new(&self) -> Result<()> {
        let mut new = self.new.lock().unwrap_or_else(|e| e.into_inner());
        let (count, _) = match &mut *new {
            Some(now) if now.1.elapsed() < NEW_AGAIN_AFTER => now,
            old => old.insert((0, Instant::now())),
        };
        if *count >= MAX_NEW {
            return Err(Error::TooManyAccounts);
        }
        *count += 1;
        Ok(())
    }

    fn forget(&self, email: &str) {
        let mut tries = self.tries.lock().unwrap_or_else(|e| e.into_inner());
        tries.remove(email);
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SignIn {
    email: String,
    password: String,
}

pub(crate) async fn sign_up(
    State(app): State<AppState>,
    Body(new): Body<SignIn>,
) -> Result<Response> {
    // A mistake in the form makes no account, so it must not use up a place. An
    // email that is taken does count: otherwise anyone could ask about as many
    // emails as they like.
    tidy_email(&new.email)?;
    right_length(&new.password)?;
    app.guard.count_new()?;
    let _turn = app.guard.hashes.acquire().await;
    let work = move |s: Store| {
        let user = s.sign_up(&new.email, &new.password)?;
        let secret = s.start_session(&user)?;
        Ok((user, secret))
    };
    let (user, secret) = run(app.store, work).await?;
    let cookie = session(&secret, app.https);
    Ok((StatusCode::CREATED, cookie, Json(user)).into_response())
}

pub(crate) async fn sign_in(
    State(app): State<AppState>,
    Body(who): Body<SignIn>,
) -> Result<Response> {
    let email = who.email.trim().to_lowercase();
    // Nobody has an account with these, so there is nothing to count or check.
    if email.chars().count() > MAX_EMAIL || who.password.chars().count() > MAX_PASSWORD {
        return Err(Error::WrongPassword);
    }
    app.guard.count(&email)?;
    let _turn = app.guard.hashes.acquire().await;
    let work = move |s: Store| {
        let user = s.check_password(&who.email, &who.password)?;
        let user = user.ok_or(Error::WrongPassword)?;
        let secret = s.start_session(&user)?;
        Ok((user, secret))
    };
    let (user, secret) = run(app.store, work).await?;
    app.guard.forget(&email);
    let cookie = session(&secret, app.https);
    Ok((cookie, Json(user)).into_response())
}

#[derive(Serialize)]
pub(crate) struct Me {
    #[serde(flatten)]
    user: User,
    /// `false` for someone who only signs in with Google.
    has_password: bool,
}

pub(crate) async fn who_am_i(
    State(store): State<Store>,
    Extension(user): Extension<User>,
) -> Result<Json<Me>> {
    let work = move |s: Store| {
        let has_password = s.has_password(&user)?;
        Ok(Me { user, has_password })
    };
    Ok(Json(run(store, work).await?))
}

pub(crate) async fn sign_out(State(app): State<AppState>, headers: HeaderMap) -> Result<Response> {
    if let Some(secret) = secret(&headers) {
        run(app.store, move |s| s.end_session(&secret)).await?;
    }
    Ok((StatusCode::NO_CONTENT, session("", app.https)).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Goodbye {
    #[serde(default)]
    password: String,
}

/// Asks for the password again, so a computer left open isn't enough.
pub(crate) async fn delete_account(
    State(app): State<AppState>,
    Extension(user): Extension<User>,
    headers: HeaderMap,
    Body(sure): Body<Goodbye>,
) -> Result<Response> {
    if sure.password.chars().count() > MAX_PASSWORD {
        return Err(Error::WrongPassword);
    }
    app.guard.count(&user.email)?;
    let _turn = app.guard.hashes.acquire().await;
    let email = user.email.clone();
    run(app.store, move |s| {
        s.prove(&user, &sure.password, secret(&headers).as_deref())?;
        s.delete_account(&user)
    })
    .await?;
    app.guard.forget(&email);
    Ok((StatusCode::NO_CONTENT, session("", app.https)).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Change {
    #[serde(default)]
    password: String,
    new_password: String,
}

/// Signs out everywhere else. This browser gets a new session.
pub(crate) async fn change_password(
    State(app): State<AppState>,
    Extension(user): Extension<User>,
    headers: HeaderMap,
    Body(change): Body<Change>,
) -> Result<Response> {
    if change.password.chars().count() > MAX_PASSWORD {
        return Err(Error::WrongPassword);
    }
    app.guard.count(&user.email)?;
    let _turn = app.guard.hashes.acquire().await;
    let email = user.email.clone();
    let work = move |s: Store| {
        s.prove(&user, &change.password, secret(&headers).as_deref())?;
        s.change_password(&user, &change.new_password)?;
        s.start_session(&user)
    };
    let secret = run(app.store, work).await?;
    app.guard.forget(&email);
    let cookie = session(&secret, app.https);
    Ok((StatusCode::NO_CONTENT, cookie).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Reset {
    key: String,
    new_password: String,
}

/// Signs in too, because only the owner of the mailbox has the key.
pub(crate) async fn reset_password(
    State(app): State<AppState>,
    Body(reset): Body<Reset>,
) -> Result<Response> {
    let _turn = app.guard.hashes.acquire().await;
    let work = move |s: Store| {
        let user = s.reset_password(&reset.key, &reset.new_password)?;
        let secret = s.start_session(&user)?;
        Ok((user, secret))
    };
    let (user, secret) = run(app.store, work).await?;
    app.guard.forget(&user.email);
    let cookie = session(&secret, app.https);
    Ok((cookie, Json(user)).into_response())
}

/// Lets a request through only with a session, and to a report only if it is
/// the user's own. Someone else's looks the same as one that doesn't exist.
pub(crate) async fn signed_in(
    State(app): State<AppState>,
    path: RawPathParams,
    mut request: Request,
    next: Next,
) -> Result<Response> {
    let secret = secret(request.headers()).ok_or(Error::NotSignedIn)?;
    let report = path
        .iter()
        .find(|(name, _)| *name == "report")
        .map(|(_, id)| id.to_string());
    let user = run(app.store, move |s| {
        let user = s.session_user(&secret)?.ok_or(Error::NotSignedIn)?;
        if let Some(id) = report
            && !s.owns(&user, &id)?
        {
            return Err(Problem::NotFound(format!("report {id}")).into());
        }
        Ok(user)
    })
    .await?;
    request.extensions_mut().insert(user);
    Ok(next.run(request).await)
}

fn secret(headers: &HeaderMap) -> Option<String> {
    cookie_in(headers, COOKIE)
}

/// What the browser sent in this cookie.
pub fn cookie_in(headers: &HeaderMap, which: &str) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == which)
        .map(|(_, secret)| secret.to_string())
}

/// Scripts can't read it, and other sites can't send it with a change.
pub fn cookie(name: &str, value: &str, seconds: i64, https: bool) -> String {
    let secure = if https { "; Secure" } else { "" };
    format!("{name}={value}; Path=/; HttpOnly; SameSite=Lax; Max-Age={seconds}{secure}")
}

/// Signs the browser in, or out if `secret` is empty.
pub fn session_cookie(secret: &str, https: bool) -> String {
    let seconds = if secret.is_empty() {
        0
    } else {
        SESSION_SECONDS
    };
    cookie(COOKIE, secret, seconds, https)
}

fn session(secret: &str, https: bool) -> [(header::HeaderName, String); 1] {
    [(header::SET_COOKIE, session_cookie(secret, https))]
}
