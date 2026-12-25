//! An engine and a platform in memory, for the desktop preview and for tests. It answers like
//! real servers, and can be slow, offline, failing, empty or very large.

mod bazarr;
mod media;
mod pictures;
mod prowlarr;
mod settings;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use futures::channel::{mpsc, oneshot};
use model::*;

use crate::Services;

#[derive(Clone, Debug)]
pub struct Options {
    /// How long each answer takes.
    pub delay: Duration,
    /// No server can be reached. What was stored before still answers.
    pub offline: bool,
    /// Nothing is stored, as after an install.
    pub nothing_stored: bool,
    /// Every server refuses.
    pub failing: Option<Error>,
    /// Servers without any content.
    pub empty: bool,
    /// How many movies, series and artists there are.
    pub items: usize,
    pub no_servers: bool,
    pub signed_out: bool,
    /// Whether the phone has a passkey app that answers.
    pub passkey: bool,
    pub theme: ThemeSource,
    pub system_colors: bool,
    pub font_scale: f32,
    pub cutouts: Vec<[f32; 4]>,
    /// Runs all work at once on the caller's thread, for tests.
    pub inline: bool,
    pub files: PathBuf,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            delay: Duration::ZERO,
            offline: false,
            nothing_stored: false,
            failing: None,
            empty: false,
            items: 60,
            no_servers: false,
            signed_out: false,
            passkey: false,
            theme: ThemeSource::Homer,
            system_colors: true,
            font_scale: 1.,
            cutouts: Vec::new(),
            inline: false,
            files: std::env::temp_dir().join(format!("homelab-demo-{}", std::process::id())),
        }
    }
}

struct State {
    options: Options,
    servers: Vec<Server>,
    queue: Vec<QueuedWrite>,
    /// The requests of the queue by their ids there.
    requests: Vec<(String, RawWrite)>,
    favorites: Vec<String>,
    settings: Settings,
    accounts: Vec<Account>,
    media: media::Media,
    /// Every write, for tests.
    writes: Vec<RawWrite>,
    visible: bool,
    /// Reads that wait for a test to let them through.
    gate: Option<Vec<(RawGet, oneshot::Sender<()>)>>,
    listeners: Vec<mpsc::UnboundedSender<Event>>,
}

#[derive(Clone)]
pub struct Demo(Arc<Mutex<State>>);

fn server(id: &str, app: AppType, name: &str, url: &str) -> Server {
    Server {
        id: ServerId(id.to_owned()),
        app,
        name: name.to_owned(),
        base_url: url.to_owned(),
        basic_user: None,
        has_basic_password: false,
        proxy: None,
        trust: Trust::System,
        notifications: NotificationChannels::default(),
        revision: 1,
    }
}

impl Demo {
    pub fn new(options: Options) -> Self {
        let servers = match options.no_servers {
            true => Vec::new(),
            false => vec![
                server(
                    "radarr",
                    AppType::Radarr,
                    "Radarr",
                    "http://192.168.1.10:7878",
                ),
                server(
                    "sonarr",
                    AppType::Sonarr,
                    "Sonarr",
                    "http://192.168.1.10:8989",
                ),
                server(
                    "lidarr",
                    AppType::Lidarr,
                    "Lidarr",
                    "http://192.168.1.10:8686",
                ),
                server(
                    "prowlarr",
                    AppType::Prowlarr,
                    "Prowlarr",
                    "http://192.168.1.10:9696",
                ),
                server(
                    "bazarr",
                    AppType::Bazarr,
                    "Bazarr",
                    "http://192.168.1.10:6767",
                ),
            ],
        };
        let account = |id: &str, name: &str, mail: &str, active: bool| Account {
            id: id.to_owned(),
            username: name.to_lowercase().replace(' ', "."),
            email: Some(mail.to_owned()),
            display_name: Some(name.to_owned()),
            picture: active.then(|| format!("https://auth.example.org/{id}.png")),
            is_admin: active,
            active,
            expired: false,
        };
        let queued = |id: &str, server: &str, text: &str, failed: bool| QueuedWrite {
            id: id.to_owned(),
            server: ServerId(server.to_owned()),
            description: text.to_owned(),
            queued_at: SystemTime::now() - Duration::from_secs(if failed { 7200 } else { 240 }),
            attempts: if failed { 5 } else { 1 },
            last_error: failed.then(|| "The server refused the API key or login".to_owned()),
            failed,
        };
        let queue = match options.offline {
            true => vec![
                queued("1", "radarr", "Monitor Dune: Part Two (2024)", false),
                queued("2", "sonarr", "Search for The Bear, season 3", false),
                queued("3", "lidarr", "Delete Random Access Memories", true),
            ],
            false => Vec::new(),
        };
        Self(Arc::new(Mutex::new(State {
            servers,
            requests: queue
                .iter()
                .filter(|write| !write.failed)
                .map(|write| {
                    let (path, body) = match write.server.0.as_str() {
                        "sonarr" => ("api/v3/command", "{\"seriesIds\":[1]}"),
                        _ => ("api/v3/movie/editor", "{\"movieIds\":[1]}"),
                    };
                    let mut request =
                        Write::<()>::new(&write.server, Method::Put, path, &write.description).raw;
                    request.body = Some(body.to_owned());
                    (write.id.clone(), request)
                })
                .collect(),
            queue,
            favorites: vec![
                "https://jellyfin.example.org".to_owned(),
                "https://radarr.example.org".to_owned(),
            ],
            settings: Settings {
                theme: options.theme,
                pocket_id_url: None,
                proxy: Proxy::Direct,
                notifications: true,
                app_lock: false,
            },
            accounts: match options.signed_out {
                true => Vec::new(),
                false => vec![
                    account("a", "Ada Lovelace", "ada@example.org", true),
                    account("b", "Media", "media@example.org", false),
                ],
            },
            media: media::Media::new(if options.empty { 0 } else { options.items }),
            options,
            writes: Vec::new(),
            visible: false,
            gate: None,
            listeners: Vec::new(),
        })))
    }

    pub fn services(&self) -> Services {
        Services {
            client: Client::new(Arc::new(self.clone())),
            platform: Arc::new(self.clone()),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes how it behaves from now on.
    pub fn set(&self, change: impl FnOnce(&mut Options)) {
        change(&mut self.state().options);
    }

    pub fn emit(&self, event: Event) {
        self.state()
            .listeners
            .retain(|listener| listener.unbounded_send(event.clone()).is_ok());
    }

    /// The device went online or offline.
    pub fn set_online(&self, online: bool) {
        self.set(|options| options.offline = !online);
        self.emit(Event::Connectivity { online });
    }

    /// From now on reads wait until [`Demo::release`].
    pub fn hold(&self) {
        self.state().gate = Some(Vec::new());
    }

    /// Lets the held reads through whose path contains `path`.
    pub fn release(&self, path: &str) -> usize {
        let mut state = self.state();
        let Some(gate) = &mut state.gate else {
            return 0;
        };
        let (free, held): (Vec<_>, Vec<_>) = std::mem::take(gate)
            .into_iter()
            .partition(|(get, _)| get.path.contains(path));
        *gate = held;
        let count = free.len();
        drop(state);
        for (_, sender) in free {
            sender.send(()).ok();
        }
        count
    }

    /// Lets the read that waits longest through, whoever still wants it.
    pub fn release_first(&self) {
        let first = match &mut self.state().gate {
            Some(gate) if !gate.is_empty() => Some(gate.remove(0)),
            _ => None,
        };
        if let Some((_, sender)) = first {
            sender.send(()).ok();
        }
    }

    pub fn held(&self) -> usize {
        self.state().gate.as_ref().map_or(0, Vec::len)
    }

    pub fn edit_servers(&self, edit: impl FnOnce(&mut Vec<Server>)) {
        edit(&mut self.state().servers);
    }

    /// What the interface last said about being on screen.
    pub fn visible(&self) -> bool {
        self.state().visible
    }

    pub fn writes(&self) -> Vec<RawWrite> {
        self.state().writes.clone()
    }

    fn later<T: Send + 'static>(
        &self,
        answer: impl FnOnce(&mut State) -> Result<T> + Send + 'static,
    ) -> BoxFuture<Result<T>> {
        let this = self.clone();
        let wait = self.wait();
        Box::pin(async move {
            wait.await;
            answer(&mut this.state())
        })
    }

    fn wait(&self) -> BoxFuture<()> {
        let delay = self.state().options.delay;
        if delay.is_zero() {
            return Box::pin(async {});
        }
        let (sender, receiver) = oneshot::channel();
        std::thread::spawn(move || {
            std::thread::sleep(delay);
            sender.send(()).ok();
        });
        Box::pin(async move {
            receiver.await.ok();
        })
    }
}

fn reachable(options: &Options) -> Result<()> {
    match &options.failing {
        _ if options.offline => Err(Error::Offline),
        Some(error) => Err(error.clone()),
        None => Ok(()),
    }
}

fn dashboard(offline: bool) -> Dashboard {
    let service = |name: &str, line: &str, host: &str| Service {
        id: format!("https://{host}.example.org"),
        name: name.to_owned(),
        subtitle: (!line.is_empty()).then(|| line.to_owned()),
        tag: None,
        keywords: None,
        logo: Some(format!("demo:logo/{name}")),
        url: format!("https://{host}.example.org"),
    };
    let group = |name: &str, services: Vec<Service>| ServiceGroup {
        name: name.to_owned(),
        icon: None,
        services,
    };
    let color = |pairs: &[(&str, u32)]| {
        pairs
            .iter()
            .map(|(name, color)| ((*name).to_owned(), color << 8 | 0xff))
            .collect()
    };
    let mut odd = service("Uptime Kuma", "", "status");
    odd.logo = None;
    let mut plain = service("Router", "No address", "router");
    plain.url = String::new();
    Dashboard {
        title: "Homelab".to_owned(),
        subtitle: None,
        groups: vec![
            group(
                "Media",
                vec![
                    service("Jellyfin", "Movies and series", "jellyfin"),
                    service("Navidrome", "Music", "navidrome"),
                    service("Jellyseerr", "Requests", "requests"),
                    service("Immich", "Photos", "photos"),
                ],
            ),
            group(
                "Automation",
                vec![
                    service("Radarr", "Movies", "radarr"),
                    service("Sonarr", "Series", "sonarr"),
                    service("Lidarr", "Music", "lidarr"),
                    service("Prowlarr", "Indexers", "prowlarr"),
                    service("Bazarr", "Subtitles", "bazarr"),
                    service("qBittorrent", "Downloads", "torrents"),
                ],
            ),
            group(
                "Tools",
                vec![
                    service("Vaultwarden", "Passwords", "vault"),
                    service(
                        "Paperless-ngx",
                        "Documents that were scanned, tagged and archived",
                        "paper",
                    ),
                    odd,
                    plain,
                ],
            ),
        ],
        links: vec![Link {
            name: "TrueNAS".to_owned(),
            icon: None,
            url: "https://nas.example.org".to_owned(),
        }],
        light: color(&[
            ("highlight-primary", 0x3367d6),
            ("highlight-secondary", 0x4285f4),
            ("highlight-hover", 0x5a95f5),
            ("background", 0xf5f5f5),
            ("card-background", 0xffffff),
            ("text-title", 0x303030),
            ("text-subtitle", 0x5a5a5a),
            ("text-header", 0xffffff),
            ("link", 0x3273dc),
        ]),
        dark: color(&[
            ("highlight-primary", 0xff1a1a),
            ("highlight-secondary", 0xff1a1a),
            ("highlight-hover", 0xff4d4d),
            ("background", 0x0a0a0a),
            ("card-background", 0x141414),
            ("text-title", 0xeaeaea),
            ("text-subtitle", 0xa8a8a8),
            ("text-header", 0xffffff),
            ("link", 0xff1a1a),
        ]),
        offline,
    }
}

impl Backend for Demo {
    fn events(&self) -> mpsc::UnboundedReceiver<Event> {
        let (sender, receiver) = mpsc::unbounded();
        self.state().listeners.push(sender);
        receiver
    }

    fn offload(&self, job: Box<dyn FnOnce() + Send>) {
        match self.state().options.inline {
            true => {}
            false => {
                std::thread::spawn(job);
                return;
            }
        }
        job();
    }

    fn servers(&self) -> Vec<Server> {
        self.state().servers.clone()
    }

    fn probe(&self, draft: ServerDraft) -> BoxFuture<Result<Probe>> {
        self.later(move |state| {
            reachable(&state.options)?;
            if draft.base_url.contains("selfsigned") && draft.trust == Trust::System {
                return Err(Error::Certificate {
                    fingerprint: Some("5e1f".repeat(16)),
                });
            }
            Ok(Probe {
                app: draft.app,
                version: "6.1.2.10347".to_owned(),
                instance_name: Some(draft.app.name().to_owned()),
            })
        })
    }

    fn save_server(&self, draft: ServerDraft) -> BoxFuture<Result<Server>> {
        let this = self.clone();
        let saved = self.later(move |state| {
            let old = state
                .servers
                .iter()
                .position(|server| Some(&server.id) == draft.id.as_ref());
            let revision = old.map_or(1, |place| state.servers[place].revision + 1);
            let id = draft
                .id
                .unwrap_or_else(|| ServerId(format!("server-{}", state.servers.len() + 1)));
            let server = Server {
                id,
                app: draft.app,
                name: draft.name,
                base_url: draft.base_url,
                has_basic_password: draft.basic_user.is_some(),
                basic_user: draft.basic_user,
                proxy: draft.proxy,
                trust: draft.trust,
                notifications: NotificationChannels::default(),
                revision,
            };
            match old {
                Some(place) => state.servers[place] = server.clone(),
                None => state.servers.push(server.clone()),
            }
            Ok(server)
        });
        Box::pin(async move {
            let server = saved.await?;
            this.emit(Event::Servers);
            Ok(server)
        })
    }

    fn delete_server(&self, id: &ServerId) -> BoxFuture<Result<()>> {
        let (this, id) = (self.clone(), id.clone());
        Box::pin(async move {
            {
                let mut state = this.state();
                state.servers.retain(|server| server.id != id);
                state.queue.retain(|write| write.server != id);
            }
            this.emit(Event::Servers);
            this.emit(Event::Queue);
            Ok(())
        })
    }

    fn reorder_servers(&self, ids: Vec<ServerId>) -> BoxFuture<Result<()>> {
        let this = self.clone();
        Box::pin(async move {
            this.state()
                .servers
                .sort_by_key(|server| ids.iter().position(|id| *id == server.id));
            this.emit(Event::Servers);
            Ok(())
        })
    }

    fn set_channels(&self, id: &ServerId, channels: NotificationChannels) -> BoxFuture<Result<()>> {
        let (this, id) = (self.clone(), id.clone());
        Box::pin(async move {
            for server in &mut this.state().servers {
                if server.id == id {
                    server.notifications = channels;
                }
            }
            this.emit(Event::Servers);
            Ok(())
        })
    }

    fn get(&self, request: RawGet, policy: Policy) -> BoxFuture<Result<RawLoaded>> {
        let this = self.clone();
        let mut state = self.state();
        let gate = match (&mut state.gate, policy) {
            (Some(gate), Policy::Fresh | Policy::Refresh) => {
                let (sender, receiver) = oneshot::channel();
                gate.push((request.clone(), sender));
                Some(receiver)
            }
            _ => None,
        };
        drop(state);
        let wait = match policy {
            Policy::Stored => Box::pin(async {}),
            _ => self.wait(),
        };
        Box::pin(async move {
            if let Some(gate) = gate {
                gate.await.ok();
            }
            wait.await;
            let mut state = this.state();
            let options = state.options.clone();
            let app = state
                .servers
                .iter()
                .find(|server| server.id == request.server)
                .map(|server| server.app)
                .ok_or(Error::NotFound)?;
            let stored = !options.nothing_stored && (options.offline || options.failing.is_some());
            let reached = reachable(&options);
            let stale = match (policy, reached) {
                (Policy::Stored, _) if !stored => return Err(Error::NotFound),
                (Policy::Stored, _) | (_, Ok(())) => None,
                (_, Err(error)) if stored => Some(error),
                (_, Err(error)) => return Err(error),
            };
            let body = state.media.answer(app, &request).ok_or(Error::NotFound)?;
            Ok(Loaded {
                value: serde_json::to_vec(&body)
                    .map_err(|error| Error::Unexpected {
                        detail: error.to_string(),
                    })?
                    .into(),
                fetched_at: match stored {
                    true => SystemTime::now() - Duration::from_secs(1500),
                    false => SystemTime::now(),
                },
                stale,
            })
        })
    }

    fn write(&self, request: RawWrite) -> BoxFuture<Result<Outcome<Arc<[u8]>>>> {
        let this = self.clone();
        let wait = self.wait();
        Box::pin(async move {
            wait.await;
            let answer = {
                let mut state = this.state();
                state.writes.push(request.clone());
                match reachable(&state.options) {
                    Err(error) if error.is_transient() && request.queueable => {
                        let id = format!("q{}", state.writes.len());
                        state.requests.push((id.clone(), request.clone()));
                        state.queue.push(QueuedWrite {
                            id,
                            server: request.server.clone(),
                            description: request.description.clone(),
                            queued_at: SystemTime::now(),
                            attempts: 1,
                            last_error: Some(error.to_string()),
                            failed: false,
                        });
                        Outcome::Queued
                    }
                    Err(error) => return Err(error),
                    Ok(()) => {
                        let app = state
                            .servers
                            .iter()
                            .find(|server| server.id == request.server)
                            .map(|server| server.app)
                            .ok_or(Error::NotFound)?;
                        let body = state.media.change(app, &request);
                        Outcome::Done(serde_json::to_vec(&body).unwrap_or_default().into())
                    }
                }
            };
            match &answer {
                Outcome::Queued => this.emit(Event::Queue),
                Outcome::Done(_) => {
                    for path in &request.invalidates {
                        this.emit(Event::Changed {
                            server: request.server.clone(),
                            path: path.clone(),
                        });
                    }
                }
            }
            Ok(answer)
        })
    }

    fn image(&self, server: Option<&ServerId>, url: &str) -> BoxFuture<Result<Arc<[u8]>>> {
        let (url, square) = (
            url.to_owned(),
            server.is_some_and(|id| id.0.contains("lidarr")),
        );
        self.later(move |state| {
            if state.options.offline && state.options.nothing_stored {
                return Err(Error::Offline);
            }
            pictures::draw(&url, square).ok_or(Error::NotFound)
        })
    }

    fn watch(&self, _: Vec<ServerId>) {}

    fn queue(&self) -> Vec<QueuedWrite> {
        self.state().queue.clone()
    }

    fn queued_requests(&self) -> Vec<RawWrite> {
        let state = self.state();
        let waits = |id: &String| {
            state
                .queue
                .iter()
                .any(|write| write.id == *id && !write.failed)
        };
        state
            .requests
            .iter()
            .filter(|(id, _)| waits(id))
            .map(|(_, request)| request.clone())
            .collect()
    }

    fn retry(&self, id: Option<&str>) -> BoxFuture<Result<()>> {
        let (this, id) = (self.clone(), id.map(str::to_owned));
        Box::pin(async move {
            reachable(&this.state().options)?;
            this.state()
                .queue
                .retain(|write| id.as_ref().is_some_and(|id| write.id != *id));
            this.emit(Event::Queue);
            Ok(())
        })
    }

    fn discard(&self, id: &str) -> BoxFuture<Result<()>> {
        let (this, id) = (self.clone(), id.to_owned());
        Box::pin(async move {
            this.state().queue.retain(|write| write.id != id);
            this.emit(Event::Queue);
            Ok(())
        })
    }

    fn dashboard(&self) -> Option<Arc<Dashboard>> {
        let options = &self.state().options;
        (!options.nothing_stored).then(|| {
            Arc::new(match options.empty {
                true => Dashboard {
                    groups: Vec::new(),
                    ..dashboard(options.offline)
                },
                false => dashboard(options.offline),
            })
        })
    }

    fn refresh_dashboard(&self) -> BoxFuture<Result<Arc<Dashboard>>> {
        let this = self.clone();
        let wait = self.wait();
        Box::pin(async move {
            wait.await;
            let stored = !this.state().options.nothing_stored;
            let reached = reachable(&this.state().options);
            match reached {
                Err(error) if !stored => Err(error),
                _ => {
                    this.set(|options| options.nothing_stored = false);
                    this.emit(Event::Dashboard);
                    this.dashboard().ok_or(Error::NotFound)
                }
            }
        })
    }

    fn banner(&self) -> Option<Banner> {
        (!self.state().options.offline).then(|| Banner {
            title: Some("Maintenance tonight".to_owned()),
            content: Some("The NAS restarts at 23:00.".to_owned()),
        })
    }

    fn favorites(&self) -> Vec<String> {
        self.state().favorites.clone()
    }

    fn toggle_favorite(&self, id: &str) -> BoxFuture<Result<()>> {
        let (this, id) = (self.clone(), id.to_owned());
        Box::pin(async move {
            {
                let favorites = &mut this.state().favorites;
                match favorites.iter().position(|favorite| *favorite == id) {
                    Some(place) => {
                        favorites.remove(place);
                    }
                    None => favorites.push(id),
                }
            }
            this.emit(Event::Dashboard);
            Ok(())
        })
    }

    fn server_for_url(&self, url: &str) -> Option<ServerId> {
        let app = crate::link::app_of(url)?;
        let state = self.state();
        let found = state.servers.iter().find(|server| server.app == app)?;
        Some(found.id.clone())
    }

    fn set_visible(&self, visible: bool) {
        self.state().visible = visible;
    }

    fn settings(&self) -> Settings {
        self.state().settings.clone()
    }

    fn save_settings(&self, settings: Settings, _: Secret) -> BoxFuture<Result<()>> {
        let this = self.clone();
        Box::pin(async move {
            this.state().settings = settings;
            this.emit(Event::Settings);
            Ok(())
        })
    }

    fn accounts(&self) -> Vec<Account> {
        self.state().accounts.clone()
    }

    fn send_login_code(&self, _: &str) -> BoxFuture<Result<()>> {
        self.later(|state| reachable(&state.options))
    }

    fn login_with_code(&self, code: &str) -> BoxFuture<Result<Account>> {
        let code = code.to_owned();
        self.later(move |state| {
            reachable(&state.options)?;
            match (&code[..], state.accounts.first()) {
                ("wrong", _) => Err(Error::Invalid("This code is not valid".to_owned())),
                (_, Some(account)) => Ok(account.clone()),
                _ => Err(Error::Unauthorized),
            }
        })
    }

    fn login_with_passkey(&self) -> BoxFuture<Result<Option<Account>>> {
        self.later(|state| {
            reachable(&state.options)?;
            Ok(state
                .options
                .passkey
                .then(|| state.accounts.first().cloned())
                .flatten())
        })
    }

    fn login_with_device(&self) -> BoxFuture<Result<(DeviceLogin, BoxFuture<Result<Account>>)>> {
        self.later(|state| {
            reachable(&state.options)?;
            let waiting: BoxFuture<Result<Account>> = Box::pin(futures::future::pending());
            Ok((
                DeviceLogin {
                    code: "KQZT4821".to_owned(),
                    url: "https://auth.example.org/device?code=KQZT4821".to_owned(),
                },
                waiting,
            ))
        })
    }

    fn login_from_web(&self) -> BoxFuture<Result<Account>> {
        let this = self.clone();
        Box::pin(async move {
            let account = match this.state().accounts.first_mut() {
                Some(account) => {
                    account.active = true;
                    account.clone()
                }
                None => return Err(Error::Unauthorized),
            };
            this.emit(Event::Account);
            Ok(account)
        })
    }

    fn switch_account(&self, id: Option<&str>) -> BoxFuture<Result<()>> {
        let (this, id) = (self.clone(), id.map(str::to_owned));
        Box::pin(async move {
            for account in &mut this.state().accounts {
                account.active = Some(&account.id) == id.as_ref();
            }
            this.emit(Event::Account);
            Ok(())
        })
    }

    fn remove_account(&self, id: &str) -> BoxFuture<Result<()>> {
        let (this, id) = (self.clone(), id.to_owned());
        Box::pin(async move {
            this.state().accounts.retain(|account| account.id != id);
            this.emit(Event::Account);
            Ok(())
        })
    }

    fn background_check(&self) -> BoxFuture<Result<()>> {
        Box::pin(async { Ok(()) })
    }
}

impl Platform for Demo {
    fn files_dir(&self) -> PathBuf {
        self.state().options.files.clone()
    }
    fn cache_dir(&self) -> PathBuf {
        self.files_dir()
    }
    fn seal(&self, _: KeyAlias, plain: &[u8]) -> Result<Vec<u8>> {
        Ok(plain.to_vec())
    }
    fn open(&self, _: KeyAlias, sealed: &[u8]) -> Result<Vec<u8>> {
        Ok(sealed.to_vec())
    }
    fn is_online(&self) -> bool {
        !self.state().options.offline
    }
    fn has_orbot(&self) -> bool {
        true
    }
    fn open_web(&self, page: WebPage) {
        log::info!("web page: {}", page.url);
    }
    fn open_external(&self, url: &str) {
        log::info!("browser: {url}");
    }
    fn web_cookies(&self, _: &str) -> BoxFuture<Vec<String>> {
        Box::pin(async { Vec::new() })
    }
    fn set_web_cookies(&self, _: &str, _: Vec<String>) -> BoxFuture<Result<()>> {
        Box::pin(async { Ok(()) })
    }
    fn notify(&self, _: Notice) {}
    fn notification_permission(&self, ask: bool) -> BoxFuture<bool> {
        let allowed = ask || !self.state().options.failing.is_some();
        Box::pin(async move { allowed })
    }
    fn schedule_check(&self, _: Duration) {}
    fn publish(&self, _: Glance) {}
    fn copy(&self, _: &str, _: bool) {}
    fn share(&self, _: &str) {}
    fn haptic(&self, _: Haptic) {}
    fn authenticate(&self, _: &str) -> BoxFuture<bool> {
        Box::pin(async { true })
    }
    fn scan_qr(&self) -> BoxFuture<Option<String>> {
        Box::pin(async { Some("0123456789abcdef0123456789abcdef".to_owned()) })
    }
    fn pick_file(&self, _: &[&str]) -> BoxFuture<Option<PathBuf>> {
        Box::pin(async { None })
    }
    fn system_colors(&self) -> Vec<(String, u32)> {
        match self.state().options.system_colors {
            true => pictures::system_colors(),
            false => Vec::new(),
        }
    }
    fn font_scale(&self) -> f32 {
        self.state().options.font_scale
    }
    fn cutouts(&self) -> Vec<[f32; 4]> {
        self.state().options.cutouts.clone()
    }
}
