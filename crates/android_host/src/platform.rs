//! `model::Platform` for Android.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use futures::channel::mpsc;
use jni::errors::Error as JniError;
use model::{
    AppType, BoxFuture, Channel, Error, Glance, Haptic, KeyAlias, Notice, PasskeyAnswer,
    PasskeyRequest, Platform, Result, WebPage,
};

use crate::answers::{ask, ask_until_dropped};
use crate::java::{Host, call};
use crate::{glance, interface, process, web};

/// Android runs a job no sooner than this anyway when the app is not in front.
const SOONEST: Duration = Duration::from_secs(15 * 60);
const LATEST: Duration = Duration::from_secs(24 * 60 * 60);

pub(crate) struct Android;

static ONLINE: Mutex<Vec<mpsc::UnboundedSender<bool>>> = Mutex::new(Vec::new());

/// The network came or went.
pub(crate) fn connectivity(online: bool) {
    process::lock(&ONLINE).retain(|sender| sender.unbounded_send(online).is_ok());
}

/// Seals or opens. The outer error is a Keystore that did not answer.
fn keystore(
    what: &str,
    run: impl FnOnce(&mut jni::Env) -> Result<Option<Vec<u8>>, JniError>,
) -> Result<Vec<u8>> {
    match call(what, run) {
        Some(Some(bytes)) => Ok(bytes),
        Some(None) => Err(Error::SecretsLost),
        None => Err(Error::Storage {
            detail: "the Android Keystore did not answer".into(),
        }),
    }
}

impl Platform for Android {
    fn files_dir(&self) -> PathBuf {
        process::files()
    }

    fn cache_dir(&self) -> PathBuf {
        process::cache()
    }

    fn seal(&self, key: KeyAlias, plain: &[u8]) -> Result<Vec<u8>> {
        keystore("sealing", |env| {
            let alias = env.new_string(key.name())?;
            let plain = env.byte_array_from_slice(plain)?;
            let sealed = Host::seal(env, &alias, &plain)?;
            env.convert_byte_array(&sealed).map(Some)
        })
    }

    fn open(&self, key: KeyAlias, sealed: &[u8]) -> Result<Vec<u8>> {
        keystore("opening", |env| {
            let alias = env.new_string(key.name())?;
            let sealed = env.byte_array_from_slice(sealed)?;
            let plain = Host::open(env, &alias, &sealed)?;
            match plain.is_null() {
                true => Ok(None),
                false => env.convert_byte_array(&plain).map(Some),
            }
        })
    }

    fn is_online(&self) -> bool {
        // A wrong yes only costs a failed request.
        call("reading the network", |env| Host::is_online(env)).unwrap_or(true)
    }

    fn online_changes(&self) -> mpsc::UnboundedReceiver<bool> {
        let (sender, receiver) = mpsc::unbounded();
        process::lock(&ONLINE).push(sender);
        receiver
    }

    fn has_orbot(&self) -> bool {
        call("looking for Orbot", |env| Host::has_orbot(env)).unwrap_or(false)
    }

    fn open_web(&self, page: WebPage) {
        // A sign-in page is Pocket ID itself.
        let auth = match page.login {
            true => page.url.clone(),
            false => process::client()
                .ok()
                .and_then(|client| client.settings().pocket_id_url)
                .unwrap_or_default(),
        };
        call("opening a page", |env| {
            let url = env.new_string(&page.url)?;
            let title = env.new_string(&page.title)?;
            let auth = env.new_string(auth)?;
            Host::open_web(env, &url, &title, page.login, &auth)
        });
    }

    fn open_external(&self, url: &str) {
        call("opening a link", |env| {
            let url = env.new_string(url)?;
            Host::open_external(env, &url)
        });
    }

    fn web_cookies(&self, url: &str) -> BoxFuture<Vec<String>> {
        let cookies = ask("reading cookies", |env, token| {
            let url = env.new_string(url)?;
            Host::web_cookies(env, token, &url)
        });
        Box::pin(async move { lines(cookies.await) })
    }

    fn set_web_cookies(&self, url: &str, cookies: Vec<String>) -> BoxFuture<Result<()>> {
        let values = match web::set_cookie_values(url, &cookies) {
            Ok(values) => values.join("\n"),
            Err(error) => return Box::pin(async { Err(error) }),
        };
        let saved = ask("saving cookies", |env, token| {
            let url = env.new_string(url)?;
            let values = env.new_string(values)?;
            Host::set_web_cookies(env, token, &url, &values)
        });
        Box::pin(async move { cookies_done(saved.await) })
    }

    fn clear_web_cookies(&self) -> BoxFuture<Result<()>> {
        let cleared = ask("clearing cookies", |env, token| {
            Host::clear_web_cookies(env, token)
        });
        Box::pin(async move { cookies_done(cleared.await) })
    }

    fn find_api_key(&self, app: AppType, url: &str) -> BoxFuture<Option<String>> {
        ask_until_dropped(
            "looking for an API key",
            |env, token| {
                let app = env.new_string(app.name())?;
                let url = env.new_string(url)?;
                Host::find_key(env, token, &app, &url)
            },
            |env, token| Host::stop_finding(env, token),
        )
    }

    fn notify(&self, notice: Notice) {
        call("posting a notification", |env| {
            let key = env.new_string(&notice.key)?;
            let channel = env.new_string(channel_id(notice.channel))?;
            let group = env.new_string(&notice.group)?;
            let title = env.new_string(&notice.title)?;
            let body = env.new_string(&notice.body)?;
            let link = env.new_string(&notice.link)?;
            Host::notice(env, &key, &channel, &group, &title, &body, &link)
        });
    }

    fn notification_permission(&self, asks: bool) -> BoxFuture<bool> {
        let allowed = ask("asking for notifications", |env, token| {
            Host::notification_permission(env, token, asks)
        });
        Box::pin(async move { allowed.await.is_some() })
    }

    fn schedule_check(&self, after: Duration) {
        let millis = after.clamp(SOONEST, LATEST).as_millis();
        call("planning a check", |env| {
            Host::schedule_check(env, i64::try_from(millis).unwrap_or(i64::MAX))
        });
    }

    fn publish(&self, glance: Glance) {
        match glance::save(&process::files(), &glance) {
            Ok(true) => {
                call("updating the home screen", |env| Host::glance_changed(env));
            }
            Ok(false) => {}
            Err(error) => log::warn!("platform: cannot save the home screen's data: {error}"),
        }
    }

    fn copy(&self, text: &str, sensitive: bool) {
        call("copying", |env| {
            let text = env.new_string(text)?;
            Host::copy(env, &text, sensitive)
        });
    }

    fn share(&self, text: &str) {
        call("sharing", |env| {
            let text = env.new_string(text)?;
            Host::share(env, &text)
        });
    }

    fn haptic(&self, kind: Haptic) {
        let kind = match kind {
            Haptic::Tick => 0,
            Haptic::Confirm => 1,
            Haptic::Reject => 2,
            Haptic::LongPress => 3,
        };
        call("a vibration", |env| Host::haptic(env, kind));
    }

    fn authenticate(&self, reason: &str) -> BoxFuture<bool> {
        let passed = ask("asking for the screen lock", |env, token| {
            let reason = env.new_string(reason)?;
            Host::authenticate(env, token, &reason)
        });
        Box::pin(async move { passed.await.is_some() })
    }

    fn passkey(&self, request: PasskeyRequest) -> BoxFuture<PasskeyAnswer> {
        let answer = ask_until_dropped(
            "asking for a passkey",
            |env, token| {
                let origin = env.new_string(&request.origin)?;
                let options = env.new_string(&request.options)?;
                let hash = env.byte_array_from_slice(&request.client_data_hash)?;
                Host::passkey(env, token, &origin, &options, &hash)
            },
            |env, token| Host::stop_passkey(env, token),
        );
        Box::pin(async move {
            match answer.await.as_deref() {
                Some("cancelled") => PasskeyAnswer::Cancelled,
                Some(answer) => match answer.strip_prefix("signed\n") {
                    Some(json) => PasskeyAnswer::Signed(json.to_owned()),
                    None => PasskeyAnswer::Unavailable,
                },
                None => PasskeyAnswer::Unavailable,
            }
        })
    }

    fn scan_qr(&self) -> BoxFuture<Option<String>> {
        ask("scanning", |env, token| Host::scan_qr(env, token))
    }

    fn pick_file(&self, mime_types: &[&str]) -> BoxFuture<Option<PathBuf>> {
        let types = mime_types.join("\n");
        let path = ask("picking a file", |env, token| {
            let types = env.new_string(types)?;
            Host::pick_file(env, token, &types)
        });
        Box::pin(async move { path.await.map(PathBuf::from) })
    }

    fn system_colors(&self) -> Vec<(String, u32)> {
        let text = call("reading the system colors", |env| {
            Host::system_colors(env)?.try_to_string(env)
        });
        lines(text)
            .iter()
            .filter_map(|line| {
                let (name, value) = line.split_once('=')?;
                // Kotlin writes the color as a signed number.
                Some((name.to_owned(), value.parse::<i32>().ok()?.cast_unsigned()))
            })
            .collect()
    }

    fn font_scale(&self) -> f32 {
        interface::system().font_scale
    }

    fn cutouts(&self) -> Vec<[f32; 4]> {
        interface::system().cutouts
    }

    fn hold_back(&self, held: bool) {
        call("holding back", |env| Host::hold_back(env, held));
    }

    fn number_keyboard(&self, number: bool) {
        call("choosing the keyboard", |env| {
            Host::number_keyboard(env, number)
        });
    }

    fn dark_status_icons(&self, dark: bool) {
        call("coloring the status bar", |env| {
            Host::dark_status_icons(env, dark)
        });
    }
}

fn lines(text: Option<String>) -> Vec<String> {
    text.unwrap_or_default()
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

fn cookies_done(answer: Option<String>) -> Result<()> {
    answer.map(drop).ok_or_else(|| Error::Storage {
        detail: "the web view refused the session".into(),
    })
}

/// The ids of the Kotlin app, so that what the user set for a channel stays.
fn channel_id(channel: Channel) -> &'static str {
    match channel {
        Channel::Grab => "arr_channel_grab",
        Channel::Import => "arr_channel_import",
        Channel::Fail => "arr_channel_fail",
        Channel::Health => "arr_channel_health",
        Channel::Disk => "arr_channel_disk",
    }
}
