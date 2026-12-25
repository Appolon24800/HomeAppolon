use std::path::PathBuf;

use futures::channel::mpsc;

use crate::{AppType, BoxFuture, Result};

/// What the app needs from the system it runs on. `android_host` implements it over JNI and the
/// desktop preview with stand-ins. Every method may be called from any thread and none blocks
/// unless it says so.
pub trait Platform: Send + Sync + 'static {
    /// The app's private folder. On Android this is `Context.getFilesDir()`, whose parent holds
    /// what the Kotlin app stored: `app_arr/arr/` and `files/datastore/`.
    fn files_dir(&self) -> PathBuf;
    fn cache_dir(&self) -> PathBuf;

    /// Encrypts with a key that never leaves the system. Blocks. The output is the 12 byte IV
    /// followed by the AES-GCM ciphertext and tag, as the Kotlin app wrote it.
    fn seal(&self, key: KeyAlias, plain: &[u8]) -> Result<Vec<u8>>;
    /// Blocks. Answers `Error::SecretsLost` when the key is gone.
    fn open(&self, key: KeyAlias, sealed: &[u8]) -> Result<Vec<u8>>;

    fn is_online(&self) -> bool;
    /// Every change of [`Platform::is_online`] from now on.
    fn online_changes(&self) -> mpsc::UnboundedReceiver<bool> {
        mpsc::unbounded().1
    }
    /// Whether Orbot is installed.
    fn has_orbot(&self) -> bool;

    /// Opens a page in the app's own web view.
    fn open_web(&self, page: WebPage);
    /// Opens a link in the browser or in the app that owns it.
    fn open_external(&self, url: &str);
    /// The cookies the web view holds for `url`, as `name=value` pairs.
    fn web_cookies(&self, url: &str) -> BoxFuture<Vec<String>>;
    /// Replaces the web view's cookies for `url` and waits until it accepted them.
    fn set_web_cookies(&self, url: &str, cookies: Vec<String>) -> BoxFuture<Result<()>>;

    /// Empties the web view's cookies. Switching or leaving an account needs it, because the
    /// sessions of the services belong to the identity that opened them.
    fn clear_web_cookies(&self) -> BoxFuture<Result<()>> {
        Box::pin(async { Ok(()) })
    }
    /// Reads the API key from the service's own web app, with the web view's session. Only on the
    /// service's origin. `None` when it cannot within 15 seconds. Dropping the future stops it.
    fn find_api_key(&self, app: AppType, url: &str) -> BoxFuture<Option<String>> {
        let _ = (app, url);
        Box::pin(async { None })
    }

    fn notify(&self, notice: Notice);
    /// Whether the user allows notifications. Asks when `ask` is set and Android has not yet
    /// refused for good.
    fn notification_permission(&self, ask: bool) -> BoxFuture<bool>;
    /// Plans the next background check. A new plan replaces the last one.
    fn schedule_check(&self, after: std::time::Duration);

    /// Redraws home screen widgets, dynamic shortcuts and the quick settings tile.
    fn publish(&self, glance: Glance);

    fn copy(&self, text: &str, sensitive: bool);
    fn share(&self, text: &str);
    fn haptic(&self, kind: Haptic);
    /// Asks for the fingerprint, face or screen lock. True when the device has none set up.
    fn authenticate(&self, reason: &str) -> BoxFuture<bool>;
    /// Asks the user's passkey app to sign in to a site. Dropping the future takes the request back.
    fn passkey(&self, request: PasskeyRequest) -> BoxFuture<PasskeyAnswer> {
        let _ = request;
        Box::pin(async { PasskeyAnswer::Unavailable })
    }
    /// Reads one QR code with the camera. `None` when the user backs out.
    fn scan_qr(&self) -> BoxFuture<Option<String>>;
    /// Lets the user pick a file, copied into the cache folder. For subtitle uploads.
    fn pick_file(&self, mime_types: &[&str]) -> BoxFuture<Option<PathBuf>>;

    /// Material You colors as Android names them, such as `system_accent1_600`, to `0xAARRGGBB`.
    /// Empty before Android 12.
    fn system_colors(&self) -> Vec<(String, u32)>;

    /// Android's font scale, 1 by default.
    fn font_scale(&self) -> f32 {
        1.0
    }
    /// The bounding rectangles of the display cutout in dp inside the window, as left, top,
    /// right and bottom. Empty while the status bar shows, whose icons need the room beside it.
    fn cutouts(&self) -> Vec<[f32; 4]> {
        Vec::new()
    }

    /// Says whether back has something to do in the app. While it has not, Android previews the
    /// home screen under the finger and leaves the app by itself.
    fn hold_back(&self, held: bool) {
        let _ = held;
    }
    /// Whether the field that has the focus takes a number, for the keys Android shows.
    fn number_keyboard(&self, number: bool) {
        let _ = number;
    }
    /// Whether the icons of the status bar are dark, for a page with a light top.
    fn dark_status_icons(&self, dark: bool) {
        let _ = dark;
    }
}

/// The system's back gesture, for a preview of the page below. A finished gesture arrives as the
/// back action itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BackGesture {
    Started {
        right_edge: bool,
    },
    /// From 0 to 1, at a refresh of the display.
    Moved {
        progress: f32,
        time: std::time::Instant,
    },
    Cancelled,
}

/// The two keys the Kotlin app made. Their aliases must not change, or stored servers and
/// accounts are lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyAlias {
    Servers,
    Accounts,
}

impl KeyAlias {
    pub fn name(self) -> &'static str {
        match self {
            Self::Servers => "arr_secrets",
            Self::Accounts => "homelab_account_store",
        }
    }
}

/// A WebAuthn assertion to ask for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PasskeyRequest {
    /// The site's address, in whose name the app asks, as a browser does.
    pub origin: String,
    /// The server's `PublicKeyCredentialRequestOptions` as JSON.
    pub options: String,
    /// SHA-256 of the client data the app made. The passkey app signs this.
    pub client_data_hash: [u8; 32],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PasskeyAnswer {
    /// The assertion as JSON. Its client data is that of the passkey app and has to be replaced.
    Signed(String),
    Cancelled,
    /// No passkey app is there, none has a passkey for the site, or none trusts this app.
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebPage {
    pub url: String,
    pub title: String,
    /// Closes by itself once a Pocket ID session cookie appears.
    pub login: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    /// The same key replaces the notification instead of adding one.
    pub key: String,
    pub channel: Channel,
    /// Notifications of one group fold together: the server's name.
    pub group: String,
    pub title: String,
    pub body: String,
    /// A `homelab://arr/...` link the tap opens.
    pub link: String,
}

/// The ids on Android are those of the Kotlin app, so the user's channel settings survive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Channel {
    Grab,
    Import,
    Fail,
    Health,
    Disk,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Haptic {
    Tick,
    Confirm,
    Reject,
    LongPress,
}

/// What the home screen shows without opening the app.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Glance {
    pub upcoming: Vec<GlanceRow>,
    pub downloads: Vec<GlanceRow>,
    pub favorites: Vec<GlanceRow>,
    pub problems: usize,
    /// Seconds since 1970.
    pub updated_at: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GlanceRow {
    pub title: String,
    pub detail: String,
    /// 0 to 100 for a download.
    pub progress: Option<u8>,
    pub link: String,
}
