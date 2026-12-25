//! The background check: what happened on the servers since the last one, as notifications and on
//! the home screen, and when to look again.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use api::{Arr, EventKind, HealthLevel, HistoryItem, Paging, QueueItem, TrackedDownloadState, iso};
use model::{
    AppType, Channel, Error, Get, Glance, GlanceRow, Notice, NotificationChannels, Policy, Result,
    ServerId,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::address::server_link;
use crate::core::{Core, blocking};
use crate::renew::Asker;
use crate::state::StoredServer;

const HOUR: i64 = 3600;
const DAY_MS: i64 = 24 * 3600 * 1000;
const SHORTEST: Duration = Duration::from_secs(15 * 60);
const USUAL: Duration = Duration::from_secs(30 * 60);
const LONGEST: Duration = Duration::from_secs(6 * 3600);

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct ServerRows {
    /// With the time they are sorted by.
    upcoming: Vec<(i64, String, String)>,
    downloads: Vec<(String, String, Option<u8>)>,
    problems: usize,
}

/// What the last check of a server saw. `None` was never seen, so that its first sight reports
/// nothing.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Seen {
    history: Option<i64>,
    queue_errors: Option<bool>,
    health: Option<BTreeSet<String>>,
    low_disks: Option<BTreeSet<String>>,
    indexers: Option<BTreeSet<i64>>,
    missing: Option<i64>,
    rows: ServerRows,
}

/// Something to tell, with a name that is the same each time it is found.
struct News {
    name: String,
    /// It may be told again after this many milliseconds.
    again: i64,
    channel: Channel,
    body: String,
}

struct Look {
    seen: Seen,
    news: Vec<News>,
    busy: bool,
    failed: bool,
}

fn wanted(channels: NotificationChannels, channel: Channel) -> bool {
    match channel {
        Channel::Grab => channels.grab,
        Channel::Import => channels.import,
        Channel::Fail => channels.fail,
        Channel::Health => channels.health,
        Channel::Disk => channels.disk,
    }
}

impl Core {
    /// Looks at every server once. Plans the next check whatever happens.
    pub async fn background_check(self: Arc<Self>) -> Result<()> {
        self.check_online();
        if self.platform.is_online() {
            self.drain_all(true).await.ok();
        }
        let servers = self.state.read(|state| state.servers.clone());
        let looks = servers.iter().map(|server| self.look(server));
        let looks = futures::future::join_all(looks).await;
        let busy = looks.iter().flatten().any(|look| look.busy);
        let failed = looks
            .iter()
            .any(|look| look.as_ref().is_none_or(|look| look.failed));
        let quiet = looks.iter().flatten().any(|look| !look.failed);
        let mut result = Ok(());
        for (server, look) in servers.iter().zip(looks) {
            let Some(look) = look else { continue };
            if let Err(error) = self.tell(server, look).await {
                result = Err(error);
            }
        }
        self.publish_glance();
        let last = self
            .state
            .read(|state| state.interval)
            .map(Duration::from_secs);
        let next = next_interval(busy, failed && !quiet, last);
        let core = self.clone();
        let stored = blocking(move || {
            core.state.change(|state| {
                state.interval = Some(next.as_secs());
                Ok(())
            })
        });
        stored.await.ok();
        self.platform.schedule_check(next);
        result
    }

    async fn tell(self: &Arc<Self>, server: &StoredServer, look: Look) -> Result<()> {
        let enabled = self.state.read(|state| {
            let on = state.notifications.unwrap_or(true);
            let server = state.server(&server.id)?;
            Some((on, server.notifications))
        });
        // The server was removed meanwhile.
        let Some((on, channels)) = enabled else {
            return Ok(());
        };
        let (core, id) = (self.clone(), server.id.clone());
        let news: Vec<News> = look.news;
        let (fresh, news) = blocking(move || {
            let seen = serde_json::to_string(&look.seen).map_err(|_| Error::Storage {
                detail: "a check could not be written".into(),
            })?;
            let names: Vec<(String, i64)> = news
                .iter()
                .map(|news| (format!("{}:{}", id.0, news.name), news.again))
                .collect();
            let fresh = core.work.see(&id, &seen, &names, core.now_ms())?;
            Ok((fresh, news))
        })
        .await?;
        for (news, fresh) in news.into_iter().zip(fresh) {
            if !fresh || !on || !wanted(channels, news.channel) {
                continue;
            }
            self.platform.notify(Notice {
                key: format!("{}:{}", server.id.0, news.name),
                channel: news.channel,
                group: server.name.clone(),
                title: server.name.clone(),
                body: news.body,
                link: server_link(&server.id),
            });
        }
        Ok(())
    }

    /// Asks one server. A part that fails keeps what was seen before. `None` when nothing
    /// answered.
    async fn look(self: &Arc<Self>, server: &StoredServer) -> Option<Look> {
        let (core, id) = (self.clone(), server.id.clone());
        let seen = blocking(move || Ok(core.work.seen(&id)))
            .await
            .ok()
            .flatten();
        let seen: Seen = seen
            .and_then(|seen| serde_json::from_str(&seen).ok())
            .unwrap_or_default();
        let mut look = Look {
            seen,
            news: Vec::new(),
            busy: false,
            failed: false,
        };
        let arr = Arr::new(&server.id, server.app);
        match server.app {
            AppType::Bazarr => self.look_at_bazarr(&arr, &mut look).await?,
            AppType::Prowlarr => {
                self.look_at_health(&arr, &mut look).await?;
                self.look_at_indexers(&arr, &mut look).await;
            }
            _ => {
                self.look_at_health(&arr, &mut look).await?;
                self.look_at_downloads(&arr, &mut look).await;
                self.look_at_disks(&arr, &mut look).await;
                self.look_at_calendar(&arr, &mut look).await;
            }
        }
        Some(look)
    }

    async fn ask<T: DeserializeOwned + Send + 'static>(
        self: &Arc<Self>,
        get: Get<T>,
        look: &mut Look,
    ) -> Option<T> {
        let body = self.clone().read(get.raw, Policy::Refresh, Asker::Nobody);
        let body = body.await.ok();
        let body = body.filter(|body| body.stale.is_none());
        let value = match body {
            Some(body) => blocking(move || {
                serde_json::from_slice(&body.value).map_err(|error| Error::Unexpected {
                    detail: error.to_string(),
                })
            })
            .await
            .ok(),
            None => None,
        };
        look.failed |= value.is_none();
        value
    }

    async fn look_at_health(self: &Arc<Self>, arr: &Arr, look: &mut Look) -> Option<()> {
        let issues = self.ask(arr.health(), look).await?;
        let mut keys = BTreeSet::new();
        look.seen.rows.problems = 0;
        for issue in &issues {
            if issue.kind == HealthLevel::Ok {
                continue;
            }
            look.seen.rows.problems += 1;
            let key = format!("{}:{}", issue.source, issue.message);
            let new = look
                .seen
                .health
                .as_ref()
                .is_some_and(|seen| !seen.contains(&key));
            if new {
                let body = [&issue.message, &issue.source]
                    .into_iter()
                    .find(|text| !text.trim().is_empty());
                look.news.push(News {
                    name: format!("health:{key}"),
                    again: DAY_MS,
                    channel: Channel::Health,
                    body: body
                        .map_or("A health check failed.", |text| text)
                        .to_owned(),
                });
            }
            keys.insert(key);
        }
        look.seen.health = Some(keys);
        Some(())
    }

    async fn look_at_indexers(self: &Arc<Self>, arr: &Arr, look: &mut Look) {
        let Some(statuses) = self.ask(api::prowlarr::statuses(arr), look).await else {
            return;
        };
        let now = self.now_ms() / 1000;
        let paused: Vec<_> = statuses
            .iter()
            .filter(|status| {
                let until = status.disabled_till.seconds();
                !status.most_recent_failure.is_empty() && until.is_none_or(|until| until > now)
            })
            .collect();
        let new: Vec<_> = paused
            .iter()
            .filter(|status| {
                let seen = look.seen.indexers.as_ref();
                seen.is_some_and(|seen| !seen.contains(&status.indexer_id))
            })
            .map(|status| (status.indexer_id, status.initial_failure.0.clone()))
            .collect();
        look.seen.indexers = Some(paused.iter().map(|status| status.indexer_id).collect());
        if new.is_empty() {
            return;
        }
        let known = self
            .ask(arr.list::<api::Indexer>(), look)
            .await
            .unwrap_or_default();
        for (id, since) in new {
            let name = known.iter().find(|indexer| indexer.id == id);
            let name = name.map_or_else(|| format!("Indexer {id}"), |found| found.name.clone());
            look.news.push(News {
                name: format!("indexer:{id}:{since}"),
                again: i64::MAX,
                channel: Channel::Fail,
                body: format!("{name} is unavailable after failures."),
            });
        }
    }

    async fn look_at_downloads(self: &Arc<Self>, arr: &Arr, look: &mut Look) {
        let paging = Paging::first(100).sort("timeleft", false);
        if let Some(queue) = self.ask(arr.queue(&paging), look).await {
            let active = |item: &&QueueItem| {
                !matches!(
                    item.tracked_download_state,
                    TrackedDownloadState::Imported
                        | TrackedDownloadState::Failed
                        | TrackedDownloadState::Ignored
                )
            };
            look.busy |= queue.records.iter().any(|item| active(&item));
            look.seen.rows.downloads = queue
                .records
                .iter()
                .filter(active)
                .take(8)
                .map(row)
                .collect();
        }
        if let Some(summary) = self.ask(arr.queue_summary(), look).await {
            let errors = summary.errors || summary.unknown_errors;
            look.seen.rows.problems += usize::from(errors);
            if errors && look.seen.queue_errors == Some(false) {
                look.news.push(News {
                    name: "queue-errors".into(),
                    again: 6 * 3600 * 1000,
                    channel: Channel::Fail,
                    body: "A download reports errors.".into(),
                });
            }
            look.seen.queue_errors = Some(errors);
        }
        let paging = Paging::first(100).sort("date", true);
        let Some(history) = self.ask(arr.history(&paging, None), look).await else {
            return;
        };
        let newest = history.records.iter().map(|item| item.id).max();
        let last = look.seen.history;
        // A restored backup or an emptied history starts over.
        look.seen.history = Some(newest.unwrap_or(0));
        let Some(last) = last else { return };
        let mut fresh: Vec<&HistoryItem> = history
            .records
            .iter()
            .filter(|item| item.id > last)
            .collect();
        fresh.sort_by_key(|item| item.id);
        tell_history(&fresh, &mut look.news);
    }

    async fn look_at_disks(self: &Arc<Self>, arr: &Arr, look: &mut Look) {
        let Some(disks) = self.ask(arr.disk_space(), look).await else {
            return;
        };
        let low = disks.iter().filter(|disk| {
            disk.total_space > 0 && disk.free_space.saturating_mul(20) < disk.total_space
        });
        let mut paths = BTreeSet::new();
        for disk in low {
            let new = look
                .seen
                .low_disks
                .as_ref()
                .is_some_and(|seen| !seen.contains(&disk.path));
            if new {
                let percent = disk.free_space.max(0).saturating_mul(100) / disk.total_space;
                look.news.push(News {
                    name: format!("disk:{}", disk.path),
                    again: DAY_MS,
                    channel: Channel::Disk,
                    body: format!("{} has {percent}% free.", disk.path),
                });
            }
            paths.insert(disk.path.clone());
        }
        look.seen.low_disks = Some(paths);
    }

    async fn look_at_calendar(self: &Arc<Self>, arr: &Arr, look: &mut Look) {
        let now = self.now_ms() / 1000;
        // Whole hours, so that checks close together use one stored answer.
        let start = now - now.rem_euclid(HOUR) - 24 * HOUR;
        let end = start + 9 * 24 * HOUR;
        let rows: Option<Vec<(i64, String, String)>> = match arr.app {
            AppType::Radarr => {
                let movies = self
                    .ask(api::radarr::calendar(arr, start, end, false), look)
                    .await;
                movies.map(|movies| {
                    let release = |movie: &api::Movie| {
                        let dates = [
                            (&movie.digital_release, "Digital"),
                            (&movie.physical_release, "Physical"),
                            (&movie.in_cinemas, "Cinema"),
                        ];
                        dates
                            .into_iter()
                            .filter_map(|(date, kind)| Some((date.seconds()?, kind)))
                            .filter(|(date, _)| (now - 24 * HOUR..end).contains(date))
                            .min()
                    };
                    let row = |movie: &api::Movie| {
                        let (date, kind) = release(movie)?;
                        Some((date, movie.title.clone(), kind.to_owned()))
                    };
                    movies.iter().filter_map(row).collect()
                })
            }
            AppType::Sonarr => {
                let episodes = self
                    .ask(api::sonarr::calendar(arr, start, end, false), look)
                    .await;
                episodes.map(|episodes| {
                    let row = |episode: &api::Episode| {
                        let series = episode.series.as_ref().map_or("", |series| &series.title);
                        let title = if series.is_empty() {
                            &episode.title
                        } else {
                            series
                        };
                        let date = episode.air_date_utc.seconds()?;
                        Some((date, title.to_owned(), episode.code()))
                    };
                    episodes
                        .iter()
                        .filter(|episode| !episode.has_file)
                        .filter_map(row)
                        .collect()
                })
            }
            AppType::Lidarr => {
                let albums = self
                    .ask(api::lidarr::calendar(arr, start, end, false), look)
                    .await;
                albums.map(|albums| {
                    let row = |album: &api::Album| {
                        let artist = album.artist.as_ref();
                        let artist = artist.map_or("", |artist| &artist.artist_name);
                        let date = album.release_date.seconds()?;
                        Some((date, artist.to_owned(), album.title.clone()))
                    };
                    albums.iter().filter_map(row).collect()
                })
            }
            _ => return,
        };
        let Some(mut rows) = rows else { return };
        look.busy |= rows
            .iter()
            .any(|(date, ..)| (now..now + 6 * HOUR).contains(date));
        rows.retain(|(date, ..)| *date >= now - now.rem_euclid(24 * HOUR));
        rows.sort();
        rows.truncate(12);
        look.seen.rows.upcoming = rows;
    }

    async fn look_at_bazarr(self: &Arc<Self>, arr: &Arr, look: &mut Look) -> Option<()> {
        let badges = self.ask(api::bazarr::badges(arr), look).await?;
        let missing = badges.episodes + badges.movies;
        if let Some(before) = look.seen.missing
            && before > missing
        {
            let found = before - missing;
            look.news.push(News {
                name: format!("subtitles:{}", iso(self.now_ms() / 1000)),
                again: i64::MAX,
                channel: Channel::Import,
                body: match found {
                    1 => "Subtitles were found for 1 item.".into(),
                    found => format!("Subtitles were found for {found} items."),
                },
            });
        }
        look.seen.missing = Some(missing);
        let issues = self.ask(api::bazarr::health(arr), look).await?;
        let mut keys = BTreeSet::new();
        for issue in &issues {
            let key = format!("{}:{}", issue.object, issue.issue);
            let new = look
                .seen
                .health
                .as_ref()
                .is_some_and(|seen| !seen.contains(&key));
            if new {
                look.news.push(News {
                    name: format!("health:{key}"),
                    again: DAY_MS,
                    channel: Channel::Health,
                    body: match issue.object.as_str() {
                        "" => issue.issue.clone(),
                        object => format!("{object}: {}", issue.issue),
                    },
                });
            }
            keys.insert(key);
        }
        look.seen.rows.problems = issues.len();
        look.seen.health = Some(keys);
        Some(())
    }

    /// Updates the home screen from what the last checks found.
    pub fn publish_glance(self: &Arc<Self>) {
        let core = self.clone();
        tokio::task::spawn_blocking(move || {
            let glance = core.glance();
            core.platform.publish(glance);
        });
    }

    fn glance(&self) -> Glance {
        let now = self.now_ms() / 1000;
        let mut upcoming = Vec::new();
        let mut downloads = Vec::new();
        let mut problems = 0;
        let servers: Vec<ServerId> = self.state.read(|state| {
            state
                .servers
                .iter()
                .map(|server| server.id.clone())
                .collect()
        });
        for id in &servers {
            let seen = self.work.seen(id);
            let seen: Option<Seen> = seen.and_then(|seen| serde_json::from_str(&seen).ok());
            let Some(rows) = seen.map(|seen| seen.rows) else {
                continue;
            };
            let link = server_link(id);
            problems += rows.problems;
            for (date, title, detail) in rows.upcoming {
                upcoming.push((date, title, detail, link.clone()));
            }
            for (title, detail, progress) in rows.downloads {
                downloads.push(GlanceRow {
                    title,
                    detail,
                    progress,
                    link: link.clone(),
                });
            }
        }
        upcoming.sort();
        let favorites = self.state.read(|state| state.favorites.clone());
        let dashboard = self.dashboard();
        let services = || {
            let groups = dashboard.iter().flat_map(|dashboard| &dashboard.groups);
            groups.flat_map(|group| &group.services)
        };
        Glance {
            upcoming: upcoming
                .into_iter()
                .take(12)
                .map(|(date, title, detail, link)| GlanceRow {
                    detail: format!("{} \u{b7} {detail}", when(date, now)),
                    title,
                    progress: None,
                    link,
                })
                .collect(),
            downloads,
            favorites: favorites
                .iter()
                .filter_map(|id| services().find(|service| service.id == *id))
                .map(|service| GlanceRow {
                    title: service.name.clone(),
                    detail: service.subtitle.clone().unwrap_or_default(),
                    progress: None,
                    link: service.url.clone(),
                })
                .collect(),
            problems,
            updated_at: now,
        }
    }
}

/// Grabs and imports as one notice each, failures one by one.
fn tell_history(fresh: &[&HistoryItem], news: &mut Vec<News>) {
    let mut grabbed: Vec<(&str, String)> = Vec::new();
    let mut imported: Vec<String> = Vec::new();
    let mut first = [None, None];
    for item in fresh {
        match item.event_type {
            EventKind::Grabbed => {
                first[0].get_or_insert(item.id);
                // A season pack is one download with an entry for each episode.
                let same = |(id, _): &(&str, String)| !id.is_empty() && *id == item.download_id;
                if !grabbed.iter().any(same) {
                    grabbed.push((&item.download_id, title_of(item)));
                }
            }
            EventKind::DownloadFolderImported
            | EventKind::MovieFolderImported
            | EventKind::SeriesFolderImported
            | EventKind::DownloadImported => {
                first[1].get_or_insert(item.id);
                let title = title_of(item);
                if !imported.contains(&title) {
                    imported.push(title);
                }
            }
            EventKind::DownloadFailed | EventKind::AlbumImportIncomplete => {
                let verb = match item.event_type {
                    EventKind::DownloadFailed => "Download failed for",
                    _ => "Import incomplete for",
                };
                let reason = item.data.get("message").map(|text| text.trim());
                let reason = reason.filter(|text| !text.is_empty() && !text.starts_with('['));
                let reason = reason.map(|text| format!(": {}", shorten(text, 160)));
                news.push(News {
                    name: format!("failed:{}", item.id),
                    again: i64::MAX,
                    channel: Channel::Fail,
                    body: format!("{verb} {}{}", title_of(item), reason.unwrap_or_default()),
                });
            }
            _ => {}
        }
    }
    if let Some(id) = first[0] {
        let titles: Vec<String> = grabbed.into_iter().map(|(_, title)| title).collect();
        news.push(News {
            name: format!("grabbed:{id}"),
            again: i64::MAX,
            channel: Channel::Grab,
            body: format!("{} sent to the download client.", names(&titles)),
        });
    }
    if let Some(id) = first[1] {
        news.push(News {
            name: format!("imported:{id}"),
            again: i64::MAX,
            channel: Channel::Import,
            body: format!("{} finished importing.", names(&imported)),
        });
    }
}

fn names(titles: &[String]) -> String {
    match titles {
        [first, second, third, rest @ ..] if !rest.is_empty() => {
            format!("{first}, {second}, {third} and {} more", rest.len())
        }
        titles => titles.join(", "),
    }
}

fn shorten(text: &str, letters: usize) -> String {
    match text.char_indices().nth(letters) {
        Some((at, _)) => format!("{}...", &text[..at]),
        None => text.to_owned(),
    }
}

fn title_of(item: &HistoryItem) -> String {
    if let Some(movie) = &item.movie {
        return movie.title.clone();
    }
    if let Some(series) = &item.series {
        return match &item.episode {
            Some(episode) => format!("{} {}", series.title, episode.code()),
            None => series.title.clone(),
        };
    }
    if let Some(artist) = &item.artist {
        return match &item.album {
            Some(album) => format!("{} - {}", artist.artist_name, album.title),
            None => artist.artist_name.clone(),
        };
    }
    item.source_title.clone()
}

fn row(item: &QueueItem) -> (String, String, Option<u8>) {
    let progress = (item.size > 0.0)
        .then(|| ((1.0 - item.sizeleft / item.size) * 100.0).clamp(0.0, 100.0) as u8);
    let title = match (&item.movie, &item.series, &item.episode, &item.album) {
        (Some(movie), ..) => movie.title.clone(),
        (_, Some(series), Some(episode), _) => format!("{} {}", series.title, episode.code()),
        (_, Some(series), None, _) => series.title.clone(),
        (_, _, _, Some(album)) => album.title.clone(),
        _ => item.title.clone(),
    };
    // Hours, minutes and seconds, with the days before them.
    let detail = item
        .timeleft
        .split('.')
        .next()
        .unwrap_or_default()
        .to_owned();
    (title, detail, progress)
}

/// Twice as long after each quiet check, short while something is about to happen.
fn next_interval(busy: bool, failed: bool, last: Option<Duration>) -> Duration {
    if busy {
        return SHORTEST;
    }
    match last {
        Some(last) if !failed && (SHORTEST..=LONGEST).contains(&last) => (last * 2).min(LONGEST),
        _ => USUAL,
    }
}

/// A date on the phone's clock, such as `Today 21:00` or `Fri 25 Dec`.
fn when(date: i64, now: i64) -> String {
    let local = |seconds: i64| seconds + offset(seconds);
    let (day, today) = (local(date).div_euclid(86400), local(now).div_euclid(86400));
    let clock = local(date).rem_euclid(86400) / 60;
    // Midnight in UTC is a date without a time.
    if date.rem_euclid(86400) == 0 {
        return day_name(date.div_euclid(86400), today);
    }
    format!(
        "{} {:02}:{:02}",
        day_name(day, today),
        clock / 60,
        clock % 60
    )
}

fn day_name(day: i64, today: i64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    match day - today {
        -1 => return "Yesterday".into(),
        0 => return "Today".into(),
        1 => return "Tomorrow".into(),
        _ => {}
    }
    let (_, month, date) = api::civil_from_days(day);
    let name = DAYS.get(day.rem_euclid(7) as usize).unwrap_or(&"");
    let month = MONTHS.get(month as usize - 1).unwrap_or(&"");
    format!("{name} {date} {month}")
}

/// Seconds between UTC and the phone's clock at a time.
#[allow(unsafe_code)]
fn offset(seconds: i64) -> i64 {
    let time = seconds as libc::time_t;
    // SAFETY: `localtime_r` writes to the struct it is given and keeps no pointer to it. All
    // zeros is a valid `tm`.
    unsafe {
        let mut local: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&time, &mut local).is_null() {
            return 0;
        }
        local.tm_gmtoff as i64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intervals() {
        let minutes = |count: u64| Duration::from_secs(count * 60);
        assert_eq!(next_interval(true, true, None), minutes(15));
        assert_eq!(next_interval(false, false, None), minutes(30));
        assert_eq!(next_interval(false, false, Some(minutes(30))), minutes(60));
        assert_eq!(
            next_interval(false, false, Some(minutes(300))),
            minutes(360)
        );
        assert_eq!(next_interval(false, true, Some(minutes(300))), minutes(30));
        assert_eq!(next_interval(false, false, Some(minutes(1))), minutes(30));
    }

    #[test]
    fn lists_of_names() {
        let all = ["A", "B", "C", "D", "E"].map(str::to_owned);
        assert_eq!(names(&all[..1]), "A");
        assert_eq!(names(&all[..3]), "A, B, C");
        assert_eq!(names(&all), "A, B, C and 2 more");
    }

    #[test]
    fn days() {
        assert_eq!(day_name(20_812, 20_812), "Today");
        assert_eq!(day_name(20_819, 20_812), "Fri 1 Jan");
        assert_eq!(shorten("éééé", 2), "éé...");
    }
}
