//! Servers, settings, favorites and accounts. They live in one small file beside the databases,
//! so that a damaged database never costs the user a server.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use model::{
    AppType, NotificationChannels, Proxy, Result, Server, ServerId, Settings, ThemeSource, Trust,
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::files;
use crate::lock;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// The data of the Kotlin app has been taken over.
    pub migrated: bool,
    #[serde(deserialize_with = "readable")]
    pub servers: Vec<StoredServer>,
    pub proxy: StoredProxy,
    pub system_theme: bool,
    pub pocket_id_url: Option<String>,
    pub notifications: Option<bool>,
    pub app_lock: bool,
    pub favorites: Vec<String>,
    /// The accounts with their sessions, sealed by the Keystore key for accounts.
    pub accounts: Option<String>,
    /// Seconds between the last two background checks.
    pub interval: Option<u64>,
    /// Goes up with the global proxy.
    pub revision: u64,
}

/// `Debug` shows only sealed values.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoredServer {
    pub id: ServerId,
    pub app: AppType,
    pub name: String,
    pub base_url: String,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub basic_user: Option<String>,
    #[serde(default)]
    pub basic_password: Option<String>,
    /// `None` inherits the global proxy.
    #[serde(default)]
    pub proxy: Option<StoredProxy>,
    #[serde(default)]
    pub trust: StoredTrust,
    #[serde(default)]
    pub notifications: NotificationChannels,
    #[serde(default)]
    pub revision: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoredProxy {
    pub kind: ProxyKind,
    pub host: String,
    pub port: u16,
    pub user: Option<String>,
    pub password: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProxyKind {
    #[default]
    Direct,
    Http,
    Socks5,
    Orbot,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StoredTrust {
    #[default]
    System,
    AcceptAny,
    Pinned(String),
}

/// One unreadable server must not take the others with it.
fn readable<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<StoredServer>, D::Error> {
    let all = Vec::<Value>::deserialize(from)?;
    Ok(all
        .into_iter()
        .filter_map(|server| serde_json::from_value(server).ok())
        .collect())
}

impl StoredProxy {
    /// `password` is already sealed.
    pub fn new(proxy: &Proxy, password: Option<String>) -> Self {
        let (kind, host, port, user) = match proxy {
            Proxy::Direct => return Self::default(),
            Proxy::Orbot => {
                return Self {
                    kind: ProxyKind::Orbot,
                    ..Self::default()
                };
            }
            Proxy::Http { host, port, user } => (ProxyKind::Http, host, *port, user),
            Proxy::Socks5 { host, port, user } => (ProxyKind::Socks5, host, *port, user),
        };
        Self {
            kind,
            host: host.trim().to_owned(),
            port,
            user: user.clone().filter(|user| !user.is_empty()),
            password,
        }
    }

    pub fn shown(&self) -> Proxy {
        let (host, port, user) = (self.host.clone(), self.port, self.user.clone());
        match self.kind {
            ProxyKind::Direct => Proxy::Direct,
            ProxyKind::Orbot => Proxy::Orbot,
            ProxyKind::Http => Proxy::Http { host, port, user },
            ProxyKind::Socks5 => Proxy::Socks5 { host, port, user },
        }
    }
}

impl From<&Trust> for StoredTrust {
    fn from(trust: &Trust) -> Self {
        match trust {
            Trust::System => Self::System,
            Trust::AcceptAny => Self::AcceptAny,
            Trust::Pinned(pin) => Self::Pinned(crate::net::plain_fingerprint(pin)),
        }
    }
}

impl From<&StoredTrust> for Trust {
    fn from(trust: &StoredTrust) -> Self {
        match trust {
            StoredTrust::System => Self::System,
            StoredTrust::AcceptAny => Self::AcceptAny,
            StoredTrust::Pinned(pin) => Self::Pinned(pin.clone()),
        }
    }
}

impl StoredServer {
    pub fn shown(&self) -> Server {
        Server {
            id: self.id.clone(),
            app: self.app,
            name: self.name.clone(),
            base_url: self.base_url.clone(),
            basic_user: self.basic_user.clone(),
            has_basic_password: self.basic_password.is_some(),
            proxy: self.proxy.as_ref().map(StoredProxy::shown),
            trust: (&self.trust).into(),
            notifications: self.notifications,
            revision: self.revision,
        }
    }
}

impl State {
    pub fn server(&self, id: &ServerId) -> Option<&StoredServer> {
        self.servers.iter().find(|server| server.id == *id)
    }

    pub fn settings(&self) -> Settings {
        Settings {
            theme: if self.system_theme {
                ThemeSource::System
            } else {
                ThemeSource::Homer
            },
            pocket_id_url: self.pocket_id_url.clone(),
            proxy: self.proxy.shown(),
            notifications: self.notifications.unwrap_or(true),
            app_lock: self.app_lock,
        }
    }
}

fn copy_of(path: &Path) -> PathBuf {
    path.with_extension("copy")
}

pub struct StateFile {
    path: PathBuf,
    /// Held during a change, so that reading never waits for the disk.
    changing: Mutex<()>,
    state: Mutex<Arc<State>>,
}

impl StateFile {
    /// Reads the file. A damaged one is set aside, and the caller migrates again.
    pub fn open(folder: &Path) -> Result<Self> {
        let path = folder.join("state.json");
        let state = match std::fs::read(&path) {
            Ok(text) => serde_json::from_slice(&text).unwrap_or_else(|_| {
                log::error!("the state file was damaged and set aside");
                files::set_aside(&path);
                let copy = std::fs::read(copy_of(&path)).ok();
                let copy = copy.and_then(|text| serde_json::from_slice(&text).ok());
                copy.unwrap_or_default()
            }),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => State::default(),
            Err(error) => return Err(files::failed(&error)),
        };
        Ok(Self {
            path,
            changing: Mutex::default(),
            state: Mutex::new(Arc::new(state)),
        })
    }

    pub fn read<T>(&self, look: impl FnOnce(&State) -> T) -> T {
        let state = lock(&self.state).clone();
        look(&state)
    }

    /// Uses a state although the disk may not take it. The next start finds the old one.
    pub fn adopt(&self, next: State) {
        if let Err(error) = self.change(|state| {
            *state = next.clone();
            Ok(())
        }) {
            log::error!("the state was not stored: {error}");
            *lock(&self.state) = Arc::new(next);
        }
    }

    /// Changes the state on disk first, then in memory. When either `change` or the disk fails,
    /// nothing changed. Blocks.
    pub fn change<T>(&self, change: impl FnOnce(&mut State) -> Result<T>) -> Result<T> {
        let _changing = lock(&self.changing);
        let state = lock(&self.state).clone();
        let mut next = State::clone(&state);
        let result = change(&mut next)?;
        if next != *state {
            let text = serde_json::to_vec_pretty(&next).map_err(|_| model::Error::Storage {
                detail: "the settings could not be written".into(),
            })?;
            files::replace(&self.path, &text)?;
            files::replace(&copy_of(&self.path), &text).ok();
            *lock(&self.state) = Arc::new(next);
        }
        Ok(result)
    }
}
