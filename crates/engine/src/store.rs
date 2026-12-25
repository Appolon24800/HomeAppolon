//! The two databases. `cache.db` holds answers and can go at any time. `work.db` holds what the
//! user would miss: waiting changes and what the background check has already reported.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use model::{Error, Method, RawWrite, Result, ServerId};
use rusqlite::{Connection, ErrorCode, OptionalExtension as _, params};

use crate::files;
use crate::lock;
use crate::secrets::{Secrets, sha256_hex};

/// A database that replaces itself when it is damaged.
struct Database {
    path: PathBuf,
    schema: &'static str,
    open: Mutex<Option<Connection>>,
}

fn storage(error: &rusqlite::Error) -> Error {
    Error::Storage {
        detail: match error.sqlite_error_code() {
            Some(code) => format!("{code:?}"),
            None => "the database gave an unexpected value".to_owned(),
        },
    }
}

fn is_damage(error: &rusqlite::Error) -> bool {
    matches!(
        error.sqlite_error_code(),
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
    )
}

impl Database {
    fn new(path: PathBuf, schema: &'static str) -> Self {
        Self {
            path,
            schema,
            open: Mutex::default(),
        }
    }

    fn connect(&self) -> rusqlite::Result<Connection> {
        let connection = Connection::open(&self.path)?;
        connection.busy_timeout(std::time::Duration::from_secs(5))?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "FULL")?;
        connection.execute_batch(self.schema)?;
        Ok(connection)
    }

    fn set_aside(&self) {
        log::error!("a damaged database was set aside");
        files::set_aside(&self.path);
        for end in ["-wal", "-shm"] {
            let mut name = self.path.clone().into_os_string();
            name.push(end);
            std::fs::remove_file(name).ok();
        }
    }

    /// Runs `job`, and once more on a new database when this one turns out to be damaged.
    fn run<T>(&self, job: impl Fn(&mut Connection) -> rusqlite::Result<T>) -> Result<T> {
        let mut open = lock(&self.open);
        let mut again = true;
        loop {
            let result = match &mut *open {
                Some(connection) => job(connection),
                None => match self.connect() {
                    Ok(connection) => job(open.insert(connection)),
                    Err(error) => Err(error),
                },
            };
            match result {
                Err(error) if again && is_damage(&error) => {
                    again = false;
                    *open = None;
                    self.set_aside();
                }
                other => return other.map_err(|error| storage(&error)),
            }
        }
    }
}

pub struct Stored {
    pub body: Vec<u8>,
    /// Milliseconds since 1970.
    pub fetched: i64,
    pub stale: bool,
}

/// The most bytes of answers to keep.
const ROOM: i64 = 256 * 1024 * 1024;

pub struct Cache {
    database: Database,
    secrets: Arc<Secrets>,
}

impl Cache {
    pub fn new(folder: &Path, secrets: Arc<Secrets>) -> Self {
        let schema = "CREATE TABLE IF NOT EXISTS answers (
                server TEXT NOT NULL, path TEXT NOT NULL, name TEXT NOT NULL,
                fetched INTEGER NOT NULL, stale INTEGER NOT NULL, hash TEXT NOT NULL,
                body BLOB NOT NULL, PRIMARY KEY (server, name)) WITHOUT ROWID;";
        Self {
            database: Database::new(folder.join("cache.db"), schema),
            secrets,
        }
    }

    pub fn get(&self, server: &ServerId, name: &str) -> Option<Stored> {
        let found = self.database.run(|db| {
            db.query_row(
                "SELECT body, fetched, stale FROM answers WHERE server = ? AND name = ?",
                params![server.0, name],
                |row| Ok((row.get::<_, Vec<u8>>(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
        });
        let (sealed, fetched, stale) = found.ok()??;
        // Answers hold passwords of download clients and the like, so they are sealed. One that
        // cannot be opened any more is as good as none.
        let body = self.secrets.open_bytes(&sealed).ok()?;
        Some(Stored {
            body,
            fetched,
            stale,
        })
    }

    pub fn put(&self, server: &ServerId, path: &str, name: &str, answer: &Stored) -> Result<()> {
        let hash = sha256_hex(&answer.body);
        let same = self.database.run(|db| {
            db.execute(
                "UPDATE answers SET fetched = ?, stale = ? WHERE server = ? AND name = ? AND hash = ?",
                params![answer.fetched, answer.stale, server.0, name, hash],
            )
        })?;
        if same > 0 {
            return Ok(());
        }
        let sealed = self.secrets.seal_bytes(&answer.body)?;
        self.database.run(|db| {
            db.execute(
                "INSERT OR REPLACE INTO answers (server, path, name, fetched, stale, hash, body)
                 VALUES (?, ?, ?, ?, ?, ?, ?)",
                params![
                    server.0,
                    path,
                    name,
                    answer.fetched,
                    answer.stale,
                    hash,
                    sealed
                ],
            )
        })?;
        Ok(())
    }

    /// Marks every answer below `prefix` as old. It still shows until a newer one arrives.
    pub fn expire(&self, server: &ServerId, prefix: &str) -> Result<()> {
        self.database.run(|db| {
            db.execute(
                "UPDATE answers SET stale = 1 WHERE server = ? AND substr(path, 1, ?) = ?",
                params![server.0, prefix.chars().count() as i64, prefix],
            )
        })?;
        Ok(())
    }

    pub fn forget(&self, server: &ServerId) -> Result<()> {
        self.database
            .run(|db| db.execute("DELETE FROM answers WHERE server = ?", params![server.0]))?;
        Ok(())
    }

    /// Drops answers of removed servers and the oldest ones beyond the size limit.
    pub fn trim(&self, servers: &[ServerId], now: i64) -> Result<()> {
        let known: Vec<&str> = servers.iter().map(|id| id.0.as_str()).collect();
        let known = serde_json::to_string(&known).unwrap_or_else(|_| "[]".into());
        let old = now - 90 * 24 * 3600 * 1000;
        self.database.run(|db| {
            let task = db.transaction()?;
            task.execute(
                "DELETE FROM answers WHERE fetched < ? OR server NOT IN (SELECT value FROM json_each(?))",
                params![old, known],
            )?;
            let sizes: Vec<(String, String, i64)> = task
                .prepare("SELECT server, name, length(body) FROM answers ORDER BY fetched DESC")?
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let mut total = 0;
            for (server, name, size) in sizes {
                total += size;
                if total > ROOM {
                    task.execute(
                        "DELETE FROM answers WHERE server = ? AND name = ?",
                        params![server, name],
                    )?;
                }
            }
            task.commit()
        })
    }
}

/// A change that waits, as it is stored.
#[derive(Clone, Debug, PartialEq)]
pub struct Waiting {
    pub id: String,
    pub write: RawWrite,
    pub queued: i64,
    pub attempts: u32,
    /// Not before this time, in milliseconds since 1970.
    pub next: i64,
    pub last_error: Option<String>,
    pub failed: bool,
    /// The app stopped while this was on its way.
    pub sending: bool,
}

pub struct Work {
    database: Database,
    secrets: Arc<Secrets>,
}

const COLUMNS: &str = "id, server, method, path, query, body, description, invalidates, queued,
    attempts, next, last_error, failed, sending";

fn method_name(method: Method) -> &'static str {
    match method {
        Method::Get => "GET",
        Method::Post => "POST",
        Method::Put => "PUT",
        Method::Delete => "DELETE",
        Method::Patch => "PATCH",
    }
}

pub fn method_from(name: &str) -> Option<Method> {
    let all = [
        Method::Get,
        Method::Post,
        Method::Put,
        Method::Delete,
        Method::Patch,
    ];
    all.into_iter()
        .find(|method| method_name(*method).eq_ignore_ascii_case(name))
}

impl Work {
    pub fn new(folder: &Path, secrets: Arc<Secrets>) -> Self {
        let schema = "CREATE TABLE IF NOT EXISTS queue (
                turn INTEGER PRIMARY KEY AUTOINCREMENT, id TEXT NOT NULL UNIQUE,
                server TEXT NOT NULL, method TEXT NOT NULL, path TEXT NOT NULL,
                query TEXT NOT NULL, body BLOB, description TEXT NOT NULL,
                invalidates TEXT NOT NULL, queued INTEGER NOT NULL, attempts INTEGER NOT NULL,
                next INTEGER NOT NULL, last_error TEXT, failed INTEGER NOT NULL,
                sending INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS marks (name TEXT PRIMARY KEY, value TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS notices (name TEXT PRIMARY KEY, at INTEGER NOT NULL);";
        Self {
            database: Database::new(folder.join("work.db"), schema),
            secrets,
        }
    }

    /// Adds a change, or does nothing when its id is already there.
    pub fn add(&self, waiting: &Waiting) -> Result<()> {
        let write = &waiting.write;
        // A body may hold a password for an indexer.
        let body = match &write.body {
            Some(body) => Some(self.secrets.seal_bytes(body.as_bytes())?),
            None => None,
        };
        self.database.run(|db| {
            db.execute(
                &format!(
                    "INSERT OR IGNORE INTO queue ({COLUMNS})
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"
                ),
                params![
                    waiting.id,
                    write.server.0,
                    method_name(write.method),
                    write.path,
                    list(&write.query),
                    body,
                    write.description,
                    list(&write.invalidates),
                    waiting.queued,
                    waiting.attempts,
                    waiting.next,
                    waiting.last_error,
                    waiting.failed,
                    waiting.sending,
                ],
            )
        })?;
        Ok(())
    }

    /// Every waiting change, oldest first. One whose body cannot be opened any more is marked.
    pub fn all(&self) -> Result<Vec<Waiting>> {
        let rows = self.database.run(|db| {
            db.prepare(&format!("SELECT {COLUMNS} FROM queue ORDER BY turn"))?
                .query_map([], |row| {
                    let method: String = row.get(2)?;
                    let query: String = row.get(4)?;
                    let body: Option<Vec<u8>> = row.get(5)?;
                    let invalidates: String = row.get(7)?;
                    let waiting = Waiting {
                        id: row.get(0)?,
                        write: RawWrite {
                            server: ServerId(row.get(1)?),
                            method: method_from(&method).unwrap_or(Method::Post),
                            path: row.get(3)?,
                            query: serde_json::from_str(&query).unwrap_or_default(),
                            body: None,
                            upload: None,
                            description: row.get(6)?,
                            queueable: true,
                            invalidates: serde_json::from_str(&invalidates).unwrap_or_default(),
                        },
                        queued: row.get(8)?,
                        attempts: row.get(9)?,
                        next: row.get(10)?,
                        last_error: row.get(11)?,
                        failed: row.get(12)?,
                        sending: row.get(13)?,
                    };
                    Ok((waiting, body))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()
        })?;
        Ok(rows
            .into_iter()
            .map(|(mut waiting, body)| {
                let Some(body) = body else { return waiting };
                match self.secrets.open_bytes(&body).map(String::from_utf8) {
                    Ok(Ok(body)) => waiting.write.body = Some(body),
                    _ => {
                        waiting.failed = true;
                        waiting.last_error = Some(Error::SecretsLost.to_string());
                    }
                }
                waiting
            })
            .collect())
    }

    /// Stores how far a change has come.
    pub fn update(&self, waiting: &Waiting) -> Result<()> {
        self.database.run(|db| {
            db.execute(
                "UPDATE queue SET attempts = ?, next = ?, last_error = ?, failed = ?, sending = ?
                 WHERE id = ?",
                params![
                    waiting.attempts,
                    waiting.next,
                    waiting.last_error,
                    waiting.failed,
                    waiting.sending,
                    waiting.id
                ],
            )
        })?;
        Ok(())
    }

    pub fn remove(&self, id: &str) -> Result<()> {
        self.database
            .run(|db| db.execute("DELETE FROM queue WHERE id = ?", params![id]))?;
        Ok(())
    }

    pub fn forget(&self, server: &ServerId) -> Result<()> {
        self.database.run(|db| {
            db.execute("DELETE FROM queue WHERE server = ?", params![server.0])?;
            db.execute("DELETE FROM marks WHERE name = ?", params![mark(server)])
        })?;
        Ok(())
    }

    /// Whether something that happens once has happened. Answers true when that is unknown.
    pub fn is_done(&self, what: &str) -> bool {
        let found = self.database.run(|db| {
            let found = "SELECT value FROM marks WHERE name = ?";
            db.query_row(found, params![what], |row| row.get::<_, String>(0))
                .optional()
        });
        found.map_or(true, |found| found.is_some())
    }

    /// Adds changes and notes that this was done, both or neither.
    pub fn add_once(&self, what: &str, all: &[Waiting]) -> Result<()> {
        if self.is_done(what) {
            return Ok(());
        }
        // An id that is already there is left alone, so an interrupted run can start again.
        all.iter().try_for_each(|waiting| self.add(waiting))?;
        self.database.run(|db| {
            db.execute(
                "INSERT OR REPLACE INTO marks (name, value) VALUES (?, 'done')",
                params![what],
            )
        })?;
        Ok(())
    }

    /// What the last background check of a server saw.
    pub fn seen(&self, server: &ServerId) -> Option<String> {
        let found = self.database.run(|db| {
            db.query_row(
                "SELECT value FROM marks WHERE name = ?",
                params![mark(server)],
                |row| row.get(0),
            )
            .optional()
        });
        found.ok().flatten()
    }

    /// Stores what was seen together with the notices it led to, and answers which of them are
    /// new. After a crash neither happened or both did, so nothing is reported twice.
    pub fn see(
        &self,
        server: &ServerId,
        value: &str,
        notices: &[(String, i64)],
        now: i64,
    ) -> Result<Vec<bool>> {
        self.database.run(|db| {
            let task = db.transaction()?;
            task.execute(
                "INSERT OR REPLACE INTO marks (name, value) VALUES (?, ?)",
                params![mark(server), value],
            )?;
            let mut fresh = Vec::with_capacity(notices.len());
            for (name, again_after) in notices {
                let last: Option<i64> = task
                    .query_row(
                        "SELECT at FROM notices WHERE name = ?",
                        params![name],
                        |row| row.get(0),
                    )
                    .optional()?;
                // A clock that went back must not hide a notice for good.
                let new =
                    last.is_none_or(|last| now - last >= *again_after || now < last - 86_400_000);
                if new {
                    task.execute(
                        "INSERT OR REPLACE INTO notices (name, at) VALUES (?, ?)",
                        params![name, now],
                    )?;
                }
                fresh.push(new);
            }
            let old = now - 180 * 86_400_000;
            task.execute("DELETE FROM notices WHERE at < ?", params![old])?;
            task.commit()?;
            Ok(fresh)
        })
    }
}

fn mark(server: &ServerId) -> String {
    format!("check:{}", server.0)
}

/// A list of text as JSON, which cannot fail.
fn list(value: &impl serde::Serialize) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "[]".to_owned())
}
