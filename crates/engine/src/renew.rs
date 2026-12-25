//! What happens when a server refuses the app: it opens a new session at the sign-in in front of
//! the server and reads the current key there, so that the user has nothing to enter.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use http::{StatusCode, header};
use model::{AppType, Error, Event, Method, Result, ServerId};
use url::Url;

use crate::address::{join, same_origin};
use crate::core::{Core, Target, blocking};
use crate::lock;
use crate::net::{Request, Via};
use crate::servers::{Status, find_key};

/// How long a failed attempt, or a passkey the user did not give, holds the next one back.
const REST: Duration = Duration::from_secs(5 * 60);

/// Who waits for the answer, which decides whether the user may be asked for a passkey.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Asker {
    /// A check in the background.
    Nobody,
    /// A page on screen.
    Page,
    /// The user, who just asked for it.
    User,
}

#[derive(Default)]
pub struct Renewals {
    /// One at a time, because the servers of a user mostly share a sign-in.
    turn: tokio::sync::Mutex<()>,
    done: Mutex<HashMap<ServerId, Attempt>>,
    declined: Mutex<Option<Instant>>,
}

impl Renewals {
    /// Lets every server try again, after the user signed in.
    pub fn forget(&self) {
        lock(&self.done).clear();
        *lock(&self.declined) = None;
    }
}

#[derive(Clone, Copy)]
struct Attempt {
    at: Instant,
    asker: Asker,
    worked: bool,
}

impl Core {
    /// Makes a server accept the app again after it refused a request that began at `since`.
    /// Answers whether the request is worth another try.
    pub async fn renew(self: &Arc<Self>, id: &ServerId, since: Instant, asker: Asker) -> bool {
        let asker = match *self.visible.borrow() {
            true => asker,
            false => Asker::Nobody,
        };
        let _turn = self.renewals.turn.lock().await;
        if let Some(last) = lock(&self.renewals.done).get(id).copied() {
            // The requests of one page are refused together.
            if last.at > since && (last.worked || last.asker != Asker::Nobody) {
                return last.worked;
            }
            let rests = last.asker == asker && last.at.elapsed() < REST;
            if !last.worked && rests && asker != Asker::User {
                return false;
            }
        }
        let result = self.accept_again(id, since, asker).await;
        if let Err(error) = &result {
            log::info!("a server still refuses the app: {error}");
        }
        let worked = result.is_ok();
        // A lost connection says nothing about the sign-in.
        if worked || matches!(result, Err(Error::Unauthorized)) {
            let attempt = Attempt {
                at: Instant::now(),
                asker,
                worked,
            };
            lock(&self.renewals.done).insert(id.clone(), attempt);
        }
        if worked {
            self.live.hurry();
            self.queue.hurry();
            self.kick.notify_one();
        }
        worked
    }

    async fn accept_again(
        self: &Arc<Self>,
        id: &ServerId,
        since: Instant,
        asker: Asker,
    ) -> Result<()> {
        let target = self.target(id).await?;
        let key = match self.key_from_page(&target).await? {
            Some(key) => key,
            None => self.key_after_sign_in(&target, since, asker).await?,
        };
        if key == target.key {
            return Ok(());
        }
        let fresh = Target {
            key,
            ..Target::clone(&target)
        };
        match self.read_status(&fresh, target.app).await? {
            Status::Is(probe) if probe.app == target.app => self.keep_key(fresh).await,
            _ => Err(Error::Unauthorized),
        }
    }

    async fn keep_key(self: &Arc<Self>, fresh: Target) -> Result<()> {
        let core = self.clone();
        let id = fresh.id.clone();
        blocking(move || {
            let sealed = core.secrets.seal(&fresh.key)?;
            core.state.change(|state| {
                let mut servers = state.servers.iter_mut();
                // Not over an edit that the user made meanwhile.
                let server = servers
                    .find(|server| server.id == fresh.id && server.revision == fresh.revision.0);
                let server = server.ok_or(Error::Cancelled)?;
                server.api_key = Some(sealed);
                server.revision += 1;
                Ok(())
            })
        })
        .await?;
        self.drop_target(&id);
        self.rewatch();
        self.emit(Event::Servers);
        Ok(())
    }

    /// Reads the key that a web interface hands to a browser with a session. `None` when there
    /// is no session.
    pub async fn key_from_page(&self, target: &Target) -> Result<Option<String>> {
        self.forget_cookies();
        let paths: &[&str] = match target.app {
            AppType::Bazarr => &[""],
            _ => &["initialize.json", "initialize.js"],
        };
        for path in paths {
            let url = join(&target.base_text(), path, &[])?;
            let wait = self.options.wait / 2;
            let reply = self.call(target, Method::Get, url, None, wait).await;
            // Without a connection the web view cannot help either.
            let reply = match reply.map_err(|failure| failure.error) {
                Err(error) if error.is_transient() => return Err(error),
                Err(_) => break,
                Ok(reply) => reply,
            };
            if let Some(key) = find_key(&String::from_utf8_lossy(&reply.body)) {
                return Ok(Some(key));
            }
        }
        Ok(None)
    }

    /// Goes through the sign-in in front of a server, and reads the key behind it. A target
    /// without a key is a server that is being added.
    pub async fn key_after_sign_in(
        self: &Arc<Self>,
        target: &Target,
        since: Instant,
        asker: Asker,
    ) -> Result<String> {
        let known = !target.key.is_empty();
        // The web view knows nothing of the proxies, and must not go around one by itself.
        if known && target.route.via != Via::Direct {
            return Err(Error::Unauthorized);
        }
        let place = self.sign_in_of(target).await?;
        if known && place.is_none() {
            return Err(Error::Unauthorized);
        }
        let account = self.account_url()?;
        let pocket = place.is_some_and(|place| same_origin(&place, &account));
        if pocket && !self.signed_in().await? {
            if !self.may_ask(since, asker) {
                return Err(Error::Unauthorized);
            }
            if !matches!(self.clone().login_with_passkey().await, Ok(Some(_))) {
                *lock(&self.renewals.declined) = Some(Instant::now());
                return Err(Error::Unauthorized);
            }
        }
        // Its page gets through a sign-in that knows the user, and leaves the session behind.
        let base = target.base_text();
        let key = self.platform.find_api_key(target.app, &base).await;
        self.forget_cookies();
        key.ok_or(Error::Unauthorized)
    }

    fn may_ask(&self, since: Instant, asker: Asker) -> bool {
        let declined = *lock(&self.renewals.declined);
        match asker {
            Asker::Nobody => false,
            Asker::Page => declined.is_none_or(|at| at.elapsed() >= REST),
            Asker::User => declined.is_none_or(|at| at < since),
        }
    }

    /// The address of another site that a server sends its visitors to.
    async fn sign_in_of(&self, target: &Target) -> Result<Option<Url>> {
        let mut url = target.base.clone();
        for _ in 0..5 {
            let request = Request {
                method: http::Method::GET,
                url: url.clone(),
                headers: self.identity(target, &url).await,
                body: Default::default(),
                wait: self.options.wait / 2,
                limit: crate::core::ANSWER_LIMIT,
            };
            let reply = self.net.send(&target.route, request).await;
            let reply = reply.map_err(|failure| failure.error)?;
            if !reply.status.is_redirection() || reply.status == StatusCode::NOT_MODIFIED {
                return Ok(None);
            }
            let next = reply.headers.get(header::LOCATION);
            let next = next.and_then(|place| url.join(place.to_str().ok()?).ok());
            let Some(next) = next else { return Ok(None) };
            if !same_origin(&next, &url) {
                return Ok(Some(next));
            }
            url = next;
        }
        Ok(None)
    }
}
