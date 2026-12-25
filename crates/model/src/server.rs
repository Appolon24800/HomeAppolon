use serde::{Deserialize, Serialize};

/// The five supported applications. The names on disk are those of the Kotlin app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum AppType {
    Radarr,
    Sonarr,
    Lidarr,
    Prowlarr,
    Bazarr,
}

impl AppType {
    pub const ALL: [Self; 5] = [
        Self::Radarr,
        Self::Sonarr,
        Self::Lidarr,
        Self::Prowlarr,
        Self::Bazarr,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Radarr => "Radarr",
            Self::Sonarr => "Sonarr",
            Self::Lidarr => "Lidarr",
            Self::Prowlarr => "Prowlarr",
            Self::Bazarr => "Bazarr",
        }
    }

    /// The name in links and routes, such as `radarr`.
    pub fn slug(self) -> &'static str {
        match self {
            Self::Radarr => "radarr",
            Self::Sonarr => "sonarr",
            Self::Lidarr => "lidarr",
            Self::Prowlarr => "prowlarr",
            Self::Bazarr => "bazarr",
        }
    }

    pub fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|app| app.slug().eq_ignore_ascii_case(slug))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ServerId(pub String);

/// A configured server as the interface sees it. It never holds a secret, only whether one is
/// stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    pub id: ServerId,
    pub app: AppType,
    pub name: String,
    /// Normalized: scheme, host, port and path prefix, no trailing slash.
    pub base_url: String,
    pub basic_user: Option<String>,
    pub has_basic_password: bool,
    /// `None` inherits the global proxy. `Some(Proxy::Direct)` overrides it.
    pub proxy: Option<Proxy>,
    pub trust: Trust,
    pub notifications: NotificationChannels,
    /// Goes up when anything that affects a connection changes. A screen holding data of an
    /// older revision reloads.
    pub revision: u64,
}

/// What the edit sheet submits. `Secret::Keep` leaves the stored value alone.
#[derive(Clone, Debug)]
pub struct ServerDraft {
    /// `None` adds a server.
    pub id: Option<ServerId>,
    pub app: AppType,
    pub name: String,
    pub base_url: String,
    pub api_key: Secret,
    pub basic_user: Option<String>,
    pub basic_password: Secret,
    pub proxy: Option<Proxy>,
    pub proxy_password: Secret,
    pub trust: Trust,
}

/// A secret on its way in. Its `Debug` output never shows the value.
#[derive(Clone, Default, PartialEq, Eq)]
pub enum Secret {
    #[default]
    Keep,
    Clear,
    Set(String),
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Keep => "Keep",
            Self::Clear => "Clear",
            Self::Set(_) => "Set(..)",
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Proxy {
    #[default]
    Direct,
    Http {
        host: String,
        port: u16,
        user: Option<String>,
    },
    Socks5 {
        host: String,
        port: u16,
        user: Option<String>,
    },
    /// Tor through Orbot, SOCKS5 on 127.0.0.1:9050, names resolved by the proxy.
    Orbot,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Trust {
    #[default]
    System,
    AcceptAny,
    /// Lowercase hex SHA-256 of the leaf certificate.
    Pinned(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationChannels {
    pub grab: bool,
    pub import: bool,
    pub fail: bool,
    pub health: bool,
    pub disk: bool,
}

impl Default for NotificationChannels {
    fn default() -> Self {
        Self {
            grab: true,
            import: true,
            fail: true,
            health: true,
            disk: true,
        }
    }
}

/// The result of a connection test.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Probe {
    pub app: AppType,
    pub version: String,
    pub instance_name: Option<String>,
}
