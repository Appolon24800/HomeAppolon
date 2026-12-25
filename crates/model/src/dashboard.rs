use std::collections::BTreeMap;

/// The Homer dashboard, already cleaned up: every service has a name, icons are absolute URLs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dashboard {
    pub title: String,
    pub subtitle: Option<String>,
    pub groups: Vec<ServiceGroup>,
    pub links: Vec<Link>,
    pub light: Palette,
    pub dark: Palette,
    /// The last fetch failed and this is the stored copy.
    pub offline: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ServiceGroup {
    pub name: String,
    /// A Font Awesome class, such as `fas fa-server`.
    pub icon: Option<String>,
    pub services: Vec<Service>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Service {
    /// The trimmed URL. Favorites are stored under it.
    pub id: String,
    pub name: String,
    pub subtitle: Option<String>,
    pub tag: Option<String>,
    pub keywords: Option<String>,
    pub logo: Option<String>,
    pub url: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Link {
    pub name: String,
    pub icon: Option<String>,
    pub url: String,
}

/// Homer's color names, such as `highlight-primary`, to `0xRRGGBBAA`.
pub type Palette = BTreeMap<String, u32>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Banner {
    pub title: Option<String>,
    pub content: Option<String>,
}

/// A Pocket ID identity. Its session cookies stay in the engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub id: String,
    pub username: String,
    pub email: Option<String>,
    pub display_name: Option<String>,
    /// Where the account's picture is. Anyone may read it.
    pub picture: Option<String>,
    pub is_admin: bool,
    pub active: bool,
    /// The server no longer accepts the stored session.
    pub expired: bool,
}

/// A sign-in approved on another device or in the browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceLogin {
    pub code: String,
    pub url: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeSource {
    /// The colors of the dashboard's configuration.
    #[default]
    Homer,
    /// Material You, from the wallpaper.
    System,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub theme: ThemeSource,
    /// `None` until the user changes it.
    pub pocket_id_url: Option<String>,
    pub proxy: crate::Proxy,
    pub notifications: bool,
    pub app_lock: bool,
}
