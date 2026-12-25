//! Pocket ID: signing in with a passkey, with a code from an email, by approving a request elsewhere, or in the
//! web view, and changing between identities.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use http::{HeaderMap, HeaderValue, Method, header};
use model::{
    Account, BoxFuture, DeviceLogin, Error, Event, KeyAlias, PasskeyAnswer, PasskeyRequest, Result,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

use crate::core::{Core, blocking};
use crate::lock;
use crate::net::{Failure, Reply, Request};
use crate::secrets::{base64_decode, base64_encode, base64_url, sha256};

/// The file name of an account's picture.
pub const PICTURE: &str = "profile-picture.png";

#[derive(Default)]
pub struct Accounts {
    saved: Mutex<Saved>,
    /// Ties an emailed code to this device.
    code_cookie: Mutex<Option<String>>,
    /// One change of identity at a time.
    changing: tokio::sync::Mutex<()>,
}

/// The accounts as the Kotlin app stored them.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Saved {
    accounts: Vec<SavedAccount>,
    active_account_id: Option<String>,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct SavedAccount {
    id: String,
    username: String,
    email: Option<String>,
    display_name: Option<String>,
    is_admin: bool,
    session_cookies: Vec<String>,
    expired: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct User {
    id: String,
    username: String,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    is_admin: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeviceRequest {
    id: String,
    user_code: String,
    #[serde(rename = "verificationURIComplete", alias = "verificationUriComplete")]
    verification: String,
    #[serde(default)]
    expires_at: Option<String>,
    #[serde(default)]
    interval: Option<u64>,
}

impl SavedAccount {
    fn label(&self) -> &str {
        match self.display_name.as_deref().map(str::trim) {
            Some(name) if !name.is_empty() => name,
            _ => &self.username,
        }
    }
}

impl Saved {
    /// `site` is where Pocket ID answers.
    fn shown(&self, site: Option<&Url>) -> Vec<Account> {
        self.accounts
            .iter()
            .map(|account| Account {
                id: account.id.clone(),
                username: account.username.clone(),
                email: account.email.clone(),
                display_name: account.display_name.clone(),
                picture: site.map(|site| picture_of(site, &account.id)),
                is_admin: account.is_admin,
                active: self.active_account_id.as_ref() == Some(&account.id),
                expired: account.expired || account.session_cookies.is_empty(),
            })
            .collect()
    }
}

/// Pocket ID shows the picture of an account, or its initials, to everyone.
fn picture_of(site: &Url, id: &str) -> String {
    let site = site.as_str().trim_end_matches('/');
    format!("{site}/api/users/{}/{PICTURE}", api::segment(id))
}

/// Whether a `name=value` pair is the cookie `name`, with or without a browser's prefix.
fn is_cookie(pair: &str, name: &str) -> bool {
    let Some((found, value)) = pair.split_once('=') else {
        return false;
    };
    let plain = found
        .strip_prefix("__Host-")
        .or_else(|| found.strip_prefix("__Secure-"))
        .unwrap_or(found);
    plain == name && !value.trim().is_empty()
}

/// The pairs that carry a Pocket ID session.
fn session_pairs<'a>(pairs: impl IntoIterator<Item = &'a String>) -> Vec<String> {
    pairs
        .into_iter()
        .map(|pair| pair.split(';').next().unwrap_or_default().trim())
        .filter(|pair| is_cookie(pair, "access_token") || is_cookie(pair, "session"))
        .map(str::to_owned)
        .collect()
}

fn new_cookies(reply: &Reply) -> Vec<String> {
    let all = reply.headers.get_all(header::SET_COOKIE).iter();
    all.filter_map(|cookie| Some(cookie.to_str().ok()?.split(';').next()?.trim().to_owned()))
        .collect()
}

fn words(reply: &Reply) -> Error {
    match crate::core::rejection(reply, "") {
        Error::Unauthorized => {
            let said = serde_json::from_slice::<Value>(&reply.body).ok();
            let said = said.and_then(|said| Some(said.get("error")?.as_str()?.to_owned()));
            said.map_or(Error::Unauthorized, Error::Invalid)
        }
        Error::NotFound => Error::Invalid("Pocket ID does not know this. Start again.".into()),
        other => other,
    }
}

impl Core {
    pub fn account_url(&self) -> Result<Url> {
        let chosen = self.state.read(|state| state.pocket_id_url.clone());
        let url = chosen.unwrap_or_else(|| self.options.pocket_id_url.clone());
        Url::parse(url.trim_end_matches('/'))
            .map_err(|_| Error::Invalid("The Pocket ID address is not valid".into()))
    }

    /// Opens the stored accounts after a start. Blocks.
    pub fn load_accounts(&self) {
        let Some(sealed) = self.state.read(|state| state.accounts.clone()) else {
            return;
        };
        let opened = base64_decode(&sealed)
            .ok_or(Error::SecretsLost)
            .and_then(|sealed| self.platform.open(KeyAlias::Accounts, &sealed));
        match opened {
            Ok(text) => {
                if let Ok(saved) = serde_json::from_slice(&text) {
                    *lock(&self.accounts.saved) = saved;
                }
            }
            Err(error) => log::warn!("the accounts could not be opened: {error}"),
        }
    }

    pub fn accounts(&self) -> Vec<Account> {
        lock(&self.accounts.saved).shown(self.account_url().ok().as_ref())
    }

    async fn save_accounts(self: &Arc<Self>, change: impl FnOnce(&mut Saved)) -> Result<()> {
        let mut next = lock(&self.accounts.saved).clone();
        change(&mut next);
        let core = self.clone();
        blocking(move || {
            let text = serde_json::to_vec(&next).map_err(|_| Error::Storage {
                detail: "the accounts could not be written".into(),
            })?;
            let sealed = core.platform.seal(KeyAlias::Accounts, &text)?;
            core.state.change(|state| {
                state.accounts = Some(base64_encode(&sealed));
                Ok(())
            })?;
            *lock(&core.accounts.saved) = next;
            Ok(())
        })
        .await?;
        self.forget_cookies();
        self.renewals.forget();
        self.emit(Event::Account);
        Ok(())
    }

    async fn pocket(
        self: &Arc<Self>,
        method: Method,
        parts: &[&str],
        cookies: &[String],
        body: Option<Value>,
        wait: Duration,
    ) -> Result<Reply, Failure> {
        let base = self.account_url().map_err(Failure::unsent)?;
        let path: String = parts
            .iter()
            .map(|part| format!("/{}", api::segment(part)))
            .collect();
        let address = format!("{}/api{path}", base.as_str().trim_end_matches('/'));
        let url = Url::parse(&address)
            .map_err(|_| Failure::unsent(Error::Invalid("The code is not valid".into())))?;
        let mut headers = HeaderMap::new();
        let agent = HeaderValue::from_static("Homelab (Android)");
        headers.insert(header::USER_AGENT, agent);
        if !cookies.is_empty()
            && let Ok(mut value) = HeaderValue::from_str(&cookies.join("; "))
        {
            value.set_sensitive(true);
            headers.insert(header::COOKIE, value);
        }
        if method == Method::POST {
            let kind = HeaderValue::from_static("application/json");
            headers.insert(header::CONTENT_TYPE, kind);
        }
        let route = self.global_route().await.map_err(Failure::unsent)?;
        let request = Request {
            method,
            url,
            headers,
            body: body.map_or_else(Bytes::new, |body| Bytes::from(body.to_string())),
            wait,
            limit: 1024 * 1024,
        };
        self.net.send(&route, request).await
    }

    async fn ask_pocket(
        self: &Arc<Self>,
        method: Method,
        parts: &[&str],
        cookies: &[String],
        body: Option<Value>,
    ) -> Result<Reply> {
        let reply = self
            .pocket(method, parts, cookies, body, Duration::from_secs(20))
            .await
            .map_err(|failure| failure.error)?;
        // A redirect leads to a page, never to an answer.
        if reply.status.is_redirection() {
            return Err(Error::Unauthorized);
        }
        Ok(reply)
    }

    pub async fn send_login_code(self: Arc<Self>, email: String) -> Result<()> {
        let email = email.trim();
        if email.is_empty() {
            return Err(Error::Invalid("Enter your email address".into()));
        }
        let body = json!({ "email": email });
        let path = ["one-time-access-email"];
        let reply = self
            .ask_pocket(Method::POST, &path, &[], Some(body))
            .await?;
        match reply.status.as_u16() {
            200..=299 => {
                let cookies = new_cookies(&reply);
                let cookie = cookies
                    .into_iter()
                    .find(|pair| is_cookie(pair, "device_token"));
                *lock(&self.accounts.code_cookie) = cookie;
                Ok(())
            }
            400 => Err(Error::Invalid("This email address looks wrong".into())),
            429 => Err(Error::Invalid("Too many requests. Wait a moment.".into())),
            _ => Err(words(&reply)),
        }
    }

    pub async fn login_with_code(self: Arc<Self>, code: String) -> Result<Account> {
        let code = code.trim();
        if code.is_empty() {
            return Err(Error::Invalid("Enter the code".into()));
        }
        let cookie: Vec<String> = lock(&self.accounts.code_cookie)
            .clone()
            .into_iter()
            .collect();
        let path = ["one-time-access-token", code];
        let reply = self.ask_pocket(Method::POST, &path, &cookie, None).await?;
        let account = self.accept(&reply).await?;
        *lock(&self.accounts.code_cookie) = None;
        Ok(account)
    }

    pub async fn login_with_passkey(self: Arc<Self>) -> Result<Option<Account>> {
        let unexpected = |detail: &str| Error::Unexpected {
            detail: detail.to_owned(),
        };
        let site = self.account_url()?;
        let path = ["webauthn", "login", "start"];
        let reply = self.ask_pocket(Method::GET, &path, &[], None).await?;
        if !reply.status.is_success() {
            return Err(words(&reply));
        }
        let session: Vec<String> = new_cookies(&reply)
            .into_iter()
            .filter(|pair| is_cookie(pair, "session"))
            .collect();
        let options: Value = serde_json::from_slice(&reply.body)
            .map_err(|_| unexpected("an unknown answer to the sign-in"))?;
        let options = options.get("publicKey").unwrap_or(&options);
        let text = |name: &str| options.get(name).and_then(Value::as_str);
        let challenge = text("challenge").ok_or_else(|| unexpected("no challenge"))?;
        // The passkey app trusts this app to name the site, so the check of a browser is due here.
        let host = site.host_str().unwrap_or_default();
        if !text("rpId").is_some_and(|id| belongs(host, id)) {
            return Err(unexpected("a sign-in for another site"));
        }
        let origin = site.origin().ascii_serialization();
        let client_data = client_data(challenge, &origin);
        let answer = self.platform.passkey(PasskeyRequest {
            origin,
            options: options.to_string(),
            client_data_hash: sha256(client_data.as_bytes()),
        });
        let mut signed: Value = match answer.await {
            PasskeyAnswer::Signed(json) => {
                serde_json::from_str(&json).map_err(|_| unexpected("an unknown passkey"))?
            }
            PasskeyAnswer::Cancelled => return Err(Error::Cancelled),
            PasskeyAnswer::Unavailable => return Ok(None),
        };
        match signed.get_mut("response").and_then(Value::as_object_mut) {
            Some(response) => {
                let made = json!(base64_url(client_data.as_bytes()));
                response.insert("clientDataJSON".into(), made)
            }
            None => return Err(unexpected("an unknown passkey")),
        };
        let path = ["webauthn", "login", "finish"];
        let reply = self
            .ask_pocket(Method::POST, &path, &session, Some(signed))
            .await?;
        self.accept(&reply).await.map(Some)
    }

    #[allow(clippy::type_complexity)]
    pub async fn login_with_device(
        self: Arc<Self>,
    ) -> Result<(DeviceLogin, BoxFuture<Result<Account>>)> {
        let path = ["device-login", "requests"];
        let reply = self.ask_pocket(Method::POST, &path, &[], None).await?;
        if !reply.status.is_success() {
            return Err(words(&reply));
        }
        let unexpected = |detail: &str| Error::Unexpected {
            detail: detail.to_owned(),
        };
        let cookies = new_cookies(&reply);
        let cookie = cookies
            .into_iter()
            .find(|pair| is_cookie(pair, "device_login_token"));
        let cookie = cookie.ok_or_else(|| unexpected("no session for the sign-in"))?;
        let request: DeviceRequest = serde_json::from_slice(&reply.body)
            .map_err(|_| unexpected("an unknown answer to the sign-in"))?;
        let login = DeviceLogin {
            code: request.user_code.clone(),
            url: request.verification.clone(),
        };
        let core = self.clone();
        let wait = tokio::spawn(async move { core.await_approval(request, cookie).await });
        Ok((login, Box::pin(crate::Task(wait))))
    }

    async fn await_approval(
        self: Arc<Self>,
        request: DeviceRequest,
        cookie: String,
    ) -> Result<Account> {
        let path = ["device-login", "requests", &request.id, "exchange"];
        let cookie = [cookie];
        let pause = Duration::from_secs(request.interval.unwrap_or(5).clamp(1, 60));
        let end = request.expires_at.as_deref().and_then(api::parse_time);
        loop {
            if end.is_some_and(|end| self.now_ms() / 1000 > end) {
                return Err(Error::Invalid("The request expired. Start again.".into()));
            }
            // The server holds the request until someone answers it.
            let wait = Duration::from_secs(120);
            let result = self.pocket(Method::POST, &path, &cookie, None, wait).await;
            match result {
                Ok(reply) if reply.status == http::StatusCode::ACCEPTED => {}
                Ok(reply) if reply.status.is_server_error() => {}
                Ok(reply) => return self.accept(&reply).await,
                // The phone sleeps and changes networks meanwhile.
                Err(failure) if failure.error.is_transient() => {}
                Err(failure) => return Err(failure.error),
            }
            tokio::time::sleep(pause).await;
        }
    }

    pub async fn login_from_web(self: Arc<Self>) -> Result<Account> {
        let cookies = self.web_session().await?;
        if !cookies.iter().any(|pair| is_cookie(pair, "access_token")) {
            return Err(Error::Unauthorized);
        }
        let reply = self
            .ask_pocket(Method::GET, &["users", "me"], &cookies, None)
            .await?;
        if !reply.status.is_success() {
            return Err(words(&reply));
        }
        let user = user_of(&reply)?;
        let _turn = self.accounts.changing.lock().await;
        self.adopt(user, cookies).await
    }

    async fn web_session(&self) -> Result<Vec<String>> {
        let url = self.account_url()?;
        Ok(session_pairs(
            &self.platform.web_cookies(url.as_str()).await,
        ))
    }

    /// Takes the session an answer started and hands it to the web view.
    async fn accept(self: &Arc<Self>, reply: &Reply) -> Result<Account> {
        if !reply.status.is_success() {
            return Err(words(reply));
        }
        let user = user_of(reply)?;
        let cookies = session_pairs(&new_cookies(reply));
        if !cookies.iter().any(|pair| is_cookie(pair, "access_token")) {
            return Err(Error::Unexpected {
                detail: "Pocket ID did not start a session".into(),
            });
        }
        let _turn = self.accounts.changing.lock().await;
        let other = {
            let saved = lock(&self.accounts.saved);
            saved
                .active_account_id
                .as_ref()
                .is_some_and(|active| *active != user.id)
        };
        if other {
            // The services' own sessions belong to the identity that opened them.
            self.keep_session().await?;
            self.platform.clear_web_cookies().await?;
        }
        self.install(&cookies).await?;
        self.adopt(user, cookies).await
    }

    async fn install(&self, cookies: &[String]) -> Result<()> {
        let url = self.account_url()?;
        let secure = url.scheme() == "https";
        if !secure && cookies.iter().any(|pair| pair.starts_with("__")) {
            return Err(Error::Invalid("This session needs an https address".into()));
        }
        let set = self
            .platform
            .set_web_cookies(url.as_str(), cookies.to_vec());
        tokio::time::timeout(Duration::from_secs(5), set)
            .await
            .unwrap_or(Err(Error::Storage {
                detail: "the web view did not take the session".into(),
            }))
    }

    async fn adopt(self: &Arc<Self>, user: User, cookies: Vec<String>) -> Result<Account> {
        let id = user.id.clone();
        let account = SavedAccount {
            id: user.id,
            username: user.username,
            email: user.email,
            display_name: user.display_name,
            is_admin: user.is_admin,
            session_cookies: cookies,
            expired: false,
        };
        self.save_accounts(|saved| {
            saved.active_account_id = Some(account.id.clone());
            saved.accounts.retain(|known| known.id != account.id);
            saved.accounts.push(account);
            saved
                .accounts
                .sort_by_key(|account| account.label().to_lowercase());
        })
        .await?;
        let accounts = self.accounts();
        accounts
            .into_iter()
            .find(|account| account.id == id)
            .ok_or(Error::Cancelled)
    }

    /// Stores the newest cookies of the active account, which the server renews from time to
    /// time.
    async fn keep_session(self: &Arc<Self>) -> Result<()> {
        let cookies = self.web_session().await?;
        if !cookies.iter().any(|pair| is_cookie(pair, "access_token")) {
            return Ok(());
        }
        self.save_accounts(|saved| {
            let active = saved.active_account_id.clone();
            let mut accounts = saved.accounts.iter_mut();
            if let Some(account) = accounts.find(|account| Some(&account.id) == active.as_ref()) {
                account.session_cookies = cookies;
            }
        })
        .await
    }

    pub async fn switch_account(self: Arc<Self>, id: Option<String>) -> Result<()> {
        let _turn = self.accounts.changing.lock().await;
        let Some(id) = id else {
            self.keep_session().await?;
            self.platform.clear_web_cookies().await?;
            return self
                .save_accounts(|saved| saved.active_account_id = None)
                .await;
        };
        let find = |saved: &Saved| {
            saved
                .accounts
                .iter()
                .find(|account| account.id == id)
                .cloned()
        };
        let (target, active) = {
            let saved = lock(&self.accounts.saved);
            (find(&saved), saved.active_account_id.clone())
        };
        let target = target.ok_or(Error::NotFound)?;
        if active.as_ref() == Some(&id) && !target.expired {
            return Ok(());
        }
        let expired = || Error::Invalid("This session has expired. Sign in again.".into());
        if target.session_cookies.is_empty() {
            return Err(expired());
        }
        self.keep_session().await?;
        self.platform.clear_web_cookies().await?;
        self.install(&target.session_cookies).await?;
        let path = ["users", "me"];
        let reply = self
            .ask_pocket(Method::GET, &path, &target.session_cookies, None)
            .await;
        let refused = match &reply {
            Ok(reply) => matches!(reply.status.as_u16(), 401 | 403),
            Err(error) => *error == Error::Unauthorized,
        };
        if refused {
            self.platform.clear_web_cookies().await?;
            self.save_accounts(|saved| {
                saved.active_account_id = None;
                let mut accounts = saved.accounts.iter_mut();
                if let Some(account) = accounts.find(|account| account.id == id) {
                    account.expired = true;
                }
            })
            .await?;
            return Err(expired());
        }
        // Without a connection the session counts as good until the server says otherwise.
        self.save_accounts(|saved| saved.active_account_id = Some(id))
            .await
    }

    pub async fn remove_account(self: Arc<Self>, id: String) -> Result<()> {
        let _turn = self.accounts.changing.lock().await;
        let active = lock(&self.accounts.saved).active_account_id.as_ref() == Some(&id);
        if active {
            self.platform.clear_web_cookies().await?;
        }
        self.save_accounts(|saved| {
            saved.accounts.retain(|account| account.id != id);
            if active {
                saved.active_account_id = None;
            }
        })
        .await
    }

    /// Whether the web view holds a session that Pocket ID accepts.
    pub async fn signed_in(self: &Arc<Self>) -> Result<bool> {
        let cookies = self.web_session().await?;
        if !cookies.iter().any(|pair| is_cookie(pair, "access_token")) {
            return Ok(false);
        }
        let path = ["users", "me"];
        let reply = self.ask_pocket(Method::GET, &path, &cookies, None).await?;
        match reply.status.as_u16() {
            200..=299 => Ok(true),
            401 | 403 => Ok(false),
            _ => Err(words(&reply)),
        }
    }

    /// Asks once after a start whether the active session still works.
    pub async fn check_session(self: Arc<Self>) {
        let _turn = self.accounts.changing.lock().await;
        let active = lock(&self.accounts.saved).active_account_id.clone();
        let Some(active) = active else { return };
        let Ok(cookies) = self.web_session().await else {
            return;
        };
        if cookies.is_empty() {
            return;
        }
        let path = ["users", "me"];
        let Ok(reply) = self.ask_pocket(Method::GET, &path, &cookies, None).await else {
            return;
        };
        let expired = match reply.status.as_u16() {
            200..=299 => false,
            401 | 403 => true,
            _ => return,
        };
        let known = lock(&self.accounts.saved)
            .accounts
            .iter()
            .any(|account| account.id == active && account.expired == expired);
        if known {
            return;
        }
        let change = self.save_accounts(|saved| {
            let mut accounts = saved.accounts.iter_mut();
            if let Some(account) = accounts.find(|account| account.id == active) {
                account.expired = expired;
            }
        });
        change.await.ok();
    }
}

/// Whether a site may ask for the passkeys of `id`: its own host, or a domain above it.
fn belongs(host: &str, id: &str) -> bool {
    let above = || {
        host.strip_suffix(id)
            .is_some_and(|rest| rest.ends_with('.'))
    };
    host == id || (id.contains('.') && above())
}

/// The client data in the exact form of the WebAuthn specification.
fn client_data(challenge: &str, origin: &str) -> String {
    format!(
        "{{\"type\":\"webauthn.get\",\"challenge\":{},\"origin\":{},\"crossOrigin\":false}}",
        json!(challenge),
        json!(origin)
    )
}

fn user_of(reply: &Reply) -> Result<User> {
    serde_json::from_slice(&reply.body).map_err(|_| Error::Unexpected {
        detail: "an unknown answer from Pocket ID".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passkeys_belong_to_their_domain() {
        for (host, id) in [("auth.x.dev", "auth.x.dev"), ("auth.x.dev", "x.dev")] {
            assert!(super::belongs(host, id), "{host} {id}");
        }
        for (host, id) in [
            ("auth.x.dev", "dev"),
            ("auth.x.dev", "h.x.dev"),
            ("x.dev", "auth.x.dev"),
            ("evilx.dev", "x.dev"),
            ("x.dev", ""),
        ] {
            assert!(!super::belongs(host, id), "{host} {id}");
        }
    }

    #[test]
    fn only_session_cookies_are_kept() {
        let all = [
            "__Host-access_token=a; Path=/; Secure",
            "session=b",
            "theme=dark",
            "access_token=",
            "xaccess_token=c",
            "nonsense",
        ]
        .map(str::to_owned);
        assert_eq!(session_pairs(&all), ["__Host-access_token=a", "session=b"]);
    }
}
