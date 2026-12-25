//! Changes, and the queue for those that could not be sent. A server gets its changes in the
//! order they were made, one at a time.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use model::{Error, Event, Method, Outcome, QueuedWrite, RawWrite, Result, ServerId};

use crate::core::{Core, blocking};
use crate::lock;
use crate::net::Failure;
use crate::store::{Waiting, Work};

/// After this many failures the user has to decide.
const TRIES: u32 = 5;
const UNCERTAIN: &str = "The connection broke before the answer. The server may already have \
                         made this change, so check before you send it again.";

/// The waiting changes, as in `work.db`, so that the interface never waits for the disk.
pub struct Queue {
    all: Mutex<Vec<Waiting>>,
    /// Send without waiting for the pause to end.
    hurry: AtomicBool,
}

impl Queue {
    /// Reads the queue after a start. A change that was on its way when the app stopped is sent
    /// again only if doing it twice has the same result as doing it once.
    pub fn load(work: &Work) -> Self {
        let mut all = work.all().unwrap_or_else(|error| {
            log::error!("the waiting changes could not be read: {error}");
            Vec::new()
        });
        for waiting in &mut all {
            if waiting.sending {
                waiting.sending = false;
                if waiting.write.method == Method::Post {
                    waiting.failed = true;
                    waiting.last_error = Some(UNCERTAIN.to_owned());
                }
                work.update(waiting).ok();
            }
        }
        Self {
            all: Mutex::new(all),
            hurry: AtomicBool::new(false),
        }
    }

    pub fn shown(&self) -> Vec<QueuedWrite> {
        lock(&self.all)
            .iter()
            .map(|waiting| QueuedWrite {
                id: waiting.id.clone(),
                server: waiting.write.server.clone(),
                description: waiting.write.description.clone(),
                queued_at: SystemTime::UNIX_EPOCH
                    + Duration::from_millis(waiting.queued.max(0) as u64),
                attempts: waiting.attempts,
                last_error: waiting.last_error.clone(),
                failed: waiting.failed,
            })
            .collect()
    }

    pub fn requests(&self) -> Vec<RawWrite> {
        lock(&self.all)
            .iter()
            .filter(|waiting| !waiting.failed)
            .map(|waiting| waiting.write.clone())
            .collect()
    }

    /// Lets every change be tried at once, when `kick` wakes the sender.
    pub fn hurry(&self) {
        self.hurry.store(true, Ordering::SeqCst);
    }

    fn first(&self, server: &ServerId) -> Option<Waiting> {
        lock(&self.all)
            .iter()
            .find(|waiting| waiting.write.server == *server && !waiting.failed)
            .cloned()
    }

    fn find(&self, id: &str) -> Option<Waiting> {
        lock(&self.all)
            .iter()
            .find(|waiting| waiting.id == id)
            .cloned()
    }

    /// The servers with something to send, and when the first of it is due.
    fn servers(&self) -> Vec<(ServerId, i64)> {
        let mut servers: Vec<(ServerId, i64)> = Vec::new();
        for waiting in lock(&self.all).iter().filter(|waiting| !waiting.failed) {
            if !servers.iter().any(|(id, _)| *id == waiting.write.server) {
                servers.push((waiting.write.server.clone(), waiting.next));
            }
        }
        servers
    }

    /// Replaces a change. One that was removed with its server stays removed.
    fn update(&self, changed: Waiting) {
        let mut all = lock(&self.all);
        if let Some(waiting) = all.iter_mut().find(|waiting| waiting.id == changed.id) {
            *waiting = changed;
        }
    }

    pub fn forget(&self, server: &ServerId) {
        lock(&self.all).retain(|waiting| waiting.write.server != *server);
    }
}

/// How a try to send a waiting change ended.
enum Sent {
    Done,
    /// It failed for good, and the next one may go.
    Refused(Error),
    /// It stays first in line.
    Later(Error),
}

impl Core {
    pub async fn write(self: Arc<Self>, write: RawWrite) -> Result<Outcome<Arc<[u8]>>> {
        if !write.queueable || write.upload.is_some() {
            let body = self
                .perform(&write)
                .await
                .map_err(|failure| failure.error)?;
            return Ok(Outcome::Done(body));
        }
        let gate = self.write_gate(&write.server);
        let _turn = gate.lock().await;
        // What was changed earlier has to arrive earlier.
        self.drain(&write.server, true).await;
        if self.queue.first(&write.server).is_some() {
            self.enqueue(write, None).await?;
            return Ok(Outcome::Queued);
        }
        match self.perform(&write).await {
            Ok(body) => Ok(Outcome::Done(body)),
            Err(failure) if failure.error.is_transient() => {
                self.enqueue(write, Some(failure)).await?;
                Ok(Outcome::Queued)
            }
            Err(failure) => Err(failure.error),
        }
    }

    async fn enqueue(self: &Arc<Self>, write: RawWrite, failure: Option<Failure>) -> Result<()> {
        // Sending it again might do it twice.
        let uncertain = write.method == Method::Post && failure.as_ref().is_some_and(|f| f.sent);
        let now = self.now_ms();
        let waiting = Waiting {
            id: self.new_id()?,
            queued: now,
            attempts: 0,
            next: now + self.backoff(1),
            last_error: match (&failure, uncertain) {
                (_, true) => Some(UNCERTAIN.to_owned()),
                (Some(failure), _) => Some(failure.error.to_string()),
                _ => None,
            },
            failed: uncertain,
            sending: false,
            write,
        };
        let (core, stored) = (self.clone(), waiting.clone());
        blocking(move || core.work.add(&stored)).await?;
        lock(&self.queue.all).push(waiting.clone());
        if self.revision(&waiting.write.server).is_none() {
            // The server was removed while the change was on its way.
            self.remove_waiting(&waiting.id).await?;
            return Err(Error::Cancelled);
        }
        self.emit(Event::Queue);
        self.kick.notify_one();
        Ok(())
    }

    /// Half a minute, then four times as long each time.
    fn backoff(&self, tries: u32) -> i64 {
        let base = self.options.pause.as_millis() as f64 * 75.0;
        let grown = base * f64::from(4_u32.pow(tries.clamp(1, 6) - 1));
        (grown * (0.8 + 0.4 * self.jitter())) as i64
    }

    async fn store(self: &Arc<Self>, waiting: &Waiting) -> Result<()> {
        let (core, stored) = (self.clone(), waiting.clone());
        blocking(move || core.work.update(&stored)).await?;
        self.queue.update(waiting.clone());
        Ok(())
    }

    /// Sends one waiting change. The caller holds the server's write gate.
    async fn send_waiting(self: &Arc<Self>, mut waiting: Waiting) -> Sent {
        // A try before its time, because the user does something, costs none of the five.
        let due = waiting.next <= self.now_ms();
        waiting.sending = true;
        if let Err(error) = self.store(&waiting).await {
            // Without the mark a crash could make it go twice.
            waiting.sending = false;
            waiting.next = self.now_ms() + self.backoff(1);
            self.queue.update(waiting);
            return Sent::Later(error);
        }
        let result = self.perform(&waiting.write).await;
        waiting.sending = false;
        let failure = match result {
            Ok(_) => {
                self.remove_waiting(&waiting.id).await.ok();
                return Sent::Done;
            }
            Err(failure) => failure,
        };
        let error = failure.error;
        let refused = matches!(
            error,
            Error::NotFound | Error::Rejected { .. } | Error::TooLarge
        ) && !error.is_transient();
        let uncertain = failure.sent && waiting.write.method == Method::Post;
        waiting.last_error = Some(match uncertain {
            true => UNCERTAIN.to_owned(),
            false => error.to_string(),
        });
        // Without a network the change was not tried.
        if due {
            if self.platform.is_online() || failure.sent {
                waiting.attempts += 1;
            }
            waiting.next = self.now_ms() + self.backoff(waiting.attempts);
        }
        waiting.failed = refused || uncertain || waiting.attempts >= TRIES;
        if let Err(error) = self.store(&waiting).await {
            log::error!("a waiting change was not stored: {error}");
            self.queue.update(waiting.clone());
        }
        self.emit(Event::Queue);
        if waiting.failed {
            Sent::Refused(error)
        } else {
            Sent::Later(error)
        }
    }

    async fn remove_waiting(self: &Arc<Self>, id: &str) -> Result<()> {
        let (core, stored) = (self.clone(), id.to_owned());
        let result = blocking(move || core.work.remove(&stored)).await;
        lock(&self.queue.all).retain(|waiting| waiting.id != id);
        self.emit(Event::Queue);
        result
    }

    /// Sends a server's waiting changes until one has to wait. Answers the first error. The
    /// caller holds the write gate.
    async fn drain(self: &Arc<Self>, server: &ServerId, at_once: bool) -> Option<Error> {
        let mut first = None;
        while let Some(waiting) = self.queue.first(server) {
            if !at_once && waiting.next > self.now_ms() {
                break;
            }
            match self.send_waiting(waiting).await {
                Sent::Done => {}
                Sent::Refused(error) => {
                    first.get_or_insert(error);
                }
                Sent::Later(error) => {
                    first.get_or_insert(error);
                    break;
                }
            }
        }
        first
    }

    /// Sends what waits for every server.
    pub async fn drain_all(self: &Arc<Self>, at_once: bool) -> Result<()> {
        let now = self.now_ms();
        let due = self.queue.servers().into_iter();
        let due = due.filter(|(_, next)| at_once || *next <= now);
        let sends = due.map(|(server, _)| async move {
            let gate = self.write_gate(&server);
            let _turn = gate.lock().await;
            self.drain(&server, at_once).await
        });
        let errors = futures::future::join_all(sends).await;
        errors.into_iter().flatten().next().map_or(Ok(()), Err)
    }

    pub async fn retry(self: Arc<Self>, id: Option<String>) -> Result<()> {
        let Some(id) = id else {
            return self.drain_all(true).await;
        };
        let find = || self.queue.find(&id).ok_or(Error::NotFound);
        let gate = self.write_gate(&find()?.write.server);
        let _turn = gate.lock().await;
        // It may have been sent or discarded while this waited for its turn.
        let mut waiting = find()?;
        waiting.failed = false;
        waiting.attempts = 0;
        waiting.next = 0;
        waiting.last_error = None;
        match self.send_waiting(waiting).await {
            Sent::Done => Ok(()),
            Sent::Refused(error) | Sent::Later(error) => Err(error),
        }
    }

    pub async fn discard(self: Arc<Self>, id: String) -> Result<()> {
        let Some(waiting) = self.queue.find(&id) else {
            return Ok(());
        };
        let gate = self.write_gate(&waiting.write.server);
        let _turn = gate.lock().await;
        self.remove_waiting(&id).await
    }

    /// Sends waiting changes when they are due, for as long as the app runs.
    pub async fn keep_sending(self: Arc<Self>) {
        loop {
            if self.queue.hurry.swap(false, Ordering::SeqCst) && self.platform.is_online() {
                self.drain_all(true).await.ok();
            }
            let now = self.now_ms();
            let next = self.queue.servers().into_iter().map(|(_, next)| next).min();
            let pause = match next {
                Some(next) if next <= now && self.platform.is_online() => {
                    self.drain_all(false).await.ok();
                    continue;
                }
                // Offline: the change of the network or the next look wakes this up.
                Some(next) if next <= now => 30_000,
                // The limit covers a clock that was set back.
                Some(next) => (next - now).clamp(1, 600_000),
                None => 600_000,
            };
            let pause = Duration::from_millis(pause as u64);
            tokio::select! {
                () = self.kick.notified() => {}
                () = tokio::time::sleep(pause) => {}
            }
        }
    }
}
