//! Live updates: SignalR for the Servarr applications, socket.io for Bazarr, by long polling. An event only says
//! what changed. The stored answers become old and the screens load again.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use http::HeaderValue;
use model::{AppType, BoxFuture, Error, Event, Method, Result, ServerId};
use serde_json::Value;
use tokio::sync::Notify;
use tokio::time::{Instant, sleep, sleep_until, timeout};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{self, Message};

use crate::address::join;
use crate::core::{Core, Target};
use crate::lock;
use crate::net::{Stream, open};

#[derive(Default)]
pub struct Live {
    wanted: Mutex<Vec<ServerId>>,
    running: Mutex<HashMap<ServerId, Running>>,
    hurry: Notify,
}

struct Running {
    revision: (u64, u64),
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Live {
    /// Lets broken connections try again at once.
    pub fn hurry(&self) {
        self.hurry.notify_waiters();
    }
}

/// Ends the messages of SignalR.
const MARK: char = '\u{1e}';
/// Servers send something at least every 25 seconds.
const SILENCE: Duration = Duration::from_secs(60);

impl Core {
    pub fn watch(self: &Arc<Self>, servers: Vec<ServerId>) {
        *lock(&self.live.wanted) = servers;
        self.rewatch();
    }

    /// Starts and stops connections to match what is wanted and how servers are configured.
    pub fn rewatch(self: &Arc<Self>) {
        let wanted = lock(&self.live.wanted).clone();
        let mut running = lock(&self.live.running);
        let revisions: HashMap<_, _> = wanted
            .into_iter()
            .filter_map(|id| Some((id.clone(), self.revision(&id)?)))
            .collect();
        let mut ended = Vec::new();
        running.retain(|id, run| {
            let keep = revisions.get(id) == Some(&run.revision);
            if !keep {
                ended.push(id.clone());
            }
            keep
        });
        for (id, revision) in revisions {
            running.entry(id.clone()).or_insert_with(|| Running {
                revision,
                task: tokio::spawn(self.clone().keep_live(id)),
            });
        }
        drop(running);
        for server in ended {
            self.emit(Event::Live {
                server,
                connected: false,
            });
        }
    }

    async fn keep_live(self: Arc<Self>, id: ServerId) {
        let mut tries = 0;
        let mut was_connected = false;
        loop {
            let started = Instant::now();
            let result = self.live_session(&id, &mut was_connected, &mut tries).await;
            self.emit(Event::Live {
                server: id.clone(),
                connected: false,
            });
            if started.elapsed() > Duration::from_secs(60) {
                tries = 0;
            }
            // A server that refuses the login will do so for a while.
            let refused = matches!(result, Err(Error::Unauthorized | Error::SecretsLost));
            let base = self.options.pause.as_secs_f64() * 2.5;
            let pause = match refused {
                true => base * 60.0,
                false => (base * f64::from(1_u32 << tries.min(6))).min(base * 60.0),
            };
            tries += 1;
            tokio::select! {
                () = sleep(Duration::from_secs_f64(pause * (0.7 + 0.6 * self.jitter()))) => {}
                () = self.live.hurry.notified() => tries = 0,
            }
        }
    }

    async fn live_session(
        self: &Arc<Self>,
        id: &ServerId,
        was_connected: &mut bool,
        tries: &mut u32,
    ) -> Result<()> {
        let target = self.target(id).await?;
        let mut line = Box::pin(self.connect(&target)).await?;
        let bazarr = target.app == AppType::Bazarr;
        if !bazarr {
            let hello = format!("{{\"protocol\":\"json\",\"version\":1}}{MARK}");
            line.say(hello).await?;
        }
        let mut greeted = false;
        let mut changed: BTreeSet<String> = BTreeSet::new();
        let mut window = self.options.gather;
        let mut announce = Instant::now();
        let mut last_announced = Instant::now();
        let mut heartbeat = tokio::time::interval(Duration::from_secs(15));
        let mut silence = Instant::now() + SILENCE;
        loop {
            let text = tokio::select! {
                text = line.next() => text?,
                _ = heartbeat.tick() => {
                    if !bazarr && greeted {
                        line.say(format!("{{\"type\":6}}{MARK}")).await?;
                    }
                    continue;
                }
                () = sleep_until(silence) => return Err(Error::Timeout),
                () = sleep_until(announce), if !changed.is_empty() => {
                    let prefixes = std::mem::take(&mut changed).into_iter().collect();
                    self.expire(id, prefixes).await;
                    last_announced = Instant::now();
                    continue;
                }
            };
            silence = Instant::now() + SILENCE;
            for packet in text.split(MARK).filter(|packet| !packet.is_empty()) {
                let heard = if bazarr {
                    hear_bazarr(packet)
                } else {
                    hear_servarr(packet, greeted)
                };
                match heard {
                    Heard::Nothing => {}
                    Heard::Answer(answer) => line.say(answer.to_owned()).await?,
                    Heard::Welcome => {
                        greeted = true;
                        *tries = 0;
                        self.emit(Event::Live {
                            server: id.clone(),
                            connected: true,
                        });
                        // Whatever happened during the gap was missed.
                        if std::mem::replace(was_connected, true) {
                            self.expire(id, vec![String::new()]).await;
                        }
                    }
                    Heard::Goodbye => return Err(Error::Offline),
                    Heard::Refused => return Err(Error::Unauthorized),
                    Heard::Changed(names) => {
                        if changed.is_empty() {
                            // A refresh of a whole library sends events for minutes. Screens
                            // then load at most every five seconds.
                            window = match last_announced.elapsed() < window * 4 {
                                true => (window * 2).min(Duration::from_secs(5)),
                                false => self.options.gather,
                            };
                            announce = Instant::now() + window;
                        }
                        let prefix = api::Arr::new(id, target.app).path("");
                        changed.extend(names.iter().map(|name| format!("{prefix}{name}")));
                    }
                }
            }
        }
    }

    async fn connect(self: &Arc<Self>, target: &Arc<Target>) -> Result<Line> {
        if target.app != AppType::Bazarr {
            return self.socket(target).await;
        }
        // The web server that Bazarr comes with cannot hold a socket.
        let poll = Poll {
            core: self.clone(),
            target: target.clone(),
            session: None,
            asking: None,
        };
        let hello = poll.ask(None).await?;
        let session = hello.strip_prefix('0');
        let session = session.and_then(|hello| serde_json::from_str::<Value>(hello).ok());
        let session = session.ok_or_else(|| Error::Unexpected {
            detail: "not a socket.io server".into(),
        })?;
        let Some(id) = session["sid"].as_str() else {
            return Err(Error::Offline);
        };
        let mut line = Line::Poll(Poll {
            session: Some(id.to_owned()),
            ..poll
        });
        line.say("40".to_owned()).await?;
        Ok(line)
    }

    async fn socket(&self, target: &Target) -> Result<Line> {
        let url = join(&target.base_text(), "signalr/messages", &[])?;
        let invalid = || Error::Invalid("The address is not valid".into());
        let secure = url.scheme() == "https";
        let host = url.host_str().ok_or_else(invalid)?;
        let port = url.port_or_known_default().ok_or_else(invalid)?;
        let address = url.as_str().replacen("http", "ws", 1);
        let mut request = address.into_client_request().map_err(|_| invalid())?;
        // The key travels as a header, not in the address, where proxies would log it.
        request
            .headers_mut()
            .extend(self.identity(target, &url).await);
        let shake = async {
            let stream = open(&target.route, host, port, secure, &[b"http/1.1"]).await?;
            let config = WebSocketConfig::default().max_message_size(Some(16 * 1024 * 1024));
            tokio_tungstenite::client_async_with_config(request, stream, Some(config))
                .await
                .map_err(|error| match error {
                    tungstenite::Error::Http(answer) => match answer.status().as_u16() {
                        401 | 403 | 301..=308 => Error::Unauthorized,
                        404 => Error::NotFound,
                        _ => Error::Offline,
                    },
                    _ => Error::Offline,
                })
        };
        let (socket, _) = timeout(Duration::from_secs(20), shake)
            .await
            .unwrap_or(Err(Error::Timeout))?;
        Ok(Line::Socket(Box::new(socket)))
    }
}

/// A live connection: a web socket, or requests that the server answers once it has news.
enum Line {
    Socket(Box<WebSocketStream<Stream>>),
    Poll(Poll),
}

struct Poll {
    core: Arc<Core>,
    target: Arc<Target>,
    session: Option<String>,
    /// The request that waits for news. It outlives a call of `next` that was given up, because
    /// the server sends each packet once.
    asking: Option<BoxFuture<Result<String>>>,
}

impl Poll {
    /// Fetches packets, or sends one.
    fn ask(&self, packet: Option<String>) -> BoxFuture<Result<String>> {
        let (core, target, session) =
            (self.core.clone(), self.target.clone(), self.session.clone());
        Box::pin(async move {
            let mut query = vec![
                ("EIO".to_owned(), "4".to_owned()),
                ("transport".to_owned(), "polling".to_owned()),
            ];
            query.extend(session.map(|id| ("sid".to_owned(), id)));
            let url = join(&target.base_text(), "api/socket.io/", &query)?;
            let method = match packet {
                Some(_) => Method::Post,
                None => Method::Get,
            };
            let kind = HeaderValue::from_static("text/plain;charset=UTF-8");
            let body = packet.map(|packet| (kind, packet.into()));
            let reply = core.call(&target, method, url, body, SILENCE).await;
            let reply = reply.map_err(|failure| failure.error)?;
            if !reply.status.is_success() {
                return Err(crate::core::rejection(&reply, &target.key));
            }
            Ok(String::from_utf8_lossy(&reply.body).into_owned())
        })
    }
}

impl Line {
    async fn next(&mut self) -> Result<String> {
        match self {
            Self::Socket(socket) => loop {
                match socket.next().await {
                    Some(Ok(Message::Text(text))) => return Ok(text.to_string()),
                    Some(Ok(Message::Close(_)) | Err(_)) | None => return Err(Error::Offline),
                    Some(Ok(_)) => {}
                }
            },
            Self::Poll(poll) => {
                if poll.asking.is_none() {
                    poll.asking = Some(poll.ask(None));
                }
                let Some(asking) = &mut poll.asking else {
                    return Err(Error::Cancelled);
                };
                let news = asking.await;
                poll.asking = None;
                news
            }
        }
    }

    async fn say(&mut self, text: String) -> Result<()> {
        match self {
            Self::Socket(socket) => {
                let send = socket.send(Message::text(text));
                match timeout(Duration::from_secs(10), send).await {
                    Ok(Ok(())) => Ok(()),
                    _ => Err(Error::Offline),
                }
            }
            Self::Poll(poll) => poll.ask(Some(text)).await.map(drop),
        }
    }
}

#[derive(Debug, PartialEq)]
enum Heard {
    Nothing,
    Answer(&'static str),
    Welcome,
    Goodbye,
    Refused,
    /// Paths below the application's API.
    Changed(Vec<String>),
}

fn hear_servarr(packet: &str, greeted: bool) -> Heard {
    let Ok(message) = serde_json::from_str::<Value>(packet) else {
        return Heard::Nothing;
    };
    if !greeted {
        return match message.get("error") {
            Some(_) => Heard::Refused,
            None => Heard::Welcome,
        };
    }
    match message.get("type").and_then(Value::as_i64) {
        Some(1) => {
            let name = message.pointer("/arguments/0/name").and_then(Value::as_str);
            name.map_or(Heard::Nothing, |name| changed(servarr_paths(name)))
        }
        Some(7) => Heard::Goodbye,
        _ => Heard::Nothing,
    }
}

fn changed(paths: Vec<String>) -> Heard {
    if paths.is_empty() {
        Heard::Nothing
    } else {
        Heard::Changed(paths)
    }
}

/// What to load again for an event. Its name is that of the changed resource.
fn servarr_paths(name: &str) -> Vec<String> {
    let name = name.to_ascii_lowercase();
    let paths: &[&str] = match name.as_str() {
        "version" | "" => &[],
        "movie" => &["movie", "collection", "calendar", "wanted"],
        "moviefile" => &["movie", "extrafile", "calendar", "wanted", "history"],
        "series" | "episode" => &["series", "episode", "calendar", "wanted"],
        "episodefile" => &["episode", "series", "calendar", "wanted", "history"],
        "artist" | "album" | "track" => &["artist", "album", "track", "calendar", "wanted"],
        "trackfile" => &["track", "album", "artist", "calendar", "wanted", "history"],
        "queue" | "queue/details" | "queue/status" => &["queue"],
        "tag" => &["tag"],
        other => {
            let plain = other
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte == b'/');
            return if plain && other.len() < 64 {
                vec![other.to_owned()]
            } else {
                Vec::new()
            };
        }
    };
    paths.iter().map(|path| (*path).to_owned()).collect()
}

/// Reads a packet of Engine.IO 4, whose messages are packets of socket.io.
fn hear_bazarr(packet: &str) -> Heard {
    let Some(kind) = packet.get(..1) else {
        return Heard::Nothing;
    };
    match kind {
        "0" => Heard::Answer("40"),
        "1" => Heard::Goodbye,
        "2" => Heard::Answer("3"),
        "4" => match packet.get(1..2) {
            Some("0") => Heard::Welcome,
            Some("1") => Heard::Goodbye,
            Some("4") => Heard::Refused,
            Some("2") => {
                let event = packet
                    .get(2..)
                    .and_then(|event| serde_json::from_str::<Value>(event).ok());
                let kind = event.as_ref().and_then(|event| {
                    (event.get(0)?.as_str()? == "data")
                        .then(|| event.pointer("/1/type")?.as_str())
                        .flatten()
                });
                kind.map_or(Heard::Nothing, |kind| changed(bazarr_paths(kind)))
            }
            _ => Heard::Nothing,
        },
        _ => Heard::Nothing,
    }
}

fn bazarr_paths(kind: &str) -> Vec<String> {
    let paths: &[&str] = match kind.trim_start_matches("reset-") {
        "series" => &["series", "episodes"],
        "episode" => &["episodes", "series"],
        "episode-wanted" => &["episodes", "series", "badges"],
        "episode-history" => &["episodes/history", "history"],
        "episode-blacklist" => &["episodes/blacklist"],
        "movie" => &["movies"],
        "movie-wanted" => &["movies", "badges"],
        "movie-history" => &["movies/history", "history"],
        "movie-blacklist" => &["movies/blacklist"],
        "badges" => &["badges"],
        "task" => &["system/tasks"],
        "jobs" => &["system/jobs"],
        "languages" => &["system/languages"],
        "settings" => &["system", "providers"],
        _ => &[],
    };
    paths.iter().map(|path| (*path).to_owned()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &[&str]) -> Heard {
        Heard::Changed(names.iter().map(|name| (*name).to_owned()).collect())
    }

    #[test]
    fn servarr_messages() {
        assert_eq!(hear_servarr("{}", false), Heard::Welcome);
        assert_eq!(hear_servarr("{\"error\":\"x\"}", false), Heard::Refused);
        assert_eq!(hear_servarr("{\"type\":6}", true), Heard::Nothing);
        assert_eq!(hear_servarr("{\"type\":7}", true), Heard::Goodbye);
        assert_eq!(hear_servarr("not json", true), Heard::Nothing);
        let event = |name: &str| {
            format!(
                "{{\"type\":1,\"target\":\"receiveMessage\",\"arguments\":[{{\"name\":\"{name}\",\
                 \"body\":{{\"action\":\"updated\"}}}}]}}"
            )
        };
        assert_eq!(
            hear_servarr(&event("queue/status"), true),
            paths(&["queue"])
        );
        assert_eq!(hear_servarr(&event("health"), true), paths(&["health"]));
        assert_eq!(hear_servarr(&event("version"), true), Heard::Nothing);
        assert_eq!(hear_servarr(&event("../x?y"), true), Heard::Nothing);
    }

    #[test]
    fn bazarr_messages() {
        assert_eq!(hear_bazarr("0{\"sid\":\"x\"}"), Heard::Answer("40"));
        assert_eq!(hear_bazarr("2"), Heard::Answer("3"));
        assert_eq!(hear_bazarr("40{\"sid\":\"x\"}"), Heard::Welcome);
        assert_eq!(hear_bazarr("44{\"message\":\"no\"}"), Heard::Refused);
        let event = "42[\"data\",{\"type\":\"movie\",\"action\":\"update\",\"payload\":7}]";
        assert_eq!(hear_bazarr(event), paths(&["movies"]));
        assert_eq!(
            hear_bazarr("42[\"data\",{\"type\":\"message\"}]"),
            Heard::Nothing
        );
        assert_eq!(hear_bazarr("42[\"other\"]"), Heard::Nothing);
        assert_eq!(hear_bazarr("42nonsense"), Heard::Nothing);
        assert_eq!(hear_bazarr("é"), Heard::Nothing);
    }
}
