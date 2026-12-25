//! Takes over what the Kotlin app stored. The old files stay as they are, and nothing counts as
//! done until everything is stored, so an interrupted run starts again.

use std::collections::BTreeMap;
use std::path::Path;

use model::{AppType, Method, RawWrite, ServerId};
use rusqlite::{Connection, params};
use serde::Deserialize;
use serde_json::Value;

use crate::files;
use crate::state::{ProxyKind, State, StateFile, StoredProxy, StoredServer, StoredTrust};
use crate::store::{Waiting, Work, method_from};

const SERVER: &str = "arr_server_v1_";
const CHANNELS: &str = "arr_global_v1_notifications_";
const PROXY: &str = "arr_global_v1_default_proxy";
const QUEUE_DONE: &str = "kotlin-queue";

/// A value in a DataStore file.
#[derive(Clone, Debug, PartialEq)]
pub enum Preference {
    Text(String),
    Texts(Vec<String>),
    Number(i64),
    Flag(bool),
    Other,
}

impl Preference {
    fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }
}

/// One field of a protobuf message: its number, its varint, and its bytes if it has any.
fn field<'a>(rest: &mut &'a [u8]) -> Option<(u64, u64, &'a [u8])> {
    let tag = varint(rest)?;
    let (number, wire) = (tag >> 3, tag & 7);
    let take = |rest: &mut &'a [u8], count: usize| {
        let (taken, left) = rest.split_at_checked(count)?;
        *rest = left;
        Some(taken)
    };
    match wire {
        0 => Some((number, varint(rest)?, &[])),
        1 => Some((number, 0, take(rest, 8)?)),
        2 => {
            let length = usize::try_from(varint(rest)?).ok()?;
            Some((number, 0, take(rest, length)?))
        }
        5 => Some((number, 0, take(rest, 4)?)),
        _ => None,
    }
}

fn varint(rest: &mut &[u8]) -> Option<u64> {
    let mut value = 0;
    for shift in (0..64).step_by(7) {
        let (byte, left) = rest.split_first()?;
        *rest = left;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

/// Reads a Preferences DataStore file: a map from names to values, as protobuf.
pub fn preferences(bytes: &[u8]) -> BTreeMap<String, Preference> {
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let mut found = BTreeMap::new();
    let mut rest = bytes;
    while !rest.is_empty() {
        let Some((number, _, mut entry)) = field(&mut rest) else {
            break;
        };
        if number != 1 {
            continue;
        }
        let (mut name, mut value) = (None, Preference::Other);
        while let Some((number, _, bytes)) = field(&mut entry) {
            match number {
                1 => name = Some(text(bytes)),
                2 => {
                    let mut inner = bytes;
                    while let Some((kind, number, bytes)) = field(&mut inner) {
                        value = match kind {
                            1 => Preference::Flag(number != 0),
                            3 | 4 => Preference::Number(number as i64),
                            5 => Preference::Text(text(bytes)),
                            6 => {
                                let (mut set, mut all) = (bytes, Vec::new());
                                while let Some((_, _, item)) = field(&mut set) {
                                    all.push(text(item));
                                }
                                Preference::Texts(all)
                            }
                            _ => Preference::Other,
                        };
                    }
                }
                _ => {}
            }
        }
        if let Some(name) = name {
            found.insert(name, value);
        }
    }
    found
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldServer {
    id: String,
    #[serde(rename = "type")]
    app: AppType,
    #[serde(default)]
    name: String,
    base_url: String,
    #[serde(default)]
    api_key_encrypted: String,
    #[serde(default)]
    basic_auth_user: Option<String>,
    #[serde(default)]
    basic_auth_password_encrypted: Option<String>,
    #[serde(default)]
    proxy: Option<Value>,
    #[serde(default)]
    trust: Option<Value>,
    #[serde(default)]
    order: i64,
    #[serde(default)]
    created_at_millis: i64,
}

/// A proxy in the old form. Orbot was a flag beside the type.
fn proxy(old: &Value) -> StoredProxy {
    let text = |name: &str| old.get(name).and_then(Value::as_str).map(str::trim);
    let filled = |name: &str| {
        text(name)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    };
    if old.get("useOrbot") == Some(&Value::Bool(true)) {
        return StoredProxy {
            kind: ProxyKind::Orbot,
            ..StoredProxy::default()
        };
    }
    let kind = match text("type") {
        Some("HTTP") => ProxyKind::Http,
        Some("SOCKS5") => ProxyKind::Socks5,
        _ => return StoredProxy::default(),
    };
    let port = old.get("port").and_then(Value::as_u64);
    let port = port.and_then(|port| u16::try_from(port).ok()).unwrap_or(0);
    let Some(host) = filled("host").filter(|_| port != 0) else {
        // The old app connected directly when the proxy was incomplete.
        return StoredProxy::default();
    };
    StoredProxy {
        kind,
        host,
        port,
        user: filled("username"),
        password: filled("password"),
    }
}

/// The old app named the class: `dev.appolon.homelab.arr.net.TrustSpec.Pinned`.
fn trust(old: &Value) -> StoredTrust {
    let kind = old.get("type").and_then(Value::as_str).unwrap_or_default();
    match kind.rsplit('.').next() {
        Some("AcceptAny") => StoredTrust::AcceptAny,
        Some("Pinned") => {
            let pin = old.get("sha256FingerprintHex").and_then(Value::as_str);
            StoredTrust::Pinned(crate::net::plain_fingerprint(pin.unwrap_or_default()))
        }
        _ => StoredTrust::System,
    }
}

fn servers(old: &BTreeMap<String, Preference>) -> Vec<StoredServer> {
    let mut found: Vec<OldServer> = old
        .iter()
        .filter(|(name, _)| name.starts_with(SERVER))
        .filter_map(|(_, value)| serde_json::from_str(value.text()?).ok())
        .collect();
    found.sort_by(|a, b| {
        (a.order, a.created_at_millis, &a.id).cmp(&(b.order, b.created_at_millis, &b.id))
    });
    found
        .into_iter()
        .map(|server| {
            let channels = old.get(&format!("{CHANNELS}{}", server.id));
            let channels = channels.and_then(Preference::text);
            let some = |text: String| Some(text).filter(|text| !text.is_empty());
            StoredServer {
                name: some(server.name).unwrap_or_else(|| server.app.name().to_owned()),
                app: server.app,
                base_url: server.base_url.trim().trim_end_matches('/').to_owned(),
                api_key: some(server.api_key_encrypted),
                basic_user: server.basic_auth_user.and_then(some),
                basic_password: server.basic_auth_password_encrypted.and_then(some),
                proxy: server.proxy.as_ref().map(proxy),
                trust: server.trust.as_ref().map(trust).unwrap_or_default(),
                notifications: channels
                    .and_then(|text| serde_json::from_str(text).ok())
                    .unwrap_or_default(),
                revision: 1,
                id: ServerId(server.id),
            }
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OldAction {
    action_id: String,
    server_id: String,
    method: String,
    path: String,
    #[serde(default)]
    body_json: Option<String>,
    #[serde(default)]
    description: String,
    #[serde(default)]
    enqueued_at_millis: i64,
    #[serde(default)]
    attempts: u32,
}

/// What the old app put in place of a password it did not want to store.
const HIDDEN: &str = "__SECRET__";

fn waiting(action: OldAction, failed: bool, servers: &[StoredServer]) -> Option<Waiting> {
    let server = servers
        .iter()
        .find(|server| server.id.0 == action.server_id)?;
    let method = method_from(&action.method).filter(|method| *method != Method::Get)?;
    let (path, query) = action.path.split_once('?').unwrap_or((&action.path, ""));
    let path = path.trim_start_matches('/');
    // The old app left the start of some paths out, and those could never succeed.
    let path = match server.app {
        AppType::Bazarr if !path.starts_with("api/") => format!("api/{path}"),
        _ => path.to_owned(),
    };
    let api = api::Arr::new(&server.id, server.app).path("");
    let resource = path
        .strip_prefix(&api)
        .and_then(|rest| rest.split('/').next());
    let hidden = action
        .body_json
        .as_ref()
        .is_some_and(|body| body.contains(HIDDEN));
    let last_error = match (hidden, failed) {
        (true, _) => Some("This change held a password that was not kept. Make it again."),
        (_, true) => Some("It failed several times before the app was updated."),
        _ => None,
    };
    Some(Waiting {
        id: action.action_id,
        write: RawWrite {
            server: server.id.clone(),
            method,
            query: url::form_urlencoded::parse(query.as_bytes())
                .into_owned()
                .collect(),
            body: action.body_json,
            upload: None,
            description: match action.description.trim() {
                "" => format!("Change {path}"),
                text => text.to_owned(),
            },
            queueable: true,
            invalidates: resource
                .map(|name| format!("{api}{name}"))
                .into_iter()
                .collect(),
            path,
        },
        queued: action.enqueued_at_millis,
        attempts: action.attempts,
        next: 0,
        last_error: last_error.map(str::to_owned),
        failed: failed || hidden,
        sending: false,
    })
}

struct OldDatabase {
    waiting: Vec<(OldAction, bool)>,
    notifications: Option<bool>,
}

/// Reads a copy of the old database, because opening the original could write to it.
fn database(old: &Path, work_folder: &Path) -> rusqlite::Result<OldDatabase> {
    let copy = work_folder.join("arr-copy.db");
    let ends = ["", "-wal", "-journal"];
    let name = |path: &Path, end: &str| {
        let mut name = path.as_os_str().to_owned();
        name.push(end);
        std::path::PathBuf::from(name)
    };
    let clean = || {
        for end in ["", "-wal", "-journal", "-shm"] {
            std::fs::remove_file(name(&copy, end)).ok();
        }
    };
    clean();
    for end in ends {
        let from = name(old, end);
        if from.exists() && std::fs::copy(from, name(&copy, end)).is_err() {
            clean();
            return Err(rusqlite::Error::InvalidPath(old.into()));
        }
    }
    let read = || -> rusqlite::Result<OldDatabase> {
        let db = Connection::open(&copy)?;
        let rows = |scope: &str, kind: &str| -> rusqlite::Result<Vec<String>> {
            db.prepare("SELECT json FROM entities WHERE serverId = ? AND type = ? ORDER BY id")?
                .query_map(params![scope, kind], |row| row.get(0))?
                .collect()
        };
        let mut waiting = Vec::new();
        for (kind, failed) in [("action.queue", false), ("action.queue.dead", true)] {
            for json in rows("__arr_action_queue__", kind)? {
                if let Ok(action) = serde_json::from_str(&json) {
                    waiting.push((action, failed));
                }
            }
        }
        waiting.sort_by(|(a, _): &(OldAction, bool), (b, _)| {
            (a.enqueued_at_millis, &a.action_id).cmp(&(b.enqueued_at_millis, &b.action_id))
        });
        let switch = rows("__arr_servers_settings__", "servers.settings")?;
        let switch = switch
            .first()
            .and_then(|json| serde_json::from_str::<Value>(json).ok());
        Ok(OldDatabase {
            waiting,
            notifications: switch.and_then(|json| json.get("notificationsEnabled")?.as_bool()),
        })
    };
    let result = read();
    clean();
    result
}

/// Moves everything over once. `files` is the app's private folder and `folder` the engine's.
pub fn run(files: &Path, folder: &Path, state: &StateFile, work: &Work) {
    if state.read(|state| state.migrated) {
        return;
    }
    let base = files.parent().unwrap_or(files);
    let arr = base.join("app_arr").join("arr");
    let read = |path: &Path| std::fs::read(path).map(|bytes| preferences(&bytes));
    let settings = read(&arr.join("arr_settings.preferences_pb")).unwrap_or_default();
    let stores = files.join("datastore");
    let home = read(&stores.join("homelab.preferences_pb")).unwrap_or_default();
    let accounts = read(&stores.join("pocketid_accounts.preferences_pb")).unwrap_or_default();
    let sync = read(&files.join("arr_sync.preferences_pb")).unwrap_or_default();

    let key = folder.join("secrets.key");
    if !key.exists()
        && let Ok(old) = std::fs::read(arr.join("secrets").join("arr_secrets_v1.key"))
        && let Err(error) = files::replace(&key, &old)
    {
        log::error!("the key was not taken over, so this runs again: {error}");
        return;
    }
    let page = folder.join("dashboard.yml");
    if let Some(config) = home.get("config_yaml").and_then(Preference::text)
        && !page.exists()
    {
        files::replace(&page, config.as_bytes()).ok();
    }
    let text = |store: &BTreeMap<String, Preference>, name: &str| {
        let text = store.get(name).and_then(Preference::text);
        text.map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    };
    let mut next = State {
        migrated: true,
        servers: servers(&settings),
        proxy: text(&settings, PROXY)
            .and_then(|json| serde_json::from_str(&json).ok())
            .as_ref()
            .map(proxy)
            .unwrap_or_default(),
        system_theme: text(&home, "theme_source").as_deref() == Some("system"),
        pocket_id_url: text(&home, "pocketid_base_url"),
        favorites: match home.get("favorite_services") {
            Some(Preference::Texts(all)) => all.clone(),
            _ => Vec::new(),
        },
        accounts: text(&accounts, "accounts_state"),
        interval: match sync.get("arr_sync_v1_last_interval") {
            Some(Preference::Number(millis)) => u64::try_from(millis / 1000).ok(),
            _ => None,
        },
        ..State::default()
    };
    let old = arr.join("arr.db");
    if old.exists() {
        match database(&old, folder) {
            Ok(found) => {
                next.notifications = found.notifications;
                let all: Vec<Waiting> = found
                    .waiting
                    .into_iter()
                    .filter_map(|(action, failed)| waiting(action, failed, &next.servers))
                    .collect();
                if let Err(error) = work.add_once(QUEUE_DONE, &all) {
                    log::error!("the waiting changes were not taken over: {error}");
                    next.migrated = false;
                }
            }
            Err(error) => log::error!("the old database could not be read: {error}"),
        }
    } else {
        work.add_once(QUEUE_DONE, &[]).ok();
    }
    state.adopt(next);
}
