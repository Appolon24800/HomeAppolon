use std::marker::PhantomData;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::{Error, Result, ServerId};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Method {
    Get,
    Post,
    Put,
    Delete,
    /// Only Bazarr uses it.
    Patch,
}

/// A read. `path` is relative to the server's base URL, such as `api/v3/movie`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RawGet {
    pub server: ServerId,
    pub path: String,
    /// Not encoded. The backend encodes each pair once.
    pub query: Vec<(String, String)>,
    /// How long a stored answer counts as fresh. Zero is always stale, but still stored, so the
    /// screen has something to show offline.
    pub ttl: Duration,
    /// The server answers plain text, such as a log file. The backend hands it over as a JSON
    /// string, so `T` is `String`.
    pub text: bool,
}

/// A read that answers `T`.
#[derive(Debug)]
pub struct Get<T> {
    pub raw: RawGet,
    answer: PhantomData<fn() -> T>,
}

impl<T> Clone for Get<T> {
    fn clone(&self) -> Self {
        Self {
            raw: self.raw.clone(),
            answer: PhantomData,
        }
    }
}

impl<T: DeserializeOwned> Get<T> {
    pub fn new(server: &ServerId, path: impl Into<String>) -> Self {
        Self {
            raw: RawGet {
                server: server.clone(),
                path: path.into(),
                query: Vec::new(),
                ttl: Duration::from_secs(60),
                text: false,
            },
            answer: PhantomData,
        }
    }

    pub fn query(mut self, name: &str, value: impl ToString) -> Self {
        self.raw.query.push((name.to_owned(), value.to_string()));
        self
    }

    pub fn ttl(mut self, ttl: Duration) -> Self {
        self.raw.ttl = ttl;
        self
    }

    /// The answer is plain text instead of JSON.
    pub fn text(mut self) -> Self {
        self.raw.text = true;
        self
    }
}

/// A change on the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawWrite {
    pub server: ServerId,
    pub method: Method,
    pub path: String,
    pub query: Vec<(String, String)>,
    pub body: Option<String>,
    /// A file sent as `multipart/form-data` instead of `body`. Such a change never waits in the
    /// queue, because the file may be gone by then.
    pub upload: Option<Upload>,
    /// What the pending changes screen shows, such as "Delete Dune (2021)".
    pub description: String,
    /// Whether it may wait in the queue while offline. False for anything that only makes sense
    /// now: a manual search, a connection test, a grab of a release, whose link expires.
    pub queueable: bool,
    /// Path prefixes whose stored answers this change makes stale.
    pub invalidates: Vec<String>,
}

/// A file on its way to a server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Upload {
    /// The name of the form field.
    pub field: String,
    pub path: PathBuf,
    /// The name the server sees.
    pub file_name: String,
}

/// A change that answers `T`. Use `serde_json::Value` or `()` when the answer does not matter.
#[derive(Debug)]
pub struct Write<T = ()> {
    pub raw: RawWrite,
    answer: PhantomData<fn() -> T>,
}

impl<T> Clone for Write<T> {
    fn clone(&self) -> Self {
        Self {
            raw: self.raw.clone(),
            answer: PhantomData,
        }
    }
}

impl<T> Write<T> {
    pub fn new(
        server: &ServerId,
        method: Method,
        path: impl Into<String>,
        description: impl Into<String>,
    ) -> Self {
        Self {
            raw: RawWrite {
                server: server.clone(),
                method,
                path: path.into(),
                query: Vec::new(),
                body: None,
                upload: None,
                description: description.into(),
                queueable: true,
                invalidates: Vec::new(),
            },
            answer: PhantomData,
        }
    }

    pub fn query(mut self, name: &str, value: impl ToString) -> Self {
        self.raw.query.push((name.to_owned(), value.to_string()));
        self
    }

    pub fn json(mut self, body: &impl Serialize) -> Result<Self> {
        self.raw.body =
            Some(serde_json::to_string(body).map_err(|error| Error::Invalid(error.to_string()))?);
        Ok(self)
    }

    /// Sends a file, and so never waits in the queue.
    pub fn upload(mut self, upload: Upload) -> Self {
        self.raw.upload = Some(upload);
        self.now_only()
    }

    /// Never waits in the queue.
    pub fn now_only(mut self) -> Self {
        self.raw.queueable = false;
        self
    }

    pub fn invalidates(mut self, prefix: impl Into<String>) -> Self {
        self.raw.invalidates.push(prefix.into());
        self
    }
}

/// An answer and where it came from.
#[derive(Clone, Debug)]
pub struct Loaded<T> {
    pub value: T,
    pub fetched_at: SystemTime,
    /// Why this is the stored answer although a fresh one was asked for.
    pub stale: Option<Error>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome<T> {
    Done(T),
    /// The server cannot be reached. The change waits in the queue.
    Queued,
}

/// One row of the pending changes screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueuedWrite {
    pub id: String,
    pub server: ServerId,
    pub description: String,
    pub queued_at: SystemTime,
    pub attempts: u32,
    pub last_error: Option<String>,
    /// It is not retried by itself any more. The user retries or discards it.
    pub failed: bool,
}
