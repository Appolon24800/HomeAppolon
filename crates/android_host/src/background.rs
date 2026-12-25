//! Work without a window: the planned check, a notification's button and the end of a web
//! sign-in. Nothing here may end the process.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

use futures::channel::oneshot;
use futures::executor::block_on;
use futures::future::{Either, select};

use crate::java::{Host, call};
use crate::process::{self, lock, spawn};
use crate::web;

/// Android ends a job after ten minutes, and counts that against the app.
const LONGEST: Duration = Duration::from_secs(8 * 60);

static STOP: Mutex<Option<oneshot::Sender<()>>> = Mutex::new(None);

/// Runs one check, and tells Kotlin when it ended in any way.
pub(crate) fn check(job: i32) {
    spawn("check", move || {
        let planned = catch_unwind(run_check).unwrap_or(false);
        call("ending a check", |env| Host::check_done(env, job, planned));
    });
}

fn run_check() -> bool {
    let client = match process::client() {
        Ok(client) => client,
        Err(error) => {
            log::warn!("check: the engine did not start: {error}");
            return false;
        }
    };
    let (stop, stopped) = oneshot::channel();
    lock(&STOP).replace(stop);
    let (finished, wait) = channel::<()>();
    spawn("check-limit", move || {
        if wait.recv_timeout(LONGEST) == Err(RecvTimeoutError::Timeout) {
            log::warn!("check: stopped after {} s", LONGEST.as_secs());
            stop_check();
        }
    });
    let outcome = block_on(select(client.background_check(), stopped));
    drop(finished);
    match outcome {
        Either::Left((Ok(()), _)) => true,
        Either::Left((Err(error), _)) => {
            log::warn!("check: {error}");
            false
        }
        Either::Right(_) => false,
    }
}

/// Drops the check in progress.
pub(crate) fn stop_check() {
    if let Some(stop) = lock(&STOP).take() {
        stop.send(()).ok();
    }
}

/// Turns one kind of notification off for the server behind `link`.
pub(crate) fn mute(channel: &str, link: &str) -> bool {
    let muted = catch_unwind(AssertUnwindSafe(|| -> model::Result<bool> {
        let client = process::client()?;
        let id = web::server_in(link);
        let Some(server) = client
            .servers()
            .into_iter()
            .find(|server| Some(&server.id) == id.as_ref())
        else {
            return Ok(false);
        };
        let mut channels = server.notifications;
        match channel {
            "arr_channel_grab" => channels.grab = false,
            "arr_channel_import" => channels.import = false,
            "arr_channel_fail" => channels.fail = false,
            "arr_channel_health" => channels.health = false,
            "arr_channel_disk" => channels.disk = false,
            _ => return Ok(false),
        }
        block_on(client.set_channels(&server.id, channels)).map(|()| true)
    }));
    match muted {
        Ok(Ok(muted)) => muted,
        Ok(Err(error)) => {
            log::warn!("notifications: cannot mute: {error}");
            false
        }
        Err(_) => false,
    }
}

/// The web view holds a session. The engine takes it over, then the page closes.
pub(crate) fn web_signed_in() {
    spawn("web-sign-in", || {
        let done = catch_unwind(|| -> model::Result<()> {
            block_on(process::client()?.login_from_web()).map(drop)
        });
        let done = match done {
            Ok(Ok(())) => true,
            Ok(Err(error)) => {
                log::warn!("sign-in: {error}");
                false
            }
            Err(_) => false,
        };
        call("closing the sign-in page", |env| {
            Host::close_login(env, done)
        });
    });
}
