use std::pin::Pin;
use std::sync::Arc;
use std::time::SystemTime;

use futures::channel::{mpsc, oneshot};
use serde::de::DeserializeOwned;

use crate::{
    Account, Banner, Dashboard, DeviceLogin, Error, Event, Get, Loaded, NotificationChannels,
    Outcome, Probe, QueuedWrite, RawGet, RawWrite, Result, Server, ServerDraft, ServerId, Settings,
    Write,
};

pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send + 'static>>;

/// Where a read may answer from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    /// The stored answer while it is fresh, otherwise the server, otherwise the stale answer.
    Fresh,
    /// The stored answer whatever its age. `Error::NotFound` when there is none.
    Stored,
    /// The server, for pull to refresh. The stored answer, marked stale, when that fails.
    Refresh,
}

/// A body as the server sent it.
pub type RawLoaded = Loaded<Arc<[u8]>>;

/// The engine. Futures run anywhere: an implementation does its work on its own threads and only
/// hands the result over, so GPUI's thread can await them. Dropping a future cancels the work
/// where that is safe; a write that was already sent is not taken back.
pub trait Backend: Send + Sync + 'static {
    /// Every event from now on. Each caller gets its own receiver.
    fn events(&self) -> mpsc::UnboundedReceiver<Event>;
    /// Runs CPU work off the caller's thread.
    fn offload(&self, job: Box<dyn FnOnce() + Send>);

    fn servers(&self) -> Vec<Server>;
    fn probe(&self, draft: ServerDraft) -> BoxFuture<Result<Probe>>;
    fn save_server(&self, draft: ServerDraft) -> BoxFuture<Result<Server>>;
    /// Also removes its stored answers and pending changes.
    fn delete_server(&self, id: &ServerId) -> BoxFuture<Result<()>>;
    fn reorder_servers(&self, ids: Vec<ServerId>) -> BoxFuture<Result<()>>;
    fn set_channels(&self, id: &ServerId, channels: NotificationChannels) -> BoxFuture<Result<()>>;

    fn get(&self, request: RawGet, policy: Policy) -> BoxFuture<Result<RawLoaded>>;
    fn write(&self, request: RawWrite) -> BoxFuture<Result<Outcome<Arc<[u8]>>>>;
    /// An image of a server, by path or absolute URL. Adds the key only for the server's own
    /// address. Answers encoded bytes from a disk cache.
    fn image(&self, server: Option<&ServerId>, url: &str) -> BoxFuture<Result<Arc<[u8]>>>;
    /// Keeps a live connection to these servers and closes the others. The interface calls it
    /// with what is on screen, and with nothing when the app is hidden.
    fn watch(&self, servers: Vec<ServerId>);

    fn queue(&self) -> Vec<QueuedWrite>;
    /// The requests behind [`Backend::queue`] that are still going to be sent, so that a list can
    /// mark what they will change.
    fn queued_requests(&self) -> Vec<RawWrite> {
        Vec::new()
    }
    /// Sends everything that waits. `Some(id)` sends one, including a failed one.
    fn retry(&self, id: Option<&str>) -> BoxFuture<Result<()>>;
    fn discard(&self, id: &str) -> BoxFuture<Result<()>>;

    /// `None` until the first load on a new install.
    fn dashboard(&self) -> Option<Arc<Dashboard>>;
    fn refresh_dashboard(&self) -> BoxFuture<Result<Arc<Dashboard>>>;
    /// The banner, polled by the backend while [`Backend::set_visible`] is on.
    fn banner(&self) -> Option<Banner>;
    fn favorites(&self) -> Vec<String>;
    fn toggle_favorite(&self, id: &str) -> BoxFuture<Result<()>>;
    /// The native server behind a dashboard URL, if one is configured.
    fn server_for_url(&self, url: &str) -> Option<ServerId>;
    fn set_visible(&self, visible: bool);
    /// Connects the server that a link describes and answers its id, or that of the server it
    /// already is. Takes `homelab://arr?app=radarr&url=...&apikey=...`, an API address with its
    /// key, and the address of a web interface the user is signed in to in the web view.
    fn connect_link(&self, link: &str) -> BoxFuture<Result<ServerId>> {
        let _ = link;
        Box::pin(async { Err(Error::Invalid("This link names no server".into())) })
    }

    fn settings(&self) -> Settings;
    /// `proxy_password` applies to the global proxy.
    fn save_settings(
        &self,
        settings: Settings,
        proxy_password: crate::Secret,
    ) -> BoxFuture<Result<()>>;

    fn accounts(&self) -> Vec<Account>;
    fn send_login_code(&self, email: &str) -> BoxFuture<Result<()>>;
    fn login_with_code(&self, code: &str) -> BoxFuture<Result<Account>>;
    /// Starts a sign-in approved elsewhere. The second future ends when it is approved, refused
    /// or expired. Dropping it stops asking.
    #[allow(clippy::type_complexity)]
    fn login_with_device(&self) -> BoxFuture<Result<(DeviceLogin, BoxFuture<Result<Account>>)>>;
    /// Signs in with the user's passkey app. `None` when no app on this device can, and the
    /// browser is the way then. `Error::Cancelled` when the user closed the sheet.
    fn login_with_passkey(&self) -> BoxFuture<Result<Option<Account>>> {
        Box::pin(async { Ok(None) })
    }
    /// Takes over the session the web view signed in with.
    fn login_from_web(&self) -> BoxFuture<Result<Account>>;
    /// `None` signs out and keeps the saved accounts.
    fn switch_account(&self, id: Option<&str>) -> BoxFuture<Result<()>>;
    fn remove_account(&self, id: &str) -> BoxFuture<Result<()>>;

    /// One background pass: polls the servers, sends notifications, updates the home screen and
    /// plans the next pass.
    fn background_check(&self) -> BoxFuture<Result<()>>;
}

/// The typed front of a [`Backend`]. Decoding runs off the caller's thread, because a library
/// answer has several megabytes.
#[derive(Clone)]
pub struct Client(Arc<dyn Backend>);

impl std::ops::Deref for Client {
    type Target = dyn Backend;

    fn deref(&self) -> &Self::Target {
        &*self.0
    }
}

impl Client {
    pub fn new(backend: Arc<dyn Backend>) -> Self {
        Self(backend)
    }

    pub fn load<T>(
        &self,
        request: &Get<T>,
        policy: Policy,
    ) -> impl Future<Output = Result<Loaded<T>>> + Send + 'static + use<T>
    where
        T: DeserializeOwned + Send + 'static,
    {
        let answer = self.0.get(request.raw.clone(), policy);
        let client = self.clone();
        async move {
            let Loaded {
                value,
                fetched_at,
                stale,
            } = answer.await?;
            let value = client.decode(value).await?;
            Ok(Loaded {
                value,
                fetched_at,
                stale,
            })
        }
    }

    pub fn send<T>(
        &self,
        request: &Write<T>,
    ) -> impl Future<Output = Result<Outcome<T>>> + Send + 'static + use<T>
    where
        T: DeserializeOwned + Send + 'static,
    {
        let answer = self.0.write(request.raw.clone());
        let client = self.clone();
        async move {
            match answer.await? {
                Outcome::Queued => Ok(Outcome::Queued),
                Outcome::Done(body) => client.decode(body).await.map(Outcome::Done),
            }
        }
    }

    async fn decode<T: DeserializeOwned + Send + 'static>(&self, body: Arc<[u8]>) -> Result<T> {
        let (sender, receiver) = oneshot::channel();
        self.0.offload(Box::new(move || {
            sender.send(decode(&body)).ok();
        }));
        receiver.await.map_err(|_| Error::Cancelled)?
    }
}

/// An empty body is `null`, so a `Write<()>` accepts what most changes answer. Any other answer
/// to a `Write<()>` is ignored too.
fn decode<T: DeserializeOwned + 'static>(body: &[u8]) -> Result<T> {
    use std::any::TypeId;
    let body = match body.trim_ascii() {
        body if body.is_empty() || TypeId::of::<T>() == TypeId::of::<()>() => b"null",
        body => body,
    };
    serde_json::from_slice(body).map_err(|error| Error::Unexpected {
        detail: error.to_string(),
    })
}

/// The age of an answer, or zero when the clock was moved back.
impl<T> Loaded<T> {
    pub fn age(&self) -> std::time::Duration {
        SystemTime::now()
            .duration_since(self.fetched_at)
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::decode;

    #[test]
    fn a_change_accepts_any_answer() {
        assert_eq!(decode::<()>(b""), Ok(()));
        assert_eq!(decode::<()>(b"{\"id\":1}"), Ok(()));
        assert_eq!(decode::<Vec<u8>>(b" [1,2]\n"), Ok(vec![1, 2]));
        assert!(decode::<Vec<u8>>(b"<html>").is_err());
        assert_eq!(decode::<Option<u8>>(b""), Ok(None));
    }
}
