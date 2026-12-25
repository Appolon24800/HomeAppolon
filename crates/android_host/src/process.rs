//! What the process needs once: the VM, the app's folders, logging and the engine.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use futures::StreamExt as _;
use jni::JavaVM;
use jni::errors::Error;
use jni::objects::JObject;
use jni::refs::Global;
use log::LevelFilter;
use model::{Client, Event, Platform};

use crate::App;
use crate::java::{self, Host, call};
use crate::platform::Android;

struct Process {
    vm: JavaVM,
    /// The NDK keeps the raw reference, so this must live as long as the process.
    _context: Global<JObject<'static>>,
    app: App,
    files: PathBuf,
    cache: PathBuf,
}

static PROCESS: OnceLock<Process> = OnceLock::new();
/// The engine, once it started. A failed start is tried again by the next caller.
static CLIENT: Mutex<Option<Client>> = Mutex::new(None);

pub(crate) fn vm() -> Option<&'static JavaVM> {
    PROCESS.get().map(|process| &process.vm)
}

pub(crate) fn app() -> Option<&'static App> {
    PROCESS.get().map(|process| &process.app)
}

pub(crate) fn files() -> PathBuf {
    PROCESS
        .get()
        .map(|process| process.files.clone())
        .unwrap_or_default()
}

pub(crate) fn cache() -> PathBuf {
    PROCESS
        .get()
        .map(|process| process.cache.clone())
        .unwrap_or_default()
}

/// A lock whose holder panicked still guards usable data here.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Takes the process over. Called once, on Android's main thread, so it does nothing slow.
pub(crate) fn begin(
    env: &mut jni::Env,
    context: &JObject,
    debuggable: bool,
    app: App,
) -> Result<(), Error> {
    if PROCESS.get().is_some() {
        return Ok(());
    }
    android_logger::init_once(
        android_logger::Config::default()
            .with_tag("homelab")
            .with_max_level(match debuggable {
                true => LevelFilter::Info,
                false => LevelFilter::Warn,
            }),
    );
    log_panics();
    java::prepare(env, context)?;
    let files = Host::files_dir(env)?.try_to_string(env)?;
    let cache = Host::cache_dir(env)?.try_to_string(env)?;
    let kept = env.new_global_ref(context)?;
    let vm = env.get_java_vm()?;
    // SAFETY: the VM lives as long as the process, and PROCESS keeps the reference for as long.
    unsafe {
        ndk_context::initialize_android_context(vm.get_raw().cast(), kept.as_raw().cast());
    }
    set("HOME", Some(Path::new(&files)));
    set("TMPDIR", Some(Path::new(&cache)));
    PROCESS
        .set(Process {
            vm,
            _context: kept,
            app,
            files: files.into(),
            cache: cache.into(),
        })
        .ok();
    Ok(())
}

/// The engine, started by whoever asks first: the Activity, a job or a notification's button.
/// Blocks, so never call it on the main thread.
pub(crate) fn client() -> model::Result<Client> {
    let mut held = lock(&CLIENT);
    if let Some(client) = &*held {
        return Ok(client.clone());
    }
    let Some(app) = app() else {
        return Err(model::Error::Storage {
            detail: "the process did not start".into(),
        });
    };
    trust_system_roots();
    let platform: Arc<dyn Platform> = Arc::new(Android);
    let made = catch_unwind(AssertUnwindSafe(|| (app.backend)(platform)));
    let client = Client::new(made.unwrap_or_else(|_| {
        Err(model::Error::Storage {
            detail: "the engine panicked".into(),
        })
    })?);
    call("watching the network", |env| Host::watch_connectivity(env));
    follow_settings(client.clone());
    *held = Some(client.clone());
    Ok(client)
}

/// Keeps the app lock of the shell equal to the setting. The shell has its own copy, because the
/// lock must cover the app before the engine has read anything.
fn follow_settings(client: Client) {
    let mut events = client.events();
    let apply = move |client: &Client| {
        let locked = client.settings().app_lock;
        call("setting the app lock", |env| {
            Host::set_app_lock(env, locked)
        });
    };
    apply(&client);
    spawn("settings", move || {
        futures::executor::block_on(async {
            while let Some(event) = events.next().await {
                if event == Event::Settings {
                    apply(&client);
                }
            }
        });
    });
}

/// Starts a thread, and only logs when Android has none left.
pub(crate) fn spawn(name: &str, work: impl FnOnce() + Send + 'static) {
    let started = std::thread::Builder::new().name(name.into()).spawn(work);
    if let Err(error) = started {
        log::error!("process: cannot start the thread {name}: {error}");
    }
}

/// Points rustls at the certificates Android trusts. Reading them takes a phone a tenth of a
/// second, so later starts use those of the last one and renew them behind the app.
fn trust_system_roots() {
    let path = files().join("system-roots.pem");
    if path.is_file() {
        let path = path.clone();
        spawn("system-roots", move || {
            std::thread::sleep(Duration::from_secs(5));
            export_roots(&path);
        });
    } else if !export_roots(&path) {
        // The engine then reads Android's certificate folders.
        return;
    }
    set("SSL_CERT_FILE", Some(&path));
    set("SSL_CERT_DIR", None);
}

fn export_roots(path: &Path) -> bool {
    let Some(pem) = call("reading the system certificates", |env| {
        Host::system_roots(env)?.try_to_string(env)
    }) else {
        return false;
    };
    if pem.is_empty() {
        return false;
    }
    if std::fs::read(path).is_ok_and(|old| old == pem.as_bytes()) {
        return true;
    }
    let partial = path.with_extension("partial");
    let written = std::fs::write(&partial, pem).and_then(|()| std::fs::rename(&partial, path));
    if let Err(error) = &written {
        log::warn!("process: cannot save the system certificates: {error}");
    }
    written.is_ok()
}

/// Sends every panic to logcat. One on GPUI's thread ends the process, because the app would
/// otherwise stay on screen and never answer again.
fn log_panics() {
    std::panic::set_hook(Box::new(|panic| {
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("unnamed");
        log::error!(
            "panic on the {name} thread: {panic}\n{}",
            std::backtrace::Backtrace::force_capture()
        );
        if name == "gpui-main" {
            std::process::abort();
        }
    }));
}

fn set(name: &str, value: Option<&Path>) {
    // SAFETY: this runs before the engine or GPUI start a thread. The JVM's own threads do not
    // change the environment.
    unsafe {
        match value {
            Some(value) => std::env::set_var(name, value),
            None => std::env::remove_var(name),
        }
    }
}
