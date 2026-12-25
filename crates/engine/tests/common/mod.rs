//! Servers, proxies and a phone, all inside the test process.
#![allow(dead_code, clippy::unwrap_used)]

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime};

use engine::{Engine, Options};
use futures::executor::block_on;
use model::*;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Runtime;

pub static RUNTIME: LazyLock<Runtime> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap()
});

pub const KEY: &str = "0123456789abcdef0123456789abcdef";

#[derive(Clone, Debug)]
pub struct Asked {
    pub method: String,
    /// With the query.
    pub path: String,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

impl Asked {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }
}

pub struct Answer {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// Close the line after this many bytes of the body.
    pub cut: Option<usize>,
    pub wait: Duration,
    /// Close the line without an answer.
    pub drop: bool,
}

pub fn answer(status: u16, body: impl Into<Vec<u8>>) -> Answer {
    Answer {
        status,
        headers: vec![("content-type".into(), "application/json".into())],
        body: body.into(),
        cut: None,
        wait: Duration::ZERO,
        drop: false,
    }
}

pub fn ok(body: impl Into<Vec<u8>>) -> Answer {
    answer(200, body)
}

impl Answer {
    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    pub fn after(mut self, wait: Duration) -> Self {
        self.wait = wait;
        self
    }

    pub fn cut(mut self, at: usize) -> Self {
        self.cut = Some(at);
        self
    }

    pub fn dropped() -> Self {
        Self {
            drop: true,
            ..ok("")
        }
    }
}

type Handler = Box<dyn Fn(&Asked) -> Answer + Send + Sync>;

/// An HTTP/1.1 server that notes what it is asked.
pub struct Fake {
    pub address: SocketAddr,
    pub asked: Arc<Mutex<Vec<Asked>>>,
    pub lines: Arc<AtomicUsize>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Fake {
    pub fn new(handler: impl Fn(&Asked) -> Answer + Send + Sync + 'static) -> Self {
        Self::at("127.0.0.1:0", None, Box::new(handler))
    }

    pub fn tls(
        config: rustls::ServerConfig,
        handler: impl Fn(&Asked) -> Answer + Send + Sync + 'static,
    ) -> Self {
        Self::at("127.0.0.1:0", Some(Arc::new(config)), Box::new(handler))
    }

    pub fn at(address: &str, tls: Option<Arc<rustls::ServerConfig>>, handler: Handler) -> Self {
        let listener = block_on(RUNTIME.spawn(TcpListener::bind(address.to_owned())))
            .unwrap()
            .unwrap();
        let address = listener.local_addr().unwrap();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let lines = Arc::new(AtomicUsize::new(0));
        let handler = Arc::new(handler);
        let (seen, count) = (asked.clone(), lines.clone());
        let task = RUNTIME.spawn(async move {
            let mut open = tokio::task::JoinSet::new();
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    return;
                };
                count.fetch_add(1, Ordering::SeqCst);
                let (handler, seen, tls) = (handler.clone(), seen.clone(), tls.clone());
                open.spawn(async move {
                    match tls {
                        Some(config) => {
                            let accept = tokio_rustls::TlsAcceptor::from(config).accept(stream);
                            if let Ok(stream) = accept.await {
                                serve(stream, handler, seen).await;
                            }
                        }
                        None => serve(stream, handler, seen).await,
                    }
                });
            }
        });
        Self {
            address,
            asked,
            lines,
            task,
        }
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.address)
    }

    pub fn count(&self) -> usize {
        self.asked.lock().unwrap().len()
    }

    pub fn all(&self) -> Vec<Asked> {
        self.asked.lock().unwrap().clone()
    }

    pub fn last(&self) -> Asked {
        self.all().last().cloned().expect("a request")
    }
}

async fn serve<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    handler: Arc<Handler>,
    seen: Arc<Mutex<Vec<Asked>>>,
) {
    while let Some(asked) = read_request(&mut stream).await {
        let answer = handler(&asked);
        seen.lock().unwrap().push(asked);
        tokio::time::sleep(answer.wait).await;
        if answer.drop {
            return;
        }
        let mut head = format!("HTTP/1.1 {} X\r\n", answer.status);
        for (name, value) in &answer.headers {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        if answer.status != 204 {
            head.push_str(&format!("content-length: {}\r\n", answer.body.len()));
        }
        head.push_str("\r\n");
        let body = &answer.body[..answer.cut.unwrap_or(answer.body.len())];
        if stream.write_all(head.as_bytes()).await.is_err()
            || stream.write_all(body).await.is_err()
            || stream.flush().await.is_err()
            || answer.cut.is_some()
        {
            stream.shutdown().await.ok();
            return;
        }
    }
}

pub async fn read_head<S: AsyncRead + Unpin>(stream: &mut S) -> Option<String> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(stream.read_u8().await.ok()?);
    }
    String::from_utf8(head).ok()
}

pub async fn read_request<S: AsyncRead + Unpin>(stream: &mut S) -> Option<Asked> {
    let head = read_head(stream).await?;
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, path) = (first.next()?.to_owned(), first.next()?.to_owned());
    let headers: HashMap<String, String> = lines
        .filter_map(|line| line.split_once(": "))
        .map(|(name, value)| (name.to_lowercase(), value.to_owned()))
        .collect();
    let length = headers
        .get("content-length")
        .map_or(0, |length| length.parse().unwrap());
    let mut body = vec![0; length];
    stream.read_exact(&mut body).await.ok()?;
    Some(Asked {
        method,
        path,
        headers,
        body,
    })
}

/// The phone the engine runs on.
pub struct Phone {
    pub folder: PathBuf,
    pub online: AtomicBool,
    pub orbot: AtomicBool,
    /// The Keystore forgot its keys.
    pub lost: AtomicBool,
    /// The Keystore fails for now.
    pub broken: AtomicBool,
    pub cookies: Mutex<Vec<String>>,
    pub cleared: AtomicUsize,
    pub notices: Mutex<Vec<Notice>>,
    pub planned: Mutex<Vec<Duration>>,
    pub glances: Mutex<Vec<Glance>>,
    /// What the web view reads from a service's page.
    pub page_key: Mutex<Option<String>>,
    /// The session a sign-in leaves behind when that page is opened with one of Pocket ID.
    pub page_session: Mutex<Option<String>>,
    pub pages: AtomicUsize,
    /// What the passkey app answers, and what it was asked.
    pub passkey: Mutex<Option<PasskeyAnswer>>,
    pub asked_passkey: Mutex<Option<PasskeyRequest>>,
    pub network: Mutex<Vec<futures::channel::mpsc::UnboundedSender<bool>>>,
}

static NUMBER: AtomicUsize = AtomicUsize::new(0);

impl Phone {
    pub fn new() -> Arc<Self> {
        let number = NUMBER.fetch_add(1, Ordering::SeqCst);
        let name = format!("homelab-engine-{}-{number}", std::process::id());
        // Below `target`, so that a test that is killed leaves nothing elsewhere.
        let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
        std::fs::remove_dir_all(&folder).ok();
        std::fs::create_dir_all(folder.join("files")).unwrap();
        Arc::new(Self {
            folder,
            online: AtomicBool::new(true),
            orbot: AtomicBool::new(false),
            lost: AtomicBool::new(false),
            broken: AtomicBool::new(false),
            cookies: Mutex::default(),
            cleared: AtomicUsize::new(0),
            notices: Mutex::default(),
            planned: Mutex::default(),
            glances: Mutex::default(),
            page_key: Mutex::default(),
            page_session: Mutex::default(),
            pages: AtomicUsize::new(0),
            passkey: Mutex::default(),
            asked_passkey: Mutex::default(),
            network: Mutex::default(),
        })
    }

    pub fn engine_file(&self, name: &str) -> PathBuf {
        self.folder.join("files/engine").join(name)
    }

    pub fn notices(&self) -> Vec<Notice> {
        self.notices.lock().unwrap().clone()
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.folder).ok();
    }
}

/// A Keystore stand-in with the same shape: IV, ciphertext, tag.
pub fn keystore_seal(key: KeyAlias, plain: &[u8]) -> Vec<u8> {
    let mask = key.name().len() as u8;
    let mut sealed = vec![mask; 12];
    sealed.extend(plain.iter().map(|byte| byte ^ mask));
    sealed.extend([mask; 16]);
    sealed
}

impl Platform for Phone {
    fn files_dir(&self) -> PathBuf {
        self.folder.join("files")
    }

    fn cache_dir(&self) -> PathBuf {
        self.folder.join("cache")
    }

    fn seal(&self, key: KeyAlias, plain: &[u8]) -> Result<Vec<u8>> {
        if self.broken.load(Ordering::SeqCst) {
            return Err(Error::Storage {
                detail: "keystore".into(),
            });
        }
        Ok(keystore_seal(key, plain))
    }

    fn open(&self, key: KeyAlias, sealed: &[u8]) -> Result<Vec<u8>> {
        if self.broken.load(Ordering::SeqCst) {
            return Err(Error::Storage {
                detail: "keystore".into(),
            });
        }
        let mask = key.name().len() as u8;
        if self.lost.load(Ordering::SeqCst) || sealed.len() < 28 || sealed[0] != mask {
            return Err(Error::SecretsLost);
        }
        let plain = &sealed[12..sealed.len() - 16];
        Ok(plain.iter().map(|byte| byte ^ mask).collect())
    }

    fn is_online(&self) -> bool {
        self.online.load(Ordering::SeqCst)
    }

    fn online_changes(&self) -> futures::channel::mpsc::UnboundedReceiver<bool> {
        let (sender, receiver) = futures::channel::mpsc::unbounded();
        self.network.lock().unwrap().push(sender);
        receiver
    }

    fn find_api_key(&self, _: AppType, _: &str) -> BoxFuture<Option<String>> {
        self.pages.fetch_add(1, Ordering::SeqCst);
        let key = self.page_key.lock().unwrap().clone();
        if let Some(session) = self.page_session.lock().unwrap().clone() {
            let mut cookies = self.cookies.lock().unwrap();
            if !cookies.iter().any(|pair| pair.starts_with("access_token=")) {
                return Box::pin(async { None });
            }
            cookies.push(session);
        }
        Box::pin(async move { key })
    }

    fn has_orbot(&self) -> bool {
        self.orbot.load(Ordering::SeqCst)
    }

    fn open_web(&self, _: WebPage) {}
    fn open_external(&self, _: &str) {}

    fn web_cookies(&self, _: &str) -> BoxFuture<Vec<String>> {
        let cookies = self.cookies.lock().unwrap().clone();
        Box::pin(async move { cookies })
    }

    fn set_web_cookies(&self, _: &str, cookies: Vec<String>) -> BoxFuture<Result<()>> {
        *self.cookies.lock().unwrap() = cookies;
        Box::pin(async { Ok(()) })
    }

    fn clear_web_cookies(&self) -> BoxFuture<Result<()>> {
        self.cleared.fetch_add(1, Ordering::SeqCst);
        self.cookies.lock().unwrap().clear();
        Box::pin(async { Ok(()) })
    }

    fn notify(&self, notice: Notice) {
        self.notices.lock().unwrap().push(notice);
    }

    fn notification_permission(&self, _: bool) -> BoxFuture<bool> {
        Box::pin(async { true })
    }

    fn schedule_check(&self, after: Duration) {
        self.planned.lock().unwrap().push(after);
    }

    fn publish(&self, glance: Glance) {
        self.glances.lock().unwrap().push(glance);
    }

    fn copy(&self, _: &str, _: bool) {}
    fn share(&self, _: &str) {}
    fn haptic(&self, _: Haptic) {}

    fn authenticate(&self, _: &str) -> BoxFuture<bool> {
        Box::pin(async { true })
    }

    fn passkey(&self, request: PasskeyRequest) -> BoxFuture<PasskeyAnswer> {
        *self.asked_passkey.lock().unwrap() = Some(request);
        let answer = self.passkey.lock().unwrap().clone();
        Box::pin(async move { answer.unwrap_or(PasskeyAnswer::Unavailable) })
    }

    fn scan_qr(&self) -> BoxFuture<Option<String>> {
        Box::pin(async { None })
    }

    fn pick_file(&self, _: &[&str]) -> BoxFuture<Option<PathBuf>> {
        Box::pin(async { None })
    }

    fn system_colors(&self) -> Vec<(String, u32)> {
        Vec::new()
    }
}

/// Milliseconds the engine's clock is ahead of the real one.
#[derive(Clone, Default)]
pub struct Clock(pub Arc<AtomicI64>);

impl Clock {
    pub fn add(&self, by: Duration) {
        self.0.fetch_add(by.as_millis() as i64, Ordering::SeqCst);
    }

    pub fn back(&self, by: Duration) {
        self.0.fetch_sub(by.as_millis() as i64, Ordering::SeqCst);
    }
}

pub fn options(clock: &Clock) -> Options {
    let ahead = clock.0.clone();
    Options {
        clock: Arc::new(move || {
            let ahead = ahead.load(Ordering::SeqCst);
            let by = Duration::from_millis(ahead.unsigned_abs());
            if ahead < 0 {
                SystemTime::now() - by
            } else {
                SystemTime::now() + by
            }
        }),
        dashboard_url: "http://127.0.0.1:1/assets/config.yml".into(),
        pocket_id_url: "http://127.0.0.1:1".into(),
        pause: Duration::from_millis(4),
        wait: Duration::from_millis(1500),
        gather: Duration::from_millis(30),
    }
}

pub struct Setup {
    pub engine: Arc<Engine>,
    pub client: Client,
    pub clock: Clock,
    pub phone: Arc<Phone>,
}

impl Setup {
    pub fn new() -> Self {
        Self::on(Phone::new())
    }

    pub fn on(phone: Arc<Phone>) -> Self {
        Self::with(phone, |_| {})
    }

    pub fn with(phone: Arc<Phone>, change: impl FnOnce(&mut Options)) -> Self {
        let clock = Clock::default();
        let mut options = options(&clock);
        change(&mut options);
        let engine = Engine::with(phone.clone(), options).expect("the engine starts");
        Self {
            client: Client::new(engine.clone()),
            engine,
            clock,
            phone,
        }
    }

    /// The same phone after the app was killed and started again.
    pub fn restart(self) -> Self {
        Self::on(self.stop())
    }

    /// Ends the app and waits until its databases are closed, which the end of a process does.
    pub fn stop(self) -> Arc<Phone> {
        let phone = self.phone.clone();
        drop(self);
        for name in ["cache.db-wal", "work.db-wal"] {
            until("the databases close", || !phone.engine_file(name).exists());
        }
        phone
    }

    pub fn add(&self, app: AppType, url: &str) -> ServerId {
        block_on(self.engine.save_server(draft(app, url)))
            .expect("saved")
            .id
    }

    pub fn get(
        &self,
        id: &ServerId,
        path: &str,
        policy: Policy,
    ) -> Result<(String, Option<Error>)> {
        let get = Get::<()>::new(id, path);
        let loaded = block_on(self.engine.get(get.raw, policy))?;
        Ok((
            String::from_utf8(loaded.value.to_vec()).unwrap(),
            loaded.stale,
        ))
    }

    pub fn write(&self, write: RawWrite) -> Result<Outcome<Arc<[u8]>>> {
        block_on(self.engine.write(write))
    }
}

pub fn draft(app: AppType, url: &str) -> ServerDraft {
    ServerDraft {
        id: None,
        app,
        name: app.name().into(),
        base_url: url.into(),
        api_key: Secret::Set(KEY.into()),
        basic_user: None,
        basic_password: Secret::Keep,
        proxy: None,
        proxy_password: Secret::Keep,
        trust: Trust::System,
    }
}

pub fn write(id: &ServerId, method: Method, path: &str) -> RawWrite {
    let write = Write::<()>::new(id, method, path, format!("Change {path}"));
    write.invalidates("api/v3/movie").raw
}

/// Waits until something is so.
pub fn until(what: &str, check: impl Fn() -> bool) {
    let start = Instant::now();
    while !check() {
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "never happened: {what}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A proxy that notes which targets it was asked for and connects them all to one address.
pub struct FakeProxy {
    pub address: SocketAddr,
    pub targets: Arc<Mutex<Vec<String>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for FakeProxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl FakeProxy {
    pub fn socks(to: SocketAddr, login: Option<(&'static str, &'static str)>) -> Self {
        Self::new(move |stream, targets| async move {
            socks(stream, to, login, targets).await;
        })
    }

    pub fn http(to: SocketAddr, login: Option<&'static str>) -> Self {
        Self::new(move |stream, targets| async move {
            http(stream, to, login, targets).await;
        })
    }

    fn new<F: Future<Output = ()> + Send + 'static>(
        serve: impl Fn(TcpStream, Arc<Mutex<Vec<String>>>) -> F + Send + 'static,
    ) -> Self {
        let listener = block_on(RUNTIME.spawn(TcpListener::bind("127.0.0.1:0")))
            .unwrap()
            .unwrap();
        let address = listener.local_addr().unwrap();
        let targets: Arc<Mutex<Vec<String>>> = Arc::default();
        let seen = targets.clone();
        let task = RUNTIME.spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(serve(stream, seen.clone()));
            }
        });
        Self {
            address,
            targets,
            task,
        }
    }
}

async fn join(mut client: TcpStream, to: SocketAddr) {
    let mut server = TcpStream::connect(to).await.unwrap();
    tokio::io::copy_bidirectional(&mut client, &mut server)
        .await
        .ok();
}

async fn socks(
    mut stream: TcpStream,
    to: SocketAddr,
    login: Option<(&str, &str)>,
    targets: Arc<Mutex<Vec<String>>>,
) {
    let count = [
        stream.read_u8().await.unwrap(),
        stream.read_u8().await.unwrap(),
    ][1];
    let mut methods = vec![0; count.into()];
    stream.read_exact(&mut methods).await.unwrap();
    if let Some((user, password)) = login {
        if !methods.contains(&2) {
            stream.write_all(&[5, 0xff]).await.unwrap();
            return;
        }
        stream.write_all(&[5, 2]).await.unwrap();
        stream.read_u8().await.unwrap();
        let mut said = Vec::new();
        for _ in 0..2 {
            let mut part = vec![0; stream.read_u8().await.unwrap().into()];
            stream.read_exact(&mut part).await.unwrap();
            said.push(String::from_utf8(part).unwrap());
        }
        let good = said == [user, password];
        stream.write_all(&[1, u8::from(!good)]).await.unwrap();
        if !good {
            return;
        }
    } else {
        stream.write_all(&[5, 0]).await.unwrap();
    }
    let mut head = [0; 4];
    stream.read_exact(&mut head).await.unwrap();
    let host = match head[3] {
        3 => {
            let mut name = vec![0; stream.read_u8().await.unwrap().into()];
            stream.read_exact(&mut name).await.unwrap();
            format!("name {}", String::from_utf8(name).unwrap())
        }
        1 => {
            let mut address = [0; 4];
            stream.read_exact(&mut address).await.unwrap();
            format!("address {}", std::net::Ipv4Addr::from(address))
        }
        _ => return,
    };
    let port = stream.read_u16().await.unwrap();
    let unreachable = host.contains("unreachable");
    targets.lock().unwrap().push(format!("{host}:{port}"));
    let code = if unreachable { 4 } else { 0 };
    stream
        .write_all(&[5, code, 0, 1, 0, 0, 0, 0, 0, 0])
        .await
        .unwrap();
    if !unreachable {
        join(stream, to).await;
    }
}

async fn http(
    mut stream: TcpStream,
    to: SocketAddr,
    login: Option<&str>,
    targets: Arc<Mutex<Vec<String>>>,
) {
    let Some(asked) = read_request(&mut stream).await else {
        return;
    };
    targets
        .lock()
        .unwrap()
        .push(format!("{} {}", asked.method, asked.path));
    if login.is_some() && asked.header("proxy-authorization") != login {
        let refusal = b"HTTP/1.1 407 No\r\ncontent-length: 0\r\n\r\n";
        stream.write_all(refusal).await.unwrap();
        return;
    }
    if asked.method == "CONNECT" {
        stream.write_all(b"HTTP/1.1 200 Yes\r\n\r\n").await.unwrap();
        join(stream, to).await;
        return;
    }
    let mut server = TcpStream::connect(to).await.unwrap();
    let path = asked.path.splitn(4, '/').nth(3).unwrap_or_default();
    let mut head = format!("{} /{path} HTTP/1.1\r\nconnection: close\r\n", asked.method);
    for (name, value) in &asked.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    server
        .write_all(format!("{head}\r\n").as_bytes())
        .await
        .unwrap();
    tokio::io::copy_bidirectional(&mut stream, &mut server)
        .await
        .ok();
}
