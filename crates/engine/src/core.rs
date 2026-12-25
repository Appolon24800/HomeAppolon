//! Reads and writes against one server, and what every other part shares.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use bytes::Bytes;
use futures::FutureExt;
use futures::channel::mpsc;
use futures::future::{BoxFuture, WeakShared};
use http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use model::{
    Error, Event, Loaded, Method, Platform, Policy, RawGet, RawLoaded, RawWrite, Result, ServerId,
};
use tokio::sync::{Notify, Semaphore, watch};
use url::Url;

use crate::accounts::Accounts;
use crate::address::{is_below, join, same_origin};
use crate::homer::Homer;
use crate::images::Images;
use crate::live::Live;
use crate::lock;
use crate::net::{Failure, Hop, Net, Reply, Request, Route, Via};
use crate::queue::Queue;
use crate::renew::{Asker, Renewals};
use crate::secrets::{Secrets, base64_encode, random_id};
use crate::state::{ProxyKind, StateFile, StoredProxy};
use crate::store::{Cache, Stored, Work};

/// What tests replace.
#[derive(Clone)]
pub struct Options {
    pub clock: Arc<dyn Fn() -> SystemTime + Send + Sync>,
    pub dashboard_url: String,
    pub pocket_id_url: String,
    /// The first pause between tries. Later ones are longer.
    pub pause: Duration,
    /// How long most answers may take to start.
    pub wait: Duration,
    /// How long live updates are gathered before they are announced.
    pub gather: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            clock: Arc::new(SystemTime::now),
            dashboard_url: "https://home.appolon.dev/assets/config.yml".into(),
            pocket_id_url: "https://auth.appolon.dev".into(),
            pause: Duration::from_millis(400),
            wait: Duration::from_secs(30),
            gather: Duration::from_millis(300),
        }
    }
}

/// The most bytes an answer may have.
pub const ANSWER_LIMIT: usize = 64 * 1024 * 1024;
const USER_AGENT: &str = "HomelabArr/2.0 (android)";
const HOPS: usize = 5;

type Flight = futures::future::Shared<BoxFuture<'static, Result<RawLoaded>>>;
type FlightKey = (ServerId, String);

/// How many requests a server gets at once. Searches run for a minute, so they have their own.
struct Gate {
    quick: Arc<Semaphore>,
    slow: Arc<Semaphore>,
    /// Changes reach a server one after the other.
    writes: Arc<tokio::sync::Mutex<()>>,
}

/// Which stored answers became old lately, for requests that were already on their way.
#[derive(Default)]
struct Expiries {
    count: u64,
    recent: VecDeque<(u64, ServerId, String)>,
}

/// A server with everything a request to it needs.
#[derive(Clone)]
pub struct Target {
    pub id: ServerId,
    pub app: model::AppType,
    pub base: Url,
    pub route: Route,
    pub key: String,
    pub login: Option<(String, String)>,
    /// The server's revision and that of the global proxy.
    pub revision: (u64, u64),
}

pub struct Core {
    pub platform: Arc<dyn Platform>,
    pub options: Options,
    pub net: Net,
    pub secrets: Arc<Secrets>,
    pub state: StateFile,
    pub cache: Cache,
    pub work: Work,
    pub queue: Queue,
    pub images: Images,
    pub homer: Homer,
    pub accounts: Accounts,
    pub live: Live,
    pub renewals: Renewals,
    pub visible: watch::Sender<bool>,
    /// Wakes the task that sends waiting changes.
    pub kick: Notify,
    online: AtomicBool,
    listeners: Mutex<Vec<mpsc::UnboundedSender<Event>>>,
    gates: Mutex<HashMap<ServerId, Arc<Gate>>>,
    targets: Mutex<HashMap<ServerId, Arc<Target>>>,
    flights: Mutex<HashMap<FlightKey, (u64, WeakFlight)>>,
    expiries: Mutex<Expiries>,
    turns: AtomicU64,
    /// The web view's cookies for each server, for a moment, because asking wakes the web view.
    cookies: Mutex<HashMap<String, (Instant, Vec<String>)>>,
}

type WeakFlight = WeakShared<BoxFuture<'static, Result<RawLoaded>>>;

/// Runs blocking work on the engine's own threads.
pub async fn blocking<T: Send + 'static>(
    job: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    match tokio::task::spawn_blocking(job).await {
        Ok(result) => result,
        Err(_) => Err(Error::Cancelled),
    }
}

/// The name a stored answer has.
fn name_of(request: &RawGet) -> String {
    let mut name = request.path.clone();
    for (at, (key, value)) in request.query.iter().enumerate() {
        name.push(if at == 0 { '?' } else { '&' });
        name.push_str(&api::segment(key));
        name.push('=');
        name.push_str(&api::segment(value));
    }
    name
}

/// Requests that make a server ask others.
fn is_slow(path: &str) -> bool {
    let slow = [
        "/release",
        "/lookup",
        "/search",
        "/manualimport",
        "/test",
        "/testall",
    ];
    slow.iter().any(|end| path.ends_with(end))
        || path.contains("/lookup/")
        || path.contains("/action/")
        || path.starts_with("api/providers/")
        || path.ends_with("importlist/movie")
}

impl Core {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        platform: Arc<dyn Platform>,
        options: Options,
        secrets: Arc<Secrets>,
        state: StateFile,
        cache: Cache,
        work: Work,
        queue: Queue,
        images: Images,
    ) -> Self {
        Self {
            online: AtomicBool::new(platform.is_online()),
            platform,
            options,
            net: Net::default(),
            secrets,
            state,
            cache,
            work,
            queue,
            images,
            homer: Homer::default(),
            accounts: Accounts::default(),
            live: Live::default(),
            renewals: Renewals::default(),
            visible: watch::channel(false).0,
            kick: Notify::new(),
            listeners: Mutex::default(),
            gates: Mutex::default(),
            targets: Mutex::default(),
            flights: Mutex::default(),
            expiries: Mutex::default(),
            turns: AtomicU64::new(0),
            cookies: Mutex::default(),
        }
    }

    pub fn now(&self) -> SystemTime {
        (self.options.clock)()
    }

    pub fn now_ms(&self) -> i64 {
        millis(self.now())
    }

    pub fn listen(&self) -> mpsc::UnboundedReceiver<Event> {
        let (sender, receiver) = mpsc::unbounded();
        lock(&self.listeners).push(sender);
        receiver
    }

    pub fn emit(&self, event: Event) {
        lock(&self.listeners).retain(|listener| listener.unbounded_send(event.clone()).is_ok());
    }

    /// Asks the system, and tells everyone when the answer changed.
    pub fn check_online(&self) -> bool {
        let online = self.platform.is_online();
        if self.online.swap(online, Ordering::SeqCst) != online {
            self.net.reset();
            self.emit(Event::Connectivity { online });
            if online {
                self.queue.hurry();
                self.kick.notify_one();
                self.live.hurry();
            }
        }
        online
    }

    fn gate(&self, id: &ServerId) -> Arc<Gate> {
        let mut gates = lock(&self.gates);
        gates
            .entry(id.clone())
            .or_insert_with(|| {
                Arc::new(Gate {
                    quick: Arc::new(Semaphore::new(6)),
                    slow: Arc::new(Semaphore::new(2)),
                    writes: Arc::default(),
                })
            })
            .clone()
    }

    pub fn write_gate(&self, id: &ServerId) -> Arc<tokio::sync::Mutex<()>> {
        self.gate(id).writes.clone()
    }

    /// Which revision a server has now, or `None` when it is gone.
    pub fn revision(&self, id: &ServerId) -> Option<(u64, u64)> {
        self.state.read(|state| {
            state
                .server(id)
                .map(|server| (server.revision, state.revision))
        })
    }

    /// Turns a stored proxy into a way to connect. Fails closed: a proxy that cannot be used
    /// never leads to a direct connection.
    pub fn via(&self, proxy: &StoredProxy) -> Result<Via> {
        let hop = || -> Result<Hop> {
            if proxy.host.is_empty() || proxy.port == 0 {
                return Err(Error::Proxy);
            }
            let password = match &proxy.password {
                Some(password) => self.secrets.open(password)?,
                None => String::new(),
            };
            Ok(Hop {
                host: proxy.host.clone(),
                port: proxy.port,
                login: proxy.user.clone().map(|user| (user, password)),
            })
        };
        Ok(match proxy.kind {
            ProxyKind::Direct => Via::Direct,
            ProxyKind::Http => Via::Http(hop()?),
            ProxyKind::Socks5 => Via::Socks(hop()?),
            ProxyKind::Orbot if self.platform.has_orbot() => Via::Socks(Hop {
                host: "127.0.0.1".into(),
                port: 9050,
                login: None,
            }),
            ProxyKind::Orbot => return Err(Error::Invalid("Orbot is not installed".into())),
        })
    }

    /// The route for what belongs to no server: the dashboard, its icons and accounts.
    pub async fn global_route(self: &Arc<Self>) -> Result<Route> {
        let core = self.clone();
        blocking(move || {
            let proxy = core.state.read(|state| state.proxy.clone());
            Ok(Route {
                via: core.via(&proxy)?,
                trust: model::Trust::System,
            })
        })
        .await
    }

    pub async fn target(self: &Arc<Self>, id: &ServerId) -> Result<Arc<Target>> {
        let gone = || Error::Invalid("This server was removed".into());
        let revision = self.revision(id).ok_or_else(gone)?;
        if let Some(target) = lock(&self.targets).get(id)
            && target.revision == revision
        {
            return Ok(target.clone());
        }
        let core = self.clone();
        let id = id.clone();
        blocking(move || {
            let (server, global, revision) = core
                .state
                .read(|state| {
                    let server = state.server(&id)?.clone();
                    let revision = (server.revision, state.revision);
                    Some((server, state.proxy.clone(), revision))
                })
                .ok_or_else(gone)?;
            let open = |value: &Option<String>| match value {
                Some(value) => core.secrets.open(value).map(Some),
                None => Ok(None),
            };
            let password = open(&server.basic_password)?.unwrap_or_default();
            let target = Arc::new(Target {
                base: Url::parse(&format!("{}/", server.base_url))
                    .map_err(|_| Error::Invalid("The address is not valid".into()))?,
                app: server.app,
                route: Route {
                    via: core.via(server.proxy.as_ref().unwrap_or(&global))?,
                    trust: (&server.trust).into(),
                },
                key: open(&server.api_key)?.unwrap_or_default(),
                login: server.basic_user.map(|user| (user, password)),
                revision,
                id: id.clone(),
            });
            lock(&core.targets).insert(id, target.clone());
            Ok(target)
        })
        .await
    }

    /// The headers a request to a server's own address carries.
    pub async fn identity(&self, target: &Target, url: &Url) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(header::USER_AGENT, HeaderValue::from_static(USER_AGENT));
        if !is_below(url, &target.base) {
            return headers;
        }
        let mut secret = |name: HeaderName, text: &str| {
            if let Ok(mut value) = HeaderValue::from_str(text) {
                value.set_sensitive(true);
                headers.insert(name, value);
            }
        };
        if !target.key.is_empty() {
            secret(HeaderName::from_static("x-api-key"), &target.key);
        }
        if let Some((user, password)) = &target.login {
            let login = base64_encode(format!("{user}:{password}").as_bytes());
            secret(header::AUTHORIZATION, &format!("Basic {login}"));
        }
        // Servers behind Pocket ID accept the session of the web view.
        let cookies = self.cookies_for(target.base.as_str()).await;
        if !cookies.is_empty() {
            secret(header::COOKIE, &cookies.join("; "));
        }
        headers
    }

    async fn cookies_for(&self, base: &str) -> Vec<String> {
        if let Some((asked, cookies)) = lock(&self.cookies).get(base)
            && asked.elapsed() < Duration::from_secs(5)
        {
            return cookies.clone();
        }
        let cookies = self.platform.web_cookies(base);
        let cookies = tokio::time::timeout(Duration::from_secs(2), cookies).await;
        let cookies = cookies.unwrap_or_default();
        lock(&self.cookies).insert(base.to_owned(), (Instant::now(), cookies.clone()));
        cookies
    }

    /// Asks the web view again, after someone may have signed in there.
    pub fn forget_cookies(&self) {
        lock(&self.cookies).clear();
    }

    /// Sends a request and follows redirects that stay on the same origin. The key and login go
    /// only to addresses below the server's own.
    pub async fn call(
        &self,
        target: &Target,
        method: Method,
        url: Url,
        body: Option<(HeaderValue, Bytes)>,
        wait: Duration,
    ) -> Result<Reply, Failure> {
        let mut url = url;
        let mut method = to_http(method);
        let mut body = body;
        for _ in 0..=HOPS {
            let mut headers = self.identity(target, &url).await;
            headers.insert(
                header::ACCEPT,
                HeaderValue::from_static("application/json, */*;q=0.5"),
            );
            if let Some((kind, _)) = &body {
                headers.insert(header::CONTENT_TYPE, kind.clone());
            }
            let request = Request {
                method: method.clone(),
                url: url.clone(),
                headers,
                body: body
                    .as_ref()
                    .map(|(_, body)| body.clone())
                    .unwrap_or_default(),
                wait,
                limit: ANSWER_LIMIT,
            };
            let reply = self.net.send(&target.route, request).await?;
            if !reply.status.is_redirection() || reply.status == StatusCode::NOT_MODIFIED {
                return Ok(reply);
            }
            let next = reply
                .headers
                .get(header::LOCATION)
                .and_then(|place| url.join(place.to_str().ok()?).ok());
            let sent = |error| Err(Failure { error, sent: false });
            let Some(next) = next else {
                return sent(Error::Unexpected {
                    detail: "a redirect without an address".into(),
                });
            };
            if !same_origin(&next, &url) {
                return sent(elsewhere(&url, &next));
            }
            // 307 and 308 repeat the request. The others ask for a page, which answers a read
            // and means a login for a change.
            let keeps = matches!(
                reply.status,
                StatusCode::TEMPORARY_REDIRECT | StatusCode::PERMANENT_REDIRECT
            );
            if !keeps && method != http::Method::GET {
                return sent(Error::Unauthorized);
            }
            if !keeps {
                method = http::Method::GET;
                body = None;
            }
            url = next;
        }
        Err(Failure {
            error: Error::Unexpected {
                detail: "too many redirects".into(),
            },
            sent: false,
        })
    }

    pub fn stored(&self, id: &ServerId, name: &str) -> Option<(RawLoaded, bool)> {
        let Stored {
            body,
            fetched,
            stale,
        } = self.cache.get(id, name)?;
        let loaded = Loaded {
            value: Arc::from(body),
            fetched_at: SystemTime::UNIX_EPOCH + Duration::from_millis(fetched.max(0) as u64),
            stale: None,
        };
        Some((loaded, stale))
    }

    pub async fn get(self: Arc<Self>, request: RawGet, policy: Policy) -> Result<RawLoaded> {
        let asker = match policy {
            Policy::Refresh => Asker::User,
            _ => Asker::Page,
        };
        self.read(request, policy, asker).await
    }

    pub async fn read(
        self: Arc<Self>,
        request: RawGet,
        policy: Policy,
        asker: Asker,
    ) -> Result<RawLoaded> {
        let name = name_of(&request);
        let look = {
            let (core, id, name) = (self.clone(), request.server.clone(), name.clone());
            move || {
                let (core, id, name) = (core.clone(), id.clone(), name.clone());
                blocking(move || Ok(core.stored(&id, &name)))
            }
        };
        let mut kept = None;
        if policy != Policy::Refresh {
            kept = look().await?;
        }
        match (policy, &kept) {
            (Policy::Stored, _) => {
                return kept.map(|(loaded, _)| loaded).ok_or(Error::NotFound);
            }
            (Policy::Fresh, Some((loaded, false))) => {
                // An age below zero means that the clock was moved back, and says nothing.
                let age = self.now().duration_since(loaded.fetched_at);
                if age.is_ok_and(|age| age < request.ttl) {
                    return Ok(loaded.clone());
                }
            }
            _ => {}
        }
        let since = Instant::now();
        let mut answer = self.join_flight(request.clone(), name.clone()).await;
        if matches!(answer, Err(Error::Unauthorized))
            && self.renew(&request.server, since, asker).await
        {
            answer = self.join_flight(request, name).await;
        }
        let error = match answer {
            Ok(loaded) => return Ok(loaded),
            Err(error) => error,
        };
        if error == Error::Cancelled {
            return Err(error);
        }
        if policy == Policy::Refresh {
            kept = look().await?;
        }
        match kept {
            Some((mut loaded, _)) => {
                loaded.stale = Some(error);
                Ok(loaded)
            }
            None => Err(error),
        }
    }

    /// Shares the request with everyone who asks for the same thing meanwhile, unless a change
    /// made its answer old before it arrived.
    fn join_flight(self: &Arc<Self>, request: RawGet, name: String) -> Flight {
        let key = (request.server.clone(), name.clone());
        let mut flights = lock(&self.flights);
        if let Some((start, flight)) = flights.get(&key)
            && !self.expired_since(*start, &request.server, &request.path)
            && let Some(flight) = flight.upgrade()
            && flight.peek().is_none()
        {
            return flight;
        }
        let start = lock(&self.expiries).count;
        let core = self.clone();
        let flight: Flight = async move { core.fetch(request, name, start).await }
            .boxed()
            .shared();
        flights.retain(|_, (_, flight)| flight.upgrade().is_some());
        if let Some(weak) = flight.downgrade() {
            flights.insert(key, (start, weak));
        }
        flight
    }

    async fn fetch(
        self: Arc<Self>,
        request: RawGet,
        name: String,
        start: u64,
    ) -> Result<RawLoaded> {
        let target = self.target(&request.server).await?;
        let url = join(&target.base_text(), &request.path, &request.query)?;
        let slow = is_slow(&request.path);
        let wait = if slow {
            self.options.wait * 6
        } else {
            self.options.wait
        };
        let gate = self.gate(&request.server);
        let permits = if slow { &gate.slow } else { &gate.quick };
        let permit = permits.clone().acquire_owned().await;
        let mut pause = self.options.pause;
        let mut tries = 0;
        let reply = loop {
            tries += 1;
            let result = self
                .call(&target, Method::Get, url.clone(), None, wait)
                .await;
            if self.revision(&target.id) != Some(target.revision) {
                return Err(Error::Cancelled);
            }
            let (error, after) = match result {
                Ok(reply) if reply.status.is_success() => break reply,
                Ok(reply) => (rejection(&reply, &target.key), retry_after(&reply)),
                Err(failure) => (failure.error, None),
            };
            let again = match &error {
                Error::Offline => true,
                Error::Rejected { status, .. } => matches!(status, 429 | 502..=504),
                _ => false,
            };
            let short = after.is_none_or(|after| after <= Duration::from_secs(5));
            if tries == 3 || !again || !short || !self.platform.is_online() {
                return Err(error);
            }
            tokio::time::sleep(after.unwrap_or(pause)).await;
            pause *= 3;
        };
        drop(permit);
        blocking(move || {
            let body = readable(&reply, request.text)?;
            let fetched = self.now();
            let stored = Stored {
                stale: self.expired_since(start, &request.server, &request.path),
                fetched: millis(fetched),
                body,
            };
            // Checked under no lock: an edit after this point empties the store itself.
            if self.revision(&target.id) != Some(target.revision) {
                return Err(Error::Cancelled);
            }
            // A full disk costs the offline copy, not the answer.
            if let Err(error) = self
                .cache
                .put(&request.server, &request.path, &name, &stored)
            {
                log::warn!("an answer was not stored: {error}");
            }
            Ok(Loaded {
                value: Arc::from(stored.body),
                fetched_at: fetched,
                stale: None,
            })
        })
        .await
    }

    fn expired_since(&self, start: u64, id: &ServerId, path: &str) -> bool {
        let expiries = lock(&self.expiries);
        let forgotten = expiries
            .recent
            .front()
            .is_some_and(|(at, ..)| *at > start + 1);
        expiries.count > start
            && (forgotten
                || expiries.recent.iter().any(|(at, server, prefix)| {
                    *at > start && server == id && path.starts_with(prefix.as_str())
                }))
    }

    /// Makes stored answers old and tells the screens.
    pub async fn expire(self: &Arc<Self>, id: &ServerId, prefixes: Vec<String>) {
        let mut seen = HashSet::new();
        let prefixes: Vec<String> = prefixes
            .into_iter()
            .filter(|prefix| seen.insert(prefix.clone()))
            .collect();
        {
            let mut expiries = lock(&self.expiries);
            for prefix in &prefixes {
                expiries.count += 1;
                let count = expiries.count;
                expiries
                    .recent
                    .push_back((count, id.clone(), prefix.clone()));
                if expiries.recent.len() > 512 {
                    expiries.recent.pop_front();
                }
            }
        }
        let (core, server, all) = (self.clone(), id.clone(), prefixes.clone());
        let stored = blocking(move || {
            all.iter()
                .try_for_each(|prefix| core.cache.expire(&server, prefix))
        });
        if let Err(error) = stored.await {
            log::warn!("old answers were not marked: {error}");
        }
        for path in prefixes {
            self.emit(Event::Changed {
                server: id.clone(),
                path,
            });
        }
    }

    /// Sends one change now. Its answer makes other answers old.
    pub async fn perform(self: &Arc<Self>, write: &RawWrite) -> Result<Arc<[u8]>, Failure> {
        let since = Instant::now();
        match self.attempt(write).await {
            // A refused change was not made.
            Err(failure)
                if failure.error == Error::Unauthorized
                    && self.renew(&write.server, since, Asker::Page).await =>
            {
                self.attempt(write).await
            }
            other => other,
        }
    }

    async fn attempt(self: &Arc<Self>, write: &RawWrite) -> Result<Arc<[u8]>, Failure> {
        let target = self.target(&write.server).await.map_err(Failure::unsent)?;
        let url = join(&target.base_text(), &write.path, &write.query).map_err(Failure::unsent)?;
        let body = match (&write.upload, &write.body) {
            (Some(upload), _) => Some(multipart(upload.clone()).await.map_err(Failure::unsent)?),
            (None, Some(body)) => {
                let kind = HeaderValue::from_static("application/json");
                Some((kind, Bytes::from(body.clone())))
            }
            (None, None) => None,
        };
        let wait = self.options.wait * if is_slow(&write.path) { 6 } else { 2 };
        let result = self.call(&target, write.method, url, body, wait).await;
        let reply = match result {
            Ok(reply) if reply.status.is_success() => reply,
            Ok(reply) => {
                // A gateway gives up on a server that may still finish.
                let sent = matches!(reply.status.as_u16(), 502 | 504);
                let error = rejection(&reply, &target.key);
                return Err(Failure { error, sent });
            }
            Err(failure) => {
                if failure.sent {
                    // Whatever happened, the stored answers may be old now.
                    self.expire(&write.server, write.invalidates.clone()).await;
                }
                return Err(failure);
            }
        };
        // A login page also answers with success.
        let login = looks_like_page(&reply) && !write.path.contains("log/file");
        if login {
            return Err(Failure::unsent(Error::Unauthorized));
        }
        self.expire(&write.server, write.invalidates.clone()).await;
        Ok(Arc::from(strip_bom(&reply.body)))
    }

    /// Forgets what belongs to a server's old connection.
    pub fn drop_target(&self, id: &ServerId) {
        lock(&self.targets).remove(id);
        lock(&self.flights).retain(|(server, _), _| server != id);
    }

    pub fn drop_targets(&self) {
        lock(&self.targets).clear();
        lock(&self.flights).clear();
    }

    /// A number from 0 to 1 that differs each time, so that retries spread out.
    pub fn jitter(&self) -> f64 {
        let turn = self.turns.fetch_add(1, Ordering::Relaxed);
        let [byte, _] = crate::secrets::random::<2>().unwrap_or([turn as u8, 0]);
        f64::from(byte) / 255.0
    }

    pub fn new_id(&self) -> Result<String> {
        random_id()
    }
}

impl Target {
    pub fn base_text(&self) -> String {
        self.base.as_str().trim_end_matches('/').to_owned()
    }
}

pub fn millis(time: SystemTime) -> i64 {
    match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(since) => i64::try_from(since.as_millis()).unwrap_or(i64::MAX),
        Err(_) => 0,
    }
}

fn to_http(method: Method) -> http::Method {
    match method {
        Method::Get => http::Method::GET,
        Method::Post => http::Method::POST,
        Method::Put => http::Method::PUT,
        Method::Delete => http::Method::DELETE,
        Method::Patch => http::Method::PATCH,
    }
}

/// What it means that a server sends its reader to another origin.
fn elsewhere(from: &Url, to: &Url) -> Error {
    if from.host() == to.host() {
        // Without the query, which may hold a token.
        let place = format!("{}://{}", to.scheme(), to.authority());
        return Error::Invalid(format!(
            "The server has moved to {place}. Change its address."
        ));
    }
    Error::Unauthorized
}

fn strip_bom(body: &[u8]) -> &[u8] {
    body.strip_prefix(b"\xef\xbb\xbf").unwrap_or(body)
}

pub fn looks_like_page(reply: &Reply) -> bool {
    let start = strip_bom(&reply.body).trim_ascii_start();
    let start = start.get(..14).unwrap_or(start).to_ascii_lowercase();
    start.starts_with(b"<!doctype html") || start.starts_with(b"<html")
}

/// The body to store: whole JSON, or a JSON string for a text answer.
fn readable(reply: &Reply, text: bool) -> Result<Vec<u8>> {
    let body = strip_bom(&reply.body);
    if text {
        let text = String::from_utf8_lossy(body);
        return serde_json::to_vec(&text).map_err(|error| Error::Unexpected {
            detail: error.to_string(),
        });
    }
    if looks_like_page(reply) {
        return Err(Error::Unexpected {
            detail: "a web page instead of data".into(),
        });
    }
    if reply.status == StatusCode::NO_CONTENT {
        return Ok(b"null".to_vec());
    }
    // Broken data must not replace good stored data.
    match serde_json::from_slice::<serde::de::IgnoredAny>(body) {
        Ok(_) => Ok(body.to_vec()),
        Err(error) if error.is_eof() && !body.trim_ascii().is_empty() => Err(Error::Unexpected {
            detail: "the answer ends too early".into(),
        }),
        Err(_) => Err(Error::Unexpected {
            detail: "the answer is not JSON".into(),
        }),
    }
}

fn retry_after(reply: &Reply) -> Option<Duration> {
    let text = reply.headers.get(header::RETRY_AFTER)?.to_str().ok()?;
    text.trim().parse().ok().map(Duration::from_secs)
}

/// Turns an error status into something to show, with the server's own words when it sent some.
pub fn rejection(reply: &Reply, key: &str) -> Error {
    let status = reply.status.as_u16();
    match status {
        401 => return Error::Unauthorized,
        404 => return Error::NotFound,
        _ => {}
    }
    let said = (!looks_like_page(reply))
        .then(|| server_words(strip_bom(&reply.body)))
        .flatten()
        // An error text may quote the request with its key.
        .filter(|text| key.is_empty() || !text.contains(key));
    let message = said.unwrap_or_else(|| {
        let text = match status {
            400 | 422 => "The server did not accept this",
            403 => "The server denies access to this",
            409 => "This conflicts with the server's current state",
            413 => "The server finds this too large",
            429 => "The server asks to wait before trying again",
            502 | 504 => "The proxy in front of the server cannot reach it",
            503 => "The server is not ready",
            500.. => "The server reports an error",
            _ => return format!("The server answered with status {status}"),
        };
        text.to_owned()
    });
    Error::Rejected { status, message }
}

/// The explanation in an error body: a list of validation failures, or one message.
fn server_words(body: &[u8]) -> Option<String> {
    use serde_json::Value;
    let text = |value: &Value| {
        let text = value.as_str()?.trim();
        (!text.is_empty()).then(|| text.to_owned())
    };
    let from_object = |value: &Value| {
        ["errorMessage", "message", "error", "title"]
            .iter()
            .find_map(|name| text(value.get(name)?))
    };
    let mut words: Vec<String> = match serde_json::from_slice::<Value>(body).ok()? {
        Value::Array(all) => all
            .iter()
            .filter_map(|one| from_object(one).or_else(|| text(one)))
            .collect(),
        value @ Value::Object(_) => match value.get("errors") {
            Some(Value::Object(errors)) => errors
                .values()
                .flat_map(|list| list.as_array().into_iter().flatten().filter_map(text))
                .collect(),
            _ => from_object(&value).into_iter().collect(),
        },
        value => text(&value).into_iter().collect(),
    };
    words.dedup();
    let mut joined = words.join("\n");
    if let Some((at, _)) = joined.char_indices().nth(400) {
        joined.truncate(at);
        joined.push_str("...");
    }
    (!joined.is_empty()).then_some(joined)
}

/// The largest file that can be uploaded.
const UPLOAD_LIMIT: u64 = 64 * 1024 * 1024;

async fn multipart(upload: model::Upload) -> Result<(HeaderValue, Bytes)> {
    blocking(move || {
        let size = std::fs::metadata(&upload.path).map(|file| file.len());
        if size.is_ok_and(|size| size > UPLOAD_LIMIT) {
            return Err(Error::Invalid("The file is too large".into()));
        }
        let file = std::fs::read(&upload.path)
            .map_err(|_| Error::Invalid("The file can no longer be read".into()))?;
        let boundary = random_id()?;
        let clean = |text: &str| -> String {
            text.chars()
                .map(|letter| match letter {
                    '"' | '\r' | '\n' | '\\' => '_',
                    letter => letter,
                })
                .collect()
        };
        let mut body = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"; filename=\"{}\"\r\n\
             Content-Type: application/octet-stream\r\n\r\n",
            clean(&upload.field),
            clean(&upload.file_name)
        )
        .into_bytes();
        body.extend_from_slice(&file);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let kind = HeaderValue::from_str(&format!("multipart/form-data; boundary={boundary}"))
            .map_err(|error| Error::Invalid(error.to_string()))?;
        Ok((kind, body.into()))
    })
    .await
}
