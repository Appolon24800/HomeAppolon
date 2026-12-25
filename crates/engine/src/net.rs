//! Connections: direct, through a proxy, with the trust a server asks for. HTTP requests and web
//! sockets share this path, so both follow the same rules.

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::Bytes;
use futures::stream::{FuturesUnordered, StreamExt};
use http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use http_body_util::{BodyExt, Full};
use hyper_util::client::legacy::connect::{Connected, Connection};
use hyper_util::client::legacy::{self, Client};
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use model::{Error, Trust};
use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{CertificateError, ClientConfig, DigitallySignedStruct, OtherError, SignatureScheme};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use url::Url;

use crate::lock;
use crate::secrets::{base64_encode, sha256_hex};

const CONNECT: Duration = Duration::from_secs(10);
/// How long a body may stand still.
const STALL: Duration = Duration::from_secs(20);

#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub enum Via {
    #[default]
    Direct,
    Http(Hop),
    Socks(Hop),
}

/// A proxy and the login for it.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Hop {
    pub host: String,
    pub port: u16,
    pub login: Option<(String, String)>,
}

/// How to reach a server.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Route {
    pub via: Via,
    pub trust: Trust,
}

/// Why a request failed, and whether the server may have received it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub error: Error,
    pub sent: bool,
}

impl Failure {
    pub fn unsent(error: Error) -> Self {
        Self { error, sent: false }
    }
}

/// An error on its way through hyper and rustls, which carry only `std` errors.
#[derive(Clone, Debug)]
struct Carried(Error);

impl std::fmt::Display for Carried {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for Carried {}

pub struct Request {
    pub method: Method,
    pub url: Url,
    pub headers: HeaderMap,
    pub body: Bytes,
    /// How long the server may take to start its answer.
    pub wait: Duration,
    /// The most bytes an answer may have, unpacked.
    pub limit: usize,
}

pub struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Bytes,
}

type Pool = Client<Connector, Full<Bytes>>;

/// Keeps one pool of connections for each route.
#[derive(Default)]
pub struct Net {
    pools: Mutex<Vec<(Route, Pool)>>,
}

impl Net {
    /// Forgets open connections, which are dead after the network changed.
    pub fn reset(&self) {
        lock(&self.pools).clear();
    }

    fn pool(&self, route: &Route) -> Pool {
        let mut pools = lock(&self.pools);
        if let Some((_, pool)) = pools.iter().find(|(known, _)| known == route) {
            return pool.clone();
        }
        let pool = Client::builder(TokioExecutor::new())
            .pool_idle_timeout(Duration::from_secs(60))
            .pool_max_idle_per_host(6)
            .pool_timer(TokioTimer::new())
            .timer(TokioTimer::new())
            .http2_keep_alive_interval(Duration::from_secs(20))
            .http2_keep_alive_timeout(Duration::from_secs(10))
            .http2_adaptive_window(true)
            .build(Connector(route.clone()));
        if pools.len() >= 32 {
            pools.remove(0);
        }
        pools.push((route.clone(), pool.clone()));
        pool
    }

    /// Sends one request and reads its answer. Follows no redirect.
    pub async fn send(&self, route: &Route, request: Request) -> Result<Reply, Failure> {
        let uri: Uri = request
            .url
            .as_str()
            .parse()
            .map_err(|_| Failure::unsent(Error::Invalid("The address is not valid".into())))?;
        let mut sent = http::Request::new(Full::new(request.body));
        *sent.method_mut() = request.method;
        *sent.headers_mut() = request.headers;
        let headers = sent.headers_mut();
        headers.insert(
            header::ACCEPT_ENCODING,
            HeaderValue::from_static("gzip, br"),
        );
        // A proxy that gets a plain request answers it itself, so it needs its login there.
        if let (Via::Http(hop), Some("http")) = (&route.via, uri.scheme_str())
            && let Some(login) = basic(hop.login.as_ref())
        {
            headers.insert(header::PROXY_AUTHORIZATION, login);
        }
        *sent.uri_mut() = uri;
        let answer = match timeout(request.wait, self.pool(route).request(sent)).await {
            Ok(answer) => answer.map_err(|error| failure(&error))?,
            Err(_) => {
                return Err(Failure {
                    error: Error::Timeout,
                    sent: true,
                });
            }
        };
        let (parts, body) = answer.into_parts();
        if parts.status == StatusCode::PROXY_AUTHENTICATION_REQUIRED {
            return Err(Failure::unsent(Error::Proxy));
        }
        let body = read(body, &parts.headers, request.limit)
            .await
            .map_err(|error| Failure { error, sent: true })?;
        Ok(Reply {
            status: parts.status,
            headers: parts.headers,
            body,
        })
    }
}

async fn read(
    mut body: hyper::body::Incoming,
    headers: &HeaderMap,
    limit: usize,
) -> Result<Bytes, Error> {
    let announced = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|length| length.to_str().ok()?.parse::<usize>().ok())
        .unwrap_or(0);
    if announced > limit {
        return Err(Error::TooLarge);
    }
    let mut packed = Vec::with_capacity(announced);
    loop {
        match timeout(STALL, body.frame()).await {
            Err(_) => return Err(Error::Timeout),
            Ok(None) => break,
            Ok(Some(Err(_))) => return Err(Error::Offline),
            Ok(Some(Ok(frame))) => {
                if let Ok(data) = frame.into_data() {
                    if packed.len() + data.len() > limit {
                        return Err(Error::TooLarge);
                    }
                    packed.extend_from_slice(&data);
                }
            }
        }
    }
    let encoding = headers
        .get(header::CONTENT_ENCODING)
        .map(|value| value.as_bytes().trim_ascii().to_ascii_lowercase());
    match encoding.as_deref() {
        Some(kind @ (b"gzip" | b"x-gzip" | b"br" | b"deflate")) if !packed.is_empty() => {
            let kind = kind.to_vec();
            tokio::task::spawn_blocking(move || unpack(&kind, &packed, limit))
                .await
                .map_err(|_| Error::Cancelled)?
        }
        None | Some(b"" | b"identity") => Ok(packed.into()),
        Some(_) if packed.is_empty() => Ok(Bytes::new()),
        Some(_) => Err(Error::Unexpected {
            detail: "the answer is packed in an unknown way".into(),
        }),
    }
}

fn unpack(kind: &[u8], packed: &[u8], limit: usize) -> Result<Bytes, Error> {
    use std::io::Read as _;
    let mut out = Vec::with_capacity(packed.len().saturating_mul(4).min(limit));
    let room = limit as u64 + 1;
    let read = match kind {
        b"br" => brotli_decompressor::Decompressor::new(packed, 16 * 1024)
            .take(room)
            .read_to_end(&mut out),
        b"deflate" => flate2::read::ZlibDecoder::new(packed)
            .take(room)
            .read_to_end(&mut out),
        _ => flate2::read::MultiGzDecoder::new(packed)
            .take(room)
            .read_to_end(&mut out),
    };
    if out.len() > limit {
        return Err(Error::TooLarge);
    }
    // A packed answer that ends early lost its end on the way.
    read.map_err(|_| Error::Offline)?;
    Ok(out.into())
}

fn failure(error: &legacy::Error) -> Failure {
    let connecting = error.is_connect();
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(inner) = source {
        if let Some(Carried(error)) = inner.downcast_ref() {
            return Failure::unsent(error.clone());
        }
        source = inner.source();
    }
    Failure {
        error: Error::Offline,
        sent: !connecting,
    }
}

fn basic(login: Option<&(String, String)>) -> Option<HeaderValue> {
    let (user, password) = login?;
    let text = format!(
        "Basic {}",
        base64_encode(format!("{user}:{password}").as_bytes())
    );
    let mut value = HeaderValue::from_str(&text).ok()?;
    value.set_sensitive(true);
    Some(value)
}

#[derive(Clone)]
struct Connector(Route);

impl tower_service::Service<Uri> for Connector {
    type Response = TokioIo<Stream>;
    type Error = Box<dyn std::error::Error + Send + Sync>;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, uri: Uri) -> Self::Future {
        let route = self.0.clone();
        Box::pin(async move {
            let secure = uri.scheme_str() == Some("https");
            let host = uri
                .host()
                .unwrap_or_default()
                .trim_matches(['[', ']'])
                .to_owned();
            let port = uri.port_u16().unwrap_or(if secure { 443 } else { 80 });
            let stream = match &route.via {
                Via::Http(hop) if !secure => Stream {
                    proxied: true,
                    ..reach(hop).await.map_err(Carried)?.into()
                },
                _ => open(&route, &host, port, secure, &[b"h2", b"http/1.1"])
                    .await
                    .map_err(Carried)?,
            };
            Ok(TokioIo::new(stream))
        })
    }
}

/// Opens a connection to a host, encrypted when `secure`.
pub async fn open(
    route: &Route,
    host: &str,
    port: u16,
    secure: bool,
    protocols: &[&[u8]],
) -> Result<Stream, Error> {
    let tcp = match &route.via {
        Via::Direct => dial(host, port).await?,
        Via::Http(hop) => {
            let mut tcp = reach(hop).await?;
            within(connect_through(&mut tcp, hop, host, port)).await?;
            tcp
        }
        Via::Socks(hop) => {
            let mut tcp = reach(hop).await?;
            within(socks(&mut tcp, hop, host, port)).await?;
            tcp
        }
    };
    if !secure {
        return Ok(tcp.into());
    }
    let name = ServerName::try_from(host.to_owned())
        .map_err(|_| Error::Invalid("The address is not valid".into()))?;
    let config = tls(&route.trust, protocols)?;
    let shake = TlsConnector::from(Arc::new(config)).connect(name, tcp);
    match timeout(CONNECT, shake).await {
        Err(_) => Err(Error::Offline),
        Ok(Ok(stream)) => Ok(Stream {
            h2: stream.get_ref().1.alpn_protocol() == Some(b"h2"),
            proxied: false,
            io: Io::Tls(Box::new(stream)),
        }),
        Ok(Err(error)) => Err(handshake_error(&error)),
    }
}

async fn within(step: impl Future<Output = Result<(), Error>>) -> Result<(), Error> {
    timeout(CONNECT, step).await.unwrap_or(Err(Error::Offline))
}

async fn reach(hop: &Hop) -> Result<TcpStream, Error> {
    dial(&hop.host, hop.port).await.map_err(|_| Error::Proxy)
}

/// Tries every address of a host, a new one each quarter second, so that a network without
/// working IPv6 does not hold a request up.
async fn dial(host: &str, port: u16) -> Result<TcpStream, Error> {
    let host = host.trim_matches(['[', ']']);
    let race = async {
        let mut found: Vec<SocketAddr> = match host.parse::<IpAddr>() {
            Ok(address) => vec![(address, port).into()],
            Err(_) => tokio::net::lookup_host((host, port)).await.ok()?.collect(),
        };
        found.sort_by_key(SocketAddr::is_ipv4);
        // One address of each family in turn, starting with IPv6.
        let split = found.partition_point(SocketAddr::is_ipv6);
        let (six, four) = found.split_at(split);
        let count = six.len().max(four.len());
        let ordered = (0..count)
            .flat_map(|at| [six.get(at), four.get(at)])
            .flatten();
        let mut tries: FuturesUnordered<_> = ordered
            .enumerate()
            .map(|(turn, address)| async move {
                tokio::time::sleep(Duration::from_millis(250) * turn as u32).await;
                TcpStream::connect(address).await
            })
            .collect();
        while let Some(result) = tries.next().await {
            if let Ok(stream) = result {
                stream.set_nodelay(true).ok();
                return Some(stream);
            }
        }
        None
    };
    timeout(CONNECT, race)
        .await
        .ok()
        .flatten()
        .ok_or(Error::Offline)
}

async fn connect_through(
    tcp: &mut TcpStream,
    hop: &Hop,
    host: &str,
    port: u16,
) -> Result<(), Error> {
    let host = if host.contains(':') {
        format!("[{host}]")
    } else {
        host.to_owned()
    };
    let mut ask = format!("CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n");
    if let Some((user, password)) = &hop.login {
        let login = base64_encode(format!("{user}:{password}").as_bytes());
        ask.push_str(&format!("Proxy-Authorization: Basic {login}\r\n"));
    }
    ask.push_str("\r\n");
    tcp.write_all(ask.as_bytes())
        .await
        .map_err(|_| Error::Proxy)?;
    // One byte at a time, because what follows the head belongs to the server.
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() > 8192 {
            return Err(Error::Proxy);
        }
        head.push(tcp.read_u8().await.map_err(|_| Error::Proxy)?);
    }
    let status = head.split(|byte| *byte == b' ').nth(1).unwrap_or_default();
    match status {
        [b'2', _, _] => Ok(()),
        // The proxy works and could not reach the server.
        b"502" | b"503" | b"504" => Err(Error::Offline),
        _ => Err(Error::Proxy),
    }
}

async fn socks(tcp: &mut TcpStream, hop: &Hop, host: &str, port: u16) -> Result<(), Error> {
    let broken = |_: io::Error| Error::Proxy;
    let methods: &[u8] = if hop.login.is_some() {
        &[5, 2, 0, 2]
    } else {
        &[5, 1, 0]
    };
    tcp.write_all(methods).await.map_err(broken)?;
    let mut answer = [0; 2];
    tcp.read_exact(&mut answer).await.map_err(broken)?;
    match (answer, &hop.login) {
        ([5, 0], _) => {}
        ([5, 2], Some((user, password))) => {
            let (Ok(user_length), Ok(password_length)) =
                (u8::try_from(user.len()), u8::try_from(password.len()))
            else {
                return Err(Error::Proxy);
            };
            let mut login = vec![1, user_length];
            login.extend_from_slice(user.as_bytes());
            login.push(password_length);
            login.extend_from_slice(password.as_bytes());
            tcp.write_all(&login).await.map_err(broken)?;
            tcp.read_exact(&mut answer).await.map_err(broken)?;
            if answer[1] != 0 {
                return Err(Error::Proxy);
            }
        }
        _ => return Err(Error::Proxy),
    }
    let mut ask = vec![5, 1, 0];
    match host.parse() {
        Ok(IpAddr::V4(address)) => {
            ask.push(1);
            ask.extend_from_slice(&address.octets());
        }
        Ok(IpAddr::V6(address)) => {
            ask.push(4);
            ask.extend_from_slice(&address.octets());
        }
        // The proxy looks the name up, so that no DNS request leaves the device.
        Err(_) => {
            let length = u8::try_from(host.len())
                .map_err(|_| Error::Invalid("The address is not valid".into()))?;
            ask.extend_from_slice(&[3, length]);
            ask.extend_from_slice(host.as_bytes());
        }
    }
    ask.extend_from_slice(&port.to_be_bytes());
    tcp.write_all(&ask).await.map_err(broken)?;
    let mut head = [0; 4];
    tcp.read_exact(&mut head).await.map_err(broken)?;
    match head[1] {
        0 => {}
        // The network, the host or the port cannot be reached from there.
        3..=6 => return Err(Error::Offline),
        _ => return Err(Error::Proxy),
    }
    let rest = match head[3] {
        1 => 4,
        4 => 16,
        3 => usize::from(tcp.read_u8().await.map_err(broken)?),
        _ => return Err(Error::Proxy),
    };
    let mut bound = vec![0; rest + 2];
    tcp.read_exact(&mut bound).await.map_err(broken)?;
    Ok(())
}

/// A connection, encrypted or not.
pub struct Stream {
    io: Io,
    h2: bool,
    proxied: bool,
}

enum Io {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

impl From<TcpStream> for Stream {
    fn from(tcp: TcpStream) -> Self {
        Self {
            io: Io::Plain(tcp),
            h2: false,
            proxied: false,
        }
    }
}

impl Connection for Stream {
    fn connected(&self) -> Connected {
        let connected = Connected::new().proxy(self.proxied);
        if self.h2 {
            connected.negotiated_h2()
        } else {
            connected
        }
    }
}

impl AsyncRead for Stream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match &mut self.io {
            Io::Plain(tcp) => Pin::new(tcp).poll_read(cx, buf),
            Io::Tls(tls) => Pin::new(tls).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for Stream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        match &mut self.io {
            Io::Plain(tcp) => Pin::new(tcp).poll_write(cx, buf),
            Io::Tls(tls) => Pin::new(tls).poll_write(cx, buf),
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match &mut self.io {
            Io::Plain(tcp) => Pin::new(tcp).poll_flush(cx),
            Io::Tls(tls) => Pin::new(tls).poll_flush(cx),
        }
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match &mut self.io {
            Io::Plain(tcp) => Pin::new(tcp).poll_shutdown(cx),
            Io::Tls(tls) => Pin::new(tls).poll_shutdown(cx),
        }
    }
}

fn tls(trust: &Trust, protocols: &[&[u8]]) -> Result<ClientConfig, Error> {
    static KNOWN: Mutex<Option<HashMap<String, ClientConfig>>> = Mutex::new(None);
    let key = format!("{trust:?}");
    let mut known = lock(&KNOWN);
    let known = known.get_or_insert_default();
    let mut config = match known.get(&key) {
        Some(config) => config.clone(),
        None => {
            let crypto = Arc::new(provider());
            let verifier = Verifier {
                system: match trust {
                    Trust::System => Some(system()?),
                    _ => None,
                },
                pin: match trust {
                    Trust::Pinned(pin) => Some(plain_fingerprint(pin)),
                    _ => None,
                },
                schemes: crypto.signature_verification_algorithms.supported_schemes(),
                provider: crypto.clone(),
            };
            let config = ClientConfig::builder_with_provider(crypto)
                .with_safe_default_protocol_versions()
                .map_err(|_| Error::Certificate { fingerprint: None })?
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(verifier))
                .with_no_client_auth();
            known.insert(key, config.clone());
            config
        }
    };
    config.alpn_protocols = protocols.iter().map(|name| name.to_vec()).collect();
    Ok(config)
}

/// A fingerprint as people paste it, with colons and capitals or without.
pub fn plain_fingerprint(text: &str) -> String {
    text.chars()
        .filter(char::is_ascii_hexdigit)
        .map(|digit| digit.to_ascii_lowercase())
        .collect()
}

/// Ring builds for Android with the NDK alone. The other provider adds post-quantum key exchange
/// and needs CMake.
#[expect(deprecated, reason = "see above")]
fn provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// Android's own certificate folders, for when the host did not export them. The first is
/// updated through the Play system and replaces the second.
const ANDROID_ROOTS: [&str; 2] = [
    "/apex/com.android.conscrypt/cacerts",
    "/system/etc/security/cacerts",
];

fn system() -> Result<Arc<WebPkiServerVerifier>, Error> {
    static SYSTEM: OnceLock<Arc<WebPkiServerVerifier>> = OnceLock::new();
    if let Some(system) = SYSTEM.get() {
        return Ok(system.clone());
    }
    let mut found = rustls_native_certs::load_native_certs().certs;
    for folder in ANDROID_ROOTS {
        if found.is_empty() {
            let folder = std::path::Path::new(folder);
            found = rustls_native_certs::load_certs_from_paths(None, Some(folder)).certs;
        }
    }
    let mut roots = rustls::RootCertStore::empty();
    roots.add_parsable_certificates(found);
    let crypto = Arc::new(provider());
    let verifier = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), crypto)
        .build()
        .map_err(|error| {
            log::error!("no trusted certificates: {error}");
            Error::Certificate { fingerprint: None }
        })?;
    Ok(SYSTEM.get_or_init(|| verifier).clone())
}

/// Accepts what the server's trust setting allows and names the certificate it refuses, so that
/// the user can pin it.
#[derive(Debug)]
struct Verifier {
    system: Option<Arc<WebPkiServerVerifier>>,
    pin: Option<String>,
    provider: Arc<rustls::crypto::CryptoProvider>,
    schemes: Vec<SignatureScheme>,
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        leaf: &CertificateDer<'_>,
        chain: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let accepted = match (&self.system, &self.pin) {
            (Some(system), _) => system
                .verify_server_cert(leaf, chain, name, ocsp, now)
                .is_ok(),
            (None, Some(pin)) => sha256_hex(leaf) == *pin,
            (None, None) => true,
        };
        if accepted {
            return Ok(ServerCertVerified::assertion());
        }
        let refused = Carried(Error::Certificate {
            fingerprint: Some(sha256_hex(leaf)),
        });
        Err(CertificateError::Other(OtherError(Arc::new(refused))).into())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let known = &self.provider.signature_verification_algorithms;
        rustls::crypto::verify_tls12_signature(message, cert, dss, known)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let known = &self.provider.signature_verification_algorithms;
        rustls::crypto::verify_tls13_signature(message, cert, dss, known)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.schemes.clone()
    }
}

fn handshake_error(error: &io::Error) -> Error {
    match error.get_ref().and_then(|inner| inner.downcast_ref()) {
        Some(rustls::Error::InvalidCertificate(CertificateError::Other(OtherError(other)))) => {
            match other.downcast_ref::<Carried>() {
                Some(Carried(error)) => error.clone(),
                None => Error::Certificate { fingerprint: None },
            }
        }
        Some(rustls::Error::InvalidCertificate(_)) => Error::Certificate { fingerprint: None },
        // Usually a server that speaks plain HTTP on this port.
        Some(rustls::Error::InvalidMessage(_)) => {
            Error::Invalid("The server does not use HTTPS on this port".into())
        }
        _ => Error::Offline,
    }
}
