//! Covers and icons, kept on disk up to a size limit.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use futures::FutureExt;
use futures::future::{BoxFuture, WeakShared};
use http::Method;
use model::{AppType, Error, Result, ServerId, Trust};
use tokio::sync::Semaphore;
use url::Url;

use crate::address::{is_below, same_origin};
use crate::core::{Core, Target, blocking, looks_like_page};
use crate::files;
use crate::lock;
use crate::net::{Request, Route};
use crate::renew::Asker;
use crate::secrets::{base64_decode, sha256_hex};

type Answer = Result<Arc<[u8]>>;

pub struct Images {
    folder: PathBuf,
    cache: PathBuf,
    room: u64,
    /// Bytes on disk, or `None` until they were counted.
    used: Mutex<Option<u64>>,
    flights: Mutex<HashMap<String, WeakShared<BoxFuture<'static, Answer>>>>,
    /// Images a server does not have, and until when not to ask again.
    missing: Mutex<HashMap<String, SystemTime>>,
    permits: Arc<Semaphore>,
}

const LIMIT: usize = 16 * 1024 * 1024;
const DAY: Duration = Duration::from_secs(24 * 3600);

impl Images {
    pub fn new(folder: PathBuf, cache: PathBuf, room: u64) -> Self {
        Self {
            folder,
            cache,
            room,
            used: Mutex::default(),
            flights: Mutex::default(),
            missing: Mutex::default(),
            permits: Arc::new(Semaphore::new(8)),
        }
    }

    /// The engine's own folder.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The stored image and its age. Blocks.
    fn read(&self, name: &str, now: SystemTime) -> Option<(Vec<u8>, Duration)> {
        let path = self.cache.join(name);
        let written = std::fs::metadata(&path).ok()?.modified().ok()?;
        let bytes = std::fs::read(&path).ok()?;
        let age = now.duration_since(written).unwrap_or_default();
        kind_of(&bytes).then_some((bytes, age))
    }

    fn write(&self, name: &str, bytes: &[u8]) -> Result<()> {
        std::fs::create_dir_all(&self.cache).map_err(|error| files::failed(&error))?;
        let next = self.cache.join(format!("{name}.next"));
        let done = std::fs::write(&next, bytes)
            .and_then(|()| std::fs::rename(&next, self.cache.join(name)));
        done.map_err(|error| {
            std::fs::remove_file(&next).ok();
            files::failed(&error)
        })?;
        let mut used = lock(&self.used);
        let total = match *used {
            Some(used) => used + bytes.len() as u64,
            None => self.trim(u64::MAX),
        };
        *used = Some(if total > self.room {
            self.trim(self.room / 4 * 3)
        } else {
            total
        });
        Ok(())
    }

    /// Deletes the oldest images until at most `room` bytes are left. Answers what is left.
    fn trim(&self, room: u64) -> u64 {
        let mut all: Vec<(SystemTime, u64, PathBuf)> = std::fs::read_dir(&self.cache)
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                let entry = entry.ok()?;
                let data = entry.metadata().ok()?;
                data.is_file()
                    .then(|| Some((data.modified().ok()?, data.len(), entry.path())))?
            })
            .collect();
        all.sort();
        let mut total: u64 = all.iter().map(|(_, size, _)| size).sum();
        for (_, size, path) in all {
            if total <= room {
                break;
            }
            if std::fs::remove_file(path).is_ok() {
                total -= size;
            }
        }
        total
    }
}

/// Whether the bytes start like an image. A login page with status 200 does not.
fn kind_of(bytes: &[u8]) -> bool {
    let start = bytes.trim_ascii_start();
    let text = start.strip_prefix(b"\xef\xbb\xbf").unwrap_or(start);
    let known: [&[u8]; 7] = [
        b"\x89PNG",
        b"\xff\xd8\xff",
        b"GIF8",
        b"BM",
        b"\0\0\x01\0",
        b"<svg",
        b"<?xml",
    ];
    known
        .iter()
        .any(|known| text.starts_with(known) || bytes.starts_with(known))
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
        || matches!(
            bytes.get(4..12),
            Some(b"ftypavif" | b"ftypavis" | b"ftypmif1")
        )
        || (text.starts_with(b"<!--") || text.starts_with(b"<!DOCTYPE svg"))
            && text.windows(4).take(4096).any(|part| part == b"<svg")
}

fn data_url(url: &str) -> Answer {
    let bad = || Error::Unexpected {
        detail: "the image is not readable".into(),
    };
    let (kind, data) = url.split_once(',').ok_or_else(bad)?;
    let bytes = if kind.ends_with(";base64") {
        base64_decode(data).ok_or_else(bad)?
    } else {
        crate::address::decode(data).ok_or_else(bad)?.into_bytes()
    };
    Ok(bytes.into())
}

/// Where a server's image is. The Servarr applications protect the pages of their interface with
/// a login and the same files below their API with the key, so covers are read from the API.
fn server_image(target: &Target, url: &str) -> Result<Url> {
    let invalid = |_| Error::Invalid("The image's address is not valid".into());
    if url.starts_with("http://") || url.starts_with("https://") {
        let url = Url::parse(url).map_err(invalid)?;
        if !is_below(&url, &target.base) {
            return Ok(url);
        }
        return server_image(target, &url[url::Position::BeforePath..]);
    }
    let path = url.trim_start_matches('/');
    let prefix = target.base.path().trim_matches('/');
    let path = match path.strip_prefix(prefix) {
        Some(rest) if !prefix.is_empty() && rest.starts_with('/') => rest.trim_start_matches('/'),
        _ => path,
    };
    let path = match (path.strip_prefix("MediaCover/"), target.app) {
        (Some(rest), AppType::Radarr | AppType::Sonarr) => format!("api/v3/mediacover/{rest}"),
        (Some(rest), AppType::Lidarr) => match rest.strip_prefix("Albums/") {
            Some(rest) => format!("api/v1/mediacover/album/{rest}"),
            None => format!("api/v1/mediacover/artist/{rest}"),
        },
        _ => path.to_owned(),
    };
    target
        .base
        .join(&format!("{}{path}", target.base.path()))
        .map_err(invalid)
}

impl Core {
    pub async fn image(self: Arc<Self>, server: Option<ServerId>, url: String) -> Answer {
        let url = url.trim().to_owned();
        if url.is_empty() {
            return Err(Error::NotFound);
        }
        if url.starts_with("data:") {
            return blocking(move || data_url(&url)).await;
        }
        let target = match &server {
            Some(id) => Some(self.target(id).await?),
            None => None,
        };
        let place = match &target {
            Some(target) => server_image(target, &url)?,
            None => Url::parse(&url)
                .map_err(|_| Error::Invalid("The image's address is not valid".into()))?,
        };
        let owner = server.as_ref().map_or("", |id| id.0.as_str());
        let name = sha256_hex(format!("{owner}\n{place}").as_bytes());
        // A cover's address changes with the file. An icon keeps its name, and so does the picture
        // of an account, which its owner expects to see change.
        let fresh = match place.query() {
            Some(_) => DAY * 90,
            None if place.path().ends_with(crate::accounts::PICTURE) => DAY,
            None => DAY * 7,
        };
        let (core, now, wanted) = (self.clone(), self.now(), name.clone());
        let kept = blocking(move || Ok(core.images.read(&wanted, now))).await?;
        let old = match kept {
            Some((bytes, age)) if age < fresh => return Ok(bytes.into()),
            Some((bytes, _)) => Some(bytes),
            None => None,
        };
        let gone = lock(&self.images.missing)
            .get(&name)
            .is_some_and(|until| *until > now);
        let result = if gone {
            Err(Error::NotFound)
        } else {
            let since = Instant::now();
            let result = self.image_flight(name.clone(), target, place.clone()).await;
            match (&server, result) {
                (Some(id), Err(Error::Unauthorized))
                    if self.renew(id, since, Asker::Page).await =>
                {
                    let target = self.target(id).await?;
                    self.image_flight(name, Some(target), place).await
                }
                (_, result) => result,
            }
        };
        match (result, old) {
            (Err(_), Some(old)) => Ok(old.into()),
            (result, _) => result,
        }
    }

    fn image_flight(
        self: &Arc<Self>,
        name: String,
        target: Option<Arc<Target>>,
        place: Url,
    ) -> futures::future::Shared<BoxFuture<'static, Answer>> {
        let mut flights = lock(&self.images.flights);
        if let Some(flight) = flights.get(&name).and_then(WeakShared::upgrade)
            && flight.peek().is_none()
        {
            return flight;
        }
        let core = self.clone();
        let wanted = name.clone();
        let flight = async move { core.fetch_image(wanted, target, place).await }
            .boxed()
            .shared();
        flights.retain(|_, flight| flight.upgrade().is_some());
        if let Some(weak) = flight.downgrade() {
            flights.insert(name, weak);
        }
        flight
    }

    async fn fetch_image(
        self: Arc<Self>,
        name: String,
        target: Option<Arc<Target>>,
        place: Url,
    ) -> Answer {
        let _permit = self.images.permits.clone().acquire_owned().await;
        let own = target
            .as_ref()
            .is_some_and(|target| is_below(&place, &target.base));
        let reply = match &target {
            Some(target) => self.server_file(target, place).await,
            None => {
                let route = self.global_route().await?;
                self.fetch_public(&route, place, LIMIT).await
            }
        };
        let body = match reply {
            // The sign-in in front of the server answers with its page.
            Ok(reply) if own && looks_like_page(&reply) => return Err(Error::Unauthorized),
            Ok(reply) => reply.body,
            Err(error) => {
                if error == Error::NotFound {
                    let until = self.now() + Duration::from_secs(600);
                    lock(&self.images.missing).insert(name, until);
                }
                return Err(error);
            }
        };
        blocking(move || {
            if !kind_of(&body) {
                return Err(Error::Unexpected {
                    detail: "the answer is not an image".into(),
                });
            }
            if let Err(error) = self.images.write(&name, &body) {
                log::warn!("an image was not stored: {error}");
            }
            Ok(Arc::from(&*body))
        })
        .await
    }

    /// Reads a file through a server's proxy. `identity` adds the key only for addresses below
    /// the server's own, so a redirect elsewhere goes without it.
    async fn server_file(&self, target: &Target, place: Url) -> Result<crate::net::Reply> {
        let mut url = place;
        for _ in 0..5 {
            let own = same_origin(&url, &target.base);
            let request = Request {
                method: Method::GET,
                url: url.clone(),
                headers: self.identity(target, &url).await,
                body: Default::default(),
                wait: self.options.wait,
                limit: LIMIT,
            };
            let route = Route {
                via: target.route.via.clone(),
                trust: match own {
                    true => target.route.trust.clone(),
                    false => Trust::System,
                },
            };
            let reply = self.net.send(&route, request).await.map_err(|f| f.error)?;
            if reply.status.is_success() {
                return Ok(reply);
            }
            let next = reply
                .headers
                .get(http::header::LOCATION)
                .filter(|_| reply.status.is_redirection())
                .and_then(|place| url.join(place.to_str().ok()?).ok());
            url = next.ok_or_else(|| crate::core::rejection(&reply, &target.key))?;
        }
        Err(Error::NotFound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_come_from_the_api() {
        let target = |app, base: &str| Target {
            id: ServerId("a".into()),
            app,
            base: Url::parse(base).expect("url"),
            route: Route::default(),
            key: String::new(),
            login: None,
            revision: (0, 0),
        };
        let radarr = target(AppType::Radarr, "http://h:1/radarr/");
        let find = |target: &Target, url: &str| server_image(target, url).expect("url").to_string();
        let cover = "http://h:1/radarr/api/v3/mediacover/7/poster.jpg?lastWrite=1";
        assert_eq!(
            find(&radarr, "/radarr/MediaCover/7/poster.jpg?lastWrite=1"),
            cover
        );
        assert_eq!(find(&radarr, "/MediaCover/7/poster.jpg?lastWrite=1"), cover);
        assert_eq!(
            find(
                &radarr,
                "http://h:1/radarr/MediaCover/7/poster.jpg?lastWrite=1"
            ),
            cover
        );
        assert_eq!(
            find(&radarr, "https://cdn.example/x.jpg"),
            "https://cdn.example/x.jpg"
        );
        let lidarr = target(AppType::Lidarr, "http://h:1/");
        let album = "http://h:1/api/v1/mediacover/album/3/cover.jpg";
        assert_eq!(find(&lidarr, "/MediaCover/Albums/3/cover.jpg"), album);
        let bazarr = target(AppType::Bazarr, "http://h:1/bazarr/");
        let poster = "http://h:1/bazarr/images/series/1.jpg";
        assert_eq!(find(&bazarr, "/bazarr/images/series/1.jpg"), poster);
    }

    #[test]
    fn a_page_is_no_image() {
        assert!(kind_of(b"\x89PNG\r\n"));
        assert!(kind_of(b"  <svg xmlns=\"x\"/>"));
        assert!(kind_of(b"<!-- made by --> <svg/>"));
        assert!(!kind_of(b"<!doctype html><svg/>"));
        assert!(!kind_of(b""));
    }
}
