//! Signing in with Google. The browser only follows links: to Google and back.
//! Google tells us the email and an id that never changes, and nothing else is
//! asked for or kept.

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use reqwest::Url;
use reqwest::redirect::Policy;
use serde::Deserialize;
use serde_json::Value;
use server::{
    Error, Result, Store, cookie, cookie_in, run as blocking, secret_key, session_cookie,
};
use sha2::{Digest, Sha256};

const ASK: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN: &str = "https://oauth2.googleapis.com/token";
const BACK: &str = "/api/session/google/done";
const COOKIE: &str = "tekmerion_google";
/// How long someone may take on Google's page.
const SECONDS: i64 = 10 * 60;

pub struct Google {
    id: String,
    secret: String,
    /// The website's address. Google sends people back there.
    site: String,
    token: String,
    web: reqwest::Client,
}

impl Google {
    pub fn new(id: String, secret: String, site: &str) -> reqwest::Result<Self> {
        let web = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            // The secret goes to this address and to no other.
            .redirect(Policy::none())
            .build()?;
        Ok(Self {
            id,
            secret,
            site: site.trim_end_matches('/').to_string(),
            token: TOKEN.to_string(),
            web,
        })
    }

    /// Asks another address than Google's, for the tests.
    pub fn at(mut self, token: &str) -> Self {
        self.token = token.to_string();
        self
    }

    /// Swaps the code for who it is: Google's id for them, and their email. The
    /// error is for our own log.
    async fn who(
        &self,
        code: &str,
        verifier: &str,
    ) -> std::result::Result<(String, String), String> {
        let back = format!("{}{BACK}", self.site);
        let form = [
            ("grant_type", "authorization_code"),
            ("code", code),
            ("client_id", &self.id),
            ("client_secret", &self.secret),
            ("redirect_uri", &back),
            ("code_verifier", verifier),
        ];
        let failed = |e: reqwest::Error| e.without_url().to_string();
        let sent = self.web.post(&self.token).form(&form).send().await;
        let reply = sent.map_err(failed)?;
        let status = reply.status();
        let reply: Value = reply.json().await.map_err(failed)?;
        if !status.is_success() {
            // One of a few fixed words, such as "invalid_client".
            return Err(format!("{status}: {}", reply["error"]));
        }
        self.read(reply["id_token"].as_str().unwrap_or_default())
            .ok_or_else(|| "the answer doesn't say who it is, or isn't for us".to_string())
    }

    /// Reads the token. Its signature isn't checked: it came straight from
    /// Google over https, and never through the browser.
    fn read(&self, token: &str) -> Option<(String, String)> {
        let inside = BASE64_URL_SAFE_NO_PAD
            .decode(token.split('.').nth(1)?)
            .ok()?;
        let said: Value = serde_json::from_slice(&inside).ok()?;
        let from_google = matches!(
            said["iss"].as_str()?,
            "https://accounts.google.com" | "accounts.google.com"
        );
        let good = from_google && said["aud"] == *self.id && said["email_verified"] == true;
        let id = said["sub"].as_str().filter(|id| !id.is_empty())?;
        good.then_some((id.to_string(), said["email"].as_str()?.to_string()))
    }
}

#[derive(Clone)]
struct Here {
    store: Store,
    https: bool,
    google: Option<Arc<Google>>,
}

/// Nobody has a session yet, so these are open to all.
pub(crate) fn routes(store: Store, https: bool, google: Option<Arc<Google>>) -> Router {
    Router::new()
        .route("/api/session/google", get(ask))
        .route(BACK, get(done))
        .with_state(Here {
            store,
            https,
            google,
        })
}

/// Sends the browser to Google. The cookie shows later that the same browser
/// came back, so nobody can sign a stranger in to an account of their own.
async fn ask(State(here): State<Here>) -> Result<Response> {
    let google = here.google.ok_or(Error::NoGoogle)?;
    let (state, verifier) = (secret_key()?, secret_key()?);
    let challenge = BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier));
    let back = format!("{}{BACK}", google.site);
    let to = Url::parse_with_params(
        ASK,
        [
            ("client_id", &*google.id),
            ("redirect_uri", &back),
            ("response_type", "code"),
            ("scope", "openid email"),
            ("state", &state),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            // Someone with two Google accounts may choose.
            ("prompt", "select_account"),
        ],
    )
    .map_err(|e| Error::Database(e.to_string()))?;
    let kept = format!("{state}.{verifier}");
    go(to.as_str(), &[cookie(COOKIE, &kept, SECONDS, here.https)])
}

#[derive(Deserialize)]
struct Back {
    code: Option<String>,
    state: Option<String>,
}

/// Google sends the browser here. A problem goes to the sign-in page as one
/// word, because the person is looking at a page and not at JSON.
async fn done(
    State(here): State<Here>,
    headers: HeaderMap,
    Query(back): Query<Back>,
) -> Result<Response> {
    let google = here.google.clone().ok_or(Error::NoGoogle)?;
    // Works once.
    let forget = cookie(COOKIE, "", 0, here.https);
    let no = |why: &str| {
        let to = format!("{}/sign-in?google={why}", google.site);
        go(&to, std::slice::from_ref(&forget))
    };
    let kept = cookie_in(&headers, COOKIE);
    let Some((state, verifier)) = kept.as_deref().and_then(|kept| kept.split_once('.')) else {
        return no("failed");
    };
    if state.is_empty() || back.state.as_deref() != Some(state) {
        return no("failed");
    }
    // They pressed Cancel.
    let Some(code) = back.code else {
        return no("cancelled");
    };
    let (id, email) = match google.who(&code, verifier).await {
        Ok(who) => who,
        Err(why) => {
            eprintln!("signing in with Google failed: {why}");
            return no("failed");
        }
    };
    let work = move |s: Store| {
        let Some(user) = s.google_user(&id, &email)? else {
            return Ok(None);
        };
        Ok(Some(s.start_session(&user)?))
    };
    match blocking(here.store, work).await {
        Ok(Some(secret)) => {
            let session = session_cookie(&secret, here.https);
            go(&format!("{}/", google.site), &[session, forget])
        }
        Ok(None) => no("taken"),
        Err(Error::TooManyAccounts) => no("busy"),
        Err(e) => {
            eprintln!("signing in with Google failed: {e}");
            no("failed")
        }
    }
}

fn go(to: &str, cookies: &[String]) -> Result<Response> {
    let value = |v: &str| HeaderValue::from_str(v).map_err(|e| Error::Database(e.to_string()));
    let mut reply = StatusCode::SEE_OTHER.into_response();
    let headers = reply.headers_mut();
    headers.insert(header::LOCATION, value(to)?);
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    for cookie in cookies {
        headers.append(header::SET_COOKIE, value(cookie)?);
    }
    Ok(reply)
}
