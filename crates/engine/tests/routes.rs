//! Proxies, certificates and live connections, which all share one way to connect.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use futures::executor::block_on;
use futures::{SinkExt, StreamExt};
use model::*;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};

const MOVIES: &str = "api/v3/movie";

fn certificate() -> (rustls::ServerConfig, String) {
    let made = rcgen::generate_simple_self_signed(["127.0.0.1".into(), "secret.test".into()]);
    let made = made.unwrap();
    let der = made.cert.der().clone();
    let digest = ring::digest::digest(&ring::digest::SHA256, &der);
    let print = digest
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let key = rustls::pki_types::PrivatePkcs8KeyDer::from(made.signing_key.serialize_der());
    #[expect(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![der], key.into())
        .unwrap();
    (config, print)
}

fn save(setup: &Setup, change: impl FnOnce(&mut ServerDraft), url: &str) -> ServerId {
    let mut draft = draft(AppType::Radarr, url);
    change(&mut draft);
    block_on(setup.engine.save_server(draft)).expect("saved").id
}

fn proxy(
    kind: fn(String, u16, Option<String>) -> Proxy,
    at: &FakeProxy,
    user: Option<&str>,
) -> Proxy {
    kind(
        at.address.ip().to_string(),
        at.address.port(),
        user.map(str::to_owned),
    )
}

fn http(host: String, port: u16, user: Option<String>) -> Proxy {
    Proxy::Http { host, port, user }
}

fn socks(host: String, port: u16, user: Option<String>) -> Proxy {
    Proxy::Socks5 { host, port, user }
}

#[test]
fn a_certificate_is_refused_named_and_pinned() {
    let (config, print) = certificate();
    let fake = Fake::tls(config, |_| ok("[1]"));
    let url = format!("https://{}", fake.address);
    let setup = Setup::new();
    let id = save(&setup, |_| {}, &url);
    let refused = Error::Certificate {
        fingerprint: Some(print.clone()),
    };
    assert_eq!(setup.get(&id, MOVIES, Policy::Fresh), Err(refused.clone()));
    let trusting = |trust| {
        let mut edit = draft(AppType::Radarr, &url);
        edit.id = Some(id.clone());
        edit.trust = trust;
        block_on(setup.engine.save_server(edit)).unwrap();
        setup.get(&id, MOVIES, Policy::Refresh)
    };
    let colons: Vec<String> = print
        .as_bytes()
        .chunks(2)
        .map(|pair| String::from_utf8(pair.to_ascii_uppercase()).unwrap())
        .collect();
    assert_eq!(trusting(Trust::Pinned(colons.join(":"))).unwrap().1, None);
    assert_eq!(
        trusting(Trust::Pinned("0".repeat(64))).unwrap().1,
        Some(refused)
    );
    assert_eq!(trusting(Trust::AcceptAny).unwrap().1, None);
}

#[test]
fn https_on_a_plain_port_is_explained() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().take(1) {
            let mut stream = stream.unwrap();
            assert!(stream.read(&mut [0; 64]).unwrap() > 0);
            stream
                .write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n")
                .unwrap();
        }
    });
    let setup = Setup::new();
    let id = save(&setup, |_| {}, &format!("https://{address}"));
    let text = "The server does not use HTTPS on this port".to_owned();
    assert_eq!(
        setup.get(&id, MOVIES, Policy::Fresh),
        Err(Error::Invalid(text))
    );
}

#[test]
fn a_socks_proxy_looks_names_up_and_wants_its_login() {
    let fake = Fake::new(|_| ok("[1]"));
    let via = FakeProxy::socks(fake.address, Some(("me", "pass word")));
    let setup = Setup::new();
    let id = save(
        &setup,
        |draft| {
            draft.proxy = Some(proxy(socks, &via, Some("me")));
            draft.proxy_password = Secret::Set("pass word".into());
        },
        "http://secret.test:7878",
    );
    assert_eq!(setup.get(&id, MOVIES, Policy::Fresh).unwrap().0, "[1]");
    assert_eq!(*via.targets.lock().unwrap(), ["name secret.test:7878"]);
    let id = save(
        &setup,
        |draft| {
            draft.proxy = Some(proxy(socks, &via, Some("me")));
            draft.proxy_password = Secret::Set("wrong".into());
        },
        "http://other.test:7878",
    );
    assert_eq!(setup.get(&id, MOVIES, Policy::Fresh), Err(Error::Proxy));
    let open = FakeProxy::socks(fake.address, None);
    let id = save(
        &setup,
        |draft| draft.proxy = Some(proxy(socks, &open, None)),
        "http://unreachable.test:1",
    );
    assert_eq!(setup.get(&id, MOVIES, Policy::Fresh), Err(Error::Offline));
}

#[test]
fn an_http_proxy_carries_plain_and_encrypted_requests() {
    let fake = Fake::new(|_| ok("[1]"));
    // me:pw
    let via = FakeProxy::http(fake.address, Some("Basic bWU6cHc="));
    let setup = Setup::new();
    let with = |draft: &mut ServerDraft| {
        draft.proxy = Some(proxy(http, &via, Some("me")));
        draft.proxy_password = Secret::Set("pw".into());
    };
    let id = save(&setup, with, "http://secret.test:7878/arr");
    assert_eq!(setup.get(&id, MOVIES, Policy::Fresh).unwrap().0, "[1]");
    let plain = "GET http://secret.test:7878/arr/api/v3/movie";
    assert_eq!(*via.targets.lock().unwrap(), [plain]);

    let (config, print) = certificate();
    let secure = Fake::tls(config, |_| ok("[2]"));
    let via = FakeProxy::http(secure.address, Some("Basic bWU6cHc="));
    let id = save(
        &setup,
        |draft| {
            draft.proxy = Some(proxy(http, &via, Some("me")));
            draft.proxy_password = Secret::Set("pw".into());
            draft.trust = Trust::Pinned(print);
        },
        "https://secret.test",
    );
    assert_eq!(setup.get(&id, MOVIES, Policy::Fresh).unwrap().0, "[2]");
    assert_eq!(*via.targets.lock().unwrap(), ["CONNECT secret.test:443"]);
    // The proxy's login never reaches the server.
    assert_eq!(secure.last().header("proxy-authorization"), None);

    for url in ["http://a.test", "https://b.test"] {
        let id = save(
            &setup,
            |draft| draft.proxy = Some(proxy(http, &via, None)),
            url,
        );
        assert_eq!(
            setup.get(&id, MOVIES, Policy::Fresh),
            Err(Error::Proxy),
            "{url}"
        );
    }
}

#[test]
fn a_server_inherits_the_global_proxy_unless_it_says_otherwise() {
    let fake = Fake::new(|_| ok("[1]"));
    let via = FakeProxy::socks(fake.address, None);
    let setup = Setup::new();
    let inherits = save(&setup, |_| {}, "http://inherits.test");
    let direct = save(
        &setup,
        |draft| draft.proxy = Some(Proxy::Direct),
        &fake.url(),
    );
    let mut settings = setup.engine.settings();
    settings.proxy = proxy(socks, &via, None);
    block_on(setup.engine.save_settings(settings.clone(), Secret::Keep)).unwrap();
    assert_eq!(
        setup.get(&inherits, MOVIES, Policy::Fresh).unwrap().0,
        "[1]"
    );
    assert_eq!(setup.get(&direct, MOVIES, Policy::Fresh).unwrap().0, "[1]");
    assert_eq!(*via.targets.lock().unwrap(), ["name inherits.test:80"]);
    // Orbot that is not installed never means a direct connection.
    settings.proxy = Proxy::Orbot;
    block_on(setup.engine.save_settings(settings, Secret::Keep)).unwrap();
    let count = fake.count();
    let (_, stale) = setup.get(&inherits, MOVIES, Policy::Refresh).unwrap();
    assert_eq!(stale, Some(Error::Invalid("Orbot is not installed".into())));
    assert_eq!(fake.count(), count);
}

#[test]
fn a_dead_proxy_is_named() {
    let setup = Setup::new();
    let dead = Proxy::Socks5 {
        host: "127.0.0.1".into(),
        port: 1,
        user: None,
    };
    let id = save(&setup, |draft| draft.proxy = Some(dead), "http://a.test");
    assert_eq!(setup.get(&id, MOVIES, Policy::Fresh), Err(Error::Proxy));
}

/// A socket server: what it heard and a way to speak.
struct Socket {
    url: String,
    heard: Arc<Mutex<Vec<String>>>,
    say: tokio::sync::broadcast::Sender<String>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Socket {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn socket(greeting: &'static [&'static str]) -> Socket {
    let listener = block_on(RUNTIME.spawn(tokio::net::TcpListener::bind("127.0.0.1:0")));
    let listener = listener.unwrap().unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let heard: Arc<Mutex<Vec<String>>> = Arc::default();
    let (say, _) = tokio::sync::broadcast::channel::<String>(64);
    let (noted, speaker) = (heard.clone(), say.clone());
    let task = RUNTIME.spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let (noted, mut lines) = (noted.clone(), speaker.subscribe());
            tokio::spawn(async move {
                let first = noted.clone();
                #[allow(clippy::result_large_err)]
                let look = move |request: &Request, response: Response| {
                    let key = request
                        .headers()
                        .get("x-api-key")
                        .map(|key| key.to_str().unwrap());
                    let line = format!("{} {}", request.uri(), key.unwrap_or("no key"));
                    first.lock().unwrap().push(line);
                    Ok(response)
                };
                let Ok(mut socket) = tokio_tungstenite::accept_hdr_async(stream, look).await else {
                    return;
                };
                for line in greeting {
                    if let Some(answer) = line.strip_prefix("after ") {
                        let Some(Ok(message)) = socket.next().await else {
                            return;
                        };
                        noted.lock().unwrap().push(message.to_string());
                        socket.send(Message::text(answer.to_owned())).await.unwrap();
                    } else {
                        socket
                            .send(Message::text((*line).to_owned()))
                            .await
                            .unwrap();
                    }
                }
                loop {
                    tokio::select! {
                        line = lines.recv() => match line.unwrap().as_str() {
                            "hang up" => return,
                            line => socket.send(Message::text(line.to_owned())).await.unwrap(),
                        },
                        message = socket.next() => match message {
                            Some(Ok(message)) => noted.lock().unwrap().push(message.to_string()),
                            _ => return,
                        },
                    }
                }
            });
        }
    });
    Socket {
        url,
        heard,
        say,
        task,
    }
}

fn signalr(name: &str) -> String {
    format!(
        "{{\"type\":1,\"target\":\"receiveMessage\",\"arguments\":[{{\"name\":\"{name}\"}}]}}\u{1e}"
    )
}

struct Events(futures::channel::mpsc::UnboundedReceiver<Event>, Vec<Event>);

impl Events {
    fn wait(&mut self, wanted: &Event) {
        let start = std::time::Instant::now();
        while !self.1.contains(wanted) {
            assert!(
                start.elapsed() < Duration::from_secs(8),
                "no {wanted:?} in {:?}",
                self.1
            );
            while let Ok(event) = self.0.try_recv() {
                self.1.push(event);
            }
            std::thread::sleep(Duration::from_millis(3));
        }
    }

    fn count(&self, wanted: &Event) -> usize {
        self.1.iter().filter(|event| *event == wanted).count()
    }
}

#[test]
fn live_updates_of_a_servarr_application() {
    let server = socket(&["after {}\u{1e}"]);
    let setup = Setup::new();
    let mut events = Events(setup.engine.events(), Vec::new());
    let id = setup.add(AppType::Radarr, &format!("{}/arr", server.url));
    setup.engine.watch(vec![id.clone()]);
    let live = |connected| Event::Live {
        server: id.clone(),
        connected,
    };
    let changed = |path: &str| Event::Changed {
        server: id.clone(),
        path: path.into(),
    };
    events.wait(&live(true));
    let heard = server.heard.lock().unwrap().clone();
    assert_eq!(heard[0], format!("/arr/signalr/messages {KEY}"));
    assert_eq!(heard[1], "{\"protocol\":\"json\",\"version\":1}\u{1e}");
    // A burst becomes one event.
    for _ in 0..20 {
        server
            .say
            .send(signalr("queue/status") + &signalr("movie"))
            .unwrap();
    }
    events.wait(&changed("api/v3/queue"));
    events.wait(&changed("api/v3/movie"));
    std::thread::sleep(Duration::from_millis(150));
    events.wait(&changed("api/v3/movie"));
    assert_eq!(events.count(&changed("api/v3/queue")), 1);
    // After a gap everything may have changed.
    server.say.send("hang up".into()).unwrap();
    events.wait(&live(false));
    events.wait(&changed(""));
    assert_eq!(events.count(&live(true)), 2);
    // Nothing is watched any more.
    setup.engine.watch(Vec::new());
    std::thread::sleep(Duration::from_millis(100));
    let before = server.heard.lock().unwrap().len();
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(server.heard.lock().unwrap().len(), before);
}

#[test]
fn live_updates_of_bazarr_by_polling_through_a_proxy() {
    let news: Arc<Mutex<Vec<String>>> = Arc::default();
    let said: Arc<Mutex<Vec<String>>> = Arc::default();
    let (waiting, noted) = (news.clone(), said.clone());
    let fake = Fake::new(move |asked| {
        assert!(
            asked
                .path
                .starts_with("/bazarr/api/socket.io/?EIO=4&transport=polling")
        );
        if asked.header("x-api-key") != Some(KEY) {
            return answer(401, "");
        }
        if !asked.path.ends_with("&sid=a%2Fb") {
            return ok("0{\"sid\":\"a/b\",\"upgrades\":[]}");
        }
        if asked.method == "POST" {
            let packet = String::from_utf8(asked.body.clone()).unwrap();
            if packet == "40" {
                waiting
                    .lock()
                    .unwrap()
                    .push("40{\"sid\":\"c\"}\u{1e}2".into());
            }
            noted.lock().unwrap().push(packet);
            return ok("ok");
        }
        // The answer waits for news, as the real one does.
        for _ in 0..200 {
            if let Some(packet) = waiting.lock().unwrap().pop() {
                return ok(packet);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        ok("6")
    });
    let via = FakeProxy::socks(fake.address, None);
    let setup = Setup::new();
    let mut events = Events(setup.engine.events(), Vec::new());
    let mut draft = draft(AppType::Bazarr, "http://bazarr.test/bazarr");
    draft.proxy = Some(proxy(socks, &via, None));
    let id = block_on(setup.engine.save_server(draft)).unwrap().id;
    setup.engine.watch(vec![id.clone()]);
    events.wait(&Event::Live {
        server: id.clone(),
        connected: true,
    });
    until("the ping is answered", || {
        said.lock().unwrap().contains(&"3".to_owned())
    });
    // Two packets while the first is being announced: none may get lost.
    let packet = |kind: &str| format!("42[\"data\",{{\"type\":\"{kind}\",\"action\":\"update\"}}]");
    news.lock().unwrap().push(packet("episode-wanted"));
    events.wait(&Event::Changed {
        server: id.clone(),
        path: "api/episodes".into(),
    });
    news.lock().unwrap().push(packet("task"));
    events.wait(&Event::Changed {
        server: id,
        path: "api/system/tasks".into(),
    });
    assert_eq!(via.targets.lock().unwrap()[0], "name bazarr.test:80");
}

#[test]
fn an_edit_moves_the_live_connection() {
    let (one, two) = (socket(&["after {}\u{1e}"]), socket(&["after {}\u{1e}"]));
    let setup = Setup::new();
    let id = setup.add(AppType::Sonarr, &one.url);
    setup.engine.watch(vec![id.clone()]);
    until("the first connects", || {
        !one.heard.lock().unwrap().is_empty()
    });
    let mut edit = draft(AppType::Sonarr, &two.url);
    edit.id = Some(id);
    block_on(setup.engine.save_server(edit)).unwrap();
    until("the second connects", || {
        !two.heard.lock().unwrap().is_empty()
    });
}

#[test]
fn the_network_coming_and_going_is_told() {
    let phone = Phone::new();
    phone.online.store(false, Ordering::SeqCst);
    let setup = Setup::on(phone.clone());
    let mut events = Events(setup.engine.events(), Vec::new());
    phone.online.store(true, Ordering::SeqCst);
    setup.engine.set_visible(true);
    events.wait(&Event::Connectivity { online: true });
    // The system tells of the next change at once.
    phone.online.store(false, Ordering::SeqCst);
    phone.network.lock().unwrap()[0]
        .unbounded_send(false)
        .unwrap();
    events.wait(&Event::Connectivity { online: false });
}
