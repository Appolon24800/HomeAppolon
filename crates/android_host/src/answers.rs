//! Requests that Kotlin answers later: a permission, a picked file, a scanned code. Each one gets
//! a number, and a request Kotlin could not even take answers with nothing.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI64, Ordering};

use futures::channel::oneshot;
use jni::Env;
use jni::errors::Error;
use model::BoxFuture;

use crate::java::call;
use crate::process::lock;

type Waiting = HashMap<i64, oneshot::Sender<Option<String>>>;
type Call = fn(&mut Env, i64) -> Result<(), Error>;

static NEXT: AtomicI64 = AtomicI64::new(1);
static WAITING: Mutex<Option<Waiting>> = Mutex::new(None);

/// Calls Kotlin with a new token at once, and returns the answer to wait for.
pub(crate) fn ask(
    what: &str,
    run: impl FnOnce(&mut Env, i64) -> Result<(), Error>,
) -> BoxFuture<Option<String>> {
    let token = NEXT.fetch_add(1, Ordering::Relaxed);
    let (sender, receiver) = oneshot::channel();
    lock(&WAITING).get_or_insert_default().insert(token, sender);
    if call(what, |env| run(env, token)).is_none() {
        answer(token, None);
    }
    Box::pin(async move { receiver.await.ok().flatten() })
}

/// As [`ask`], and tells Kotlin through `stop` when nobody waits any more.
pub(crate) fn ask_until_dropped(
    what: &str,
    run: impl FnOnce(&mut Env, i64) -> Result<(), Error>,
    stop: Call,
) -> BoxFuture<Option<String>> {
    struct Guard(i64, Call);

    impl Drop for Guard {
        fn drop(&mut self) {
            // Nothing is left to stop once the answer is there.
            let waits = lock(&WAITING)
                .as_mut()
                .and_then(|waiting| waiting.remove(&self.0));
            if waits.is_some() {
                call("stopping a request", |env| (self.1)(env, self.0));
            }
        }
    }

    let mut token = 0;
    let answer = ask(what, |env, asked| {
        token = asked;
        run(env, asked)
    });
    let guard = Guard(token, stop);
    Box::pin(async move {
        let answer = answer.await;
        drop(guard);
        answer
    })
}

pub(crate) fn answer(token: i64, value: Option<String>) {
    let sender = lock(&WAITING)
        .as_mut()
        .and_then(|waiting| waiting.remove(&token));
    if let Some(sender) = sender {
        sender.send(value).ok();
    }
}
