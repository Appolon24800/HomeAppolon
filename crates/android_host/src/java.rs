//! The Kotlin functions this crate calls, all on the object `Host`, and the framework classes it
//! reads on every touch.

use jni::bind_java_type;
use jni::errors::Error;
use jni::refs::LoaderContext;
use jni::{Env, objects::JObject};

use crate::process;

bind_java_type! {
    /// `Host.kt`. Every function works without an Activity, or does nothing.
    pub(crate) Host => dev.appolon.homelab.Host,
    methods {
        static fn files_dir() -> JString,
        static fn cache_dir() -> JString,
        static fn system_roots() -> JString,
        static fn seal(alias: JString, plain: jbyte[]) -> jbyte[],
        static fn open(alias: JString, sealed: jbyte[]) -> jbyte[],
        static fn is_online() -> jboolean,
        static fn watch_connectivity(),
        static fn has_orbot() -> jboolean,
        static fn open_web(url: JString, title: JString, login: jboolean, auth_url: JString),
        static fn open_external(url: JString),
        static fn web_cookies(token: jlong, url: JString),
        static fn set_web_cookies(token: jlong, url: JString, cookies: JString),
        static fn clear_web_cookies(token: jlong),
        static fn close_login(done: jboolean),
        static fn find_key(token: jlong, app: JString, url: JString),
        static fn stop_finding(token: jlong),
        static fn notice(
            key: JString,
            channel: JString,
            group: JString,
            title: JString,
            body: JString,
            link: JString,
        ),
        static fn notification_permission(token: jlong, ask: jboolean),
        static fn schedule_check(millis: jlong),
        static fn check_done(job: jint, planned: jboolean),
        static fn glance_changed(),
        static fn copy(text: JString, sensitive: jboolean),
        static fn share(text: JString),
        static fn haptic(kind: jint),
        static fn authenticate(token: jlong, reason: JString),
        static fn passkey(token: jlong, origin: JString, request: JString, hash: jbyte[]),
        static fn stop_passkey(token: jlong),
        static fn scan_qr(token: jlong),
        static fn pick_file(token: jlong, types: JString),
        static fn system_colors() -> JString,
        static fn ready(),
        static fn failed(reason: JString),
        static fn hold_back(held: jboolean),
        static fn number_keyboard(number: jboolean),
        static fn leave(),
        static fn dark_status_icons(dark: jboolean),
        static fn set_app_lock(enabled: jboolean),
    },
}

bind_java_type! {
    pub(crate) MotionEvent => android.view.MotionEvent,
    methods {
        fn get_action_masked() -> jint,
        fn get_action_index() -> jint,
        fn get_pointer_count() -> jint,
        fn get_pointer_id(index: jint) -> jint,
        fn get_x(index: jint) -> jfloat,
        fn get_y(index: jint) -> jfloat,
    },
}

/// Finds `Host` through the app's class loader. Threads made in Rust only know the system's, so
/// this runs once at the start and they use what it kept.
pub(crate) fn prepare(env: &mut Env, context: &JObject) -> Result<(), Error> {
    HostAPI::get(env, &LoaderContext::FromObject(context)).map(drop)
}

/// Calls into Kotlin from any thread. A Java exception is cleared and logged by its kind alone,
/// because its text can hold an address or a name.
pub(crate) fn call<T>(what: &str, run: impl FnOnce(&mut Env) -> Result<T, Error>) -> Option<T> {
    match process::vm()?.attach_current_thread(run) {
        Ok(value) => Some(value),
        Err(error) => {
            let kind = match error {
                Error::CaughtJavaException { name, .. } => name,
                error => format!("{error:?}").chars().take(80).collect(),
            };
            log::warn!("java: {what} failed: {kind}");
            None
        }
    }
}
