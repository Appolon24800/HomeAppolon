//! Reads every list and page the app shows from the real servers. Reports counts, never values.
//!
//! `ARR_TEST=~/Projects/HomeAppolon/local.arr-test.properties cargo test -p api --test live -- --ignored --nocapture`

use std::io::Write as _;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use api::*;
use model::{AppType, Get, RawGet, ServerId};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

struct Live {
    arr: Arr,
    url: String,
    key: String,
}

type Report = Arc<Mutex<Vec<(bool, String)>>>;

impl Live {
    /// curl reads the address and the key from its input, so no process list shows them.
    fn fetch(&self, get: &RawGet) -> Result<Vec<u8>, String> {
        let query: Vec<String> = get
            .query
            .iter()
            .map(|(name, value)| format!("{}={}", segment(name), segment(value)))
            .collect();
        let url = self.url.trim_end_matches('/');
        let config = format!(
            "url = \"{url}/{}?{}\"\nheader = \"X-Api-Key: {}\"\n",
            get.path,
            query.join("&"),
            self.key
        );
        let mut curl = Command::new("curl")
            .args([
                "-sS",
                "--globoff",
                "--compressed",
                "-m",
                "50",
                "-w",
                "\n%{http_code}",
                "-K",
                "-",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "curl is missing".to_owned())?;
        if let Some(mut input) = curl.stdin.take() {
            input
                .write_all(config.as_bytes())
                .map_err(|_| "curl stopped")?;
        }
        let mut body = curl.wait_with_output().map_err(|_| "curl failed")?.stdout;
        let status = body.split_off(
            body.iter()
                .rposition(|byte| *byte == b'\n')
                .ok_or("no answer")?,
        );
        match status.trim_ascii() {
            b"200" => Ok(body),
            status => Err(format!("status {}", String::from_utf8_lossy(status))),
        }
    }

    fn read<T: DeserializeOwned>(&self, get: Get<T>, report: &Report) -> Option<(T, Vec<u8>)> {
        let path = format!("{} {}", self.arr.app.name(), get.raw.path);
        let read = self.fetch(&get.raw).and_then(|body| {
            let value = serde_json::from_slice(&body)
                .map_err(|error| error.classify())
                .map_err(|kind| format!("decode: {kind:?}"))?;
            Ok((value, body))
        });
        match read {
            Ok(read) => Some(read),
            Err(error) => {
                report
                    .lock()
                    .expect("report")
                    .push((false, format!("{path}: {error}")));
                None
            }
        }
    }

    fn done(&self, path: &str, count: usize, mut lost: Vec<String>, report: &Report) {
        // Nothing of Bazarr is ever sent back whole.
        if self.arr.app == AppType::Bazarr {
            lost.retain(|name| name.ends_with("skipped"));
        }
        let mut line = format!("{} {path}: {count}", self.arr.app.name());
        if !lost.is_empty() {
            line += &format!(" changed by a round trip: {}", lost.join(", "));
        }
        report.lock().expect("report").push((lost.is_empty(), line));
    }

    fn list<T: Field + Serialize>(&self, get: Get<List<T>>, report: &Report) -> Vec<T> {
        let path = get.raw.path.clone();
        let Some((list, body)) = self.read(get, report) else {
            return Vec::new();
        };
        let sent: Value = serde_json::from_slice(&body).expect("read before");
        let sent = sent.get("data").cloned().unwrap_or(sent);
        let mut lost = compare_all(&sent, &list.items);
        if list.skipped > 0 {
            lost.push(format!("{} skipped", list.skipped));
        }
        self.done(&path, list.len(), lost, report);
        list.items
    }

    fn page<T: Field + Serialize>(&self, get: Get<Page<T>>, report: &Report) -> Vec<T> {
        let path = get.raw.path.clone();
        let Some((page, body)) = self.read(get, report) else {
            return Vec::new();
        };
        let sent: Value = serde_json::from_slice(&body).expect("read before");
        let sent = sent
            .get("records")
            .or(sent.get("data"))
            .cloned()
            .unwrap_or_default();
        self.done(
            &path,
            page.records.len(),
            compare_all(&sent, &page.records),
            report,
        );
        page.records
    }

    fn one<T: DeserializeOwned + Serialize>(&self, get: Get<T>, report: &Report) {
        let path = get.raw.path.clone();
        let Some((one, body)) = self.read(get, report) else {
            return;
        };
        let sent: Value = serde_json::from_slice(&body).expect("read before");
        let mut lost = Vec::new();
        compare(
            "",
            &sent,
            &serde_json::to_value(&one).expect("encodes"),
            &mut lost,
        );
        self.done(&path, 1, lost, report);
    }
}

fn compare_all<T: Serialize>(sent: &Value, read: &[T]) -> Vec<String> {
    let mut lost = Vec::new();
    for (sent, read) in sent.as_array().into_iter().flatten().zip(read) {
        compare(
            "",
            sent,
            &serde_json::to_value(read).expect("encodes"),
            &mut lost,
        );
    }
    lost
}

/// Names the fields that differ, without their values.
fn compare(at: &str, sent: &Value, back: &Value, lost: &mut Vec<String>) {
    match (sent, back) {
        (Value::Object(sent), Value::Object(back)) => {
            for (name, value) in sent {
                compare(
                    &format!("{at}.{name}"),
                    value,
                    back.get(name).unwrap_or(&Value::Null),
                    lost,
                );
            }
            for name in back.keys().filter(|name| !sent.contains_key(*name)) {
                note(format!("{at}.{name} added"), lost);
            }
        }
        (Value::Array(sent), Value::Array(back)) if sent.len() == back.len() => {
            for (sent, back) in sent.iter().zip(back) {
                compare(&format!("{at}[]"), sent, back, lost);
            }
        }
        (Value::Number(sent), Value::Number(back)) if sent.as_f64() == back.as_f64() => {}
        _ if sent == back => {}
        _ => note(at.to_owned(), lost),
    }
}

fn note(name: String, lost: &mut Vec<String>) {
    if !lost.contains(&name) {
        lost.push(name);
    }
}

fn servers() -> Vec<Live> {
    let path = std::env::var("ARR_TEST").expect("ARR_TEST names the properties file");
    let text = std::fs::read_to_string(path).expect("the properties file is readable");
    let find = |name: String| {
        let line = text
            .lines()
            .find_map(|line| line.trim().strip_prefix(&name)?.strip_prefix('='));
        line.map(|value| value.trim().replace("\\:", ":"))
    };
    AppType::ALL
        .into_iter()
        .filter_map(|app| {
            Some(Live {
                arr: Arr::new(&ServerId(app.slug().into()), app),
                url: find(format!("{}.url", app.slug()))?,
                key: find(format!("{}.apikey", app.slug()))?,
            })
        })
        .collect()
}

fn shared(live: &Live, r: &Report) {
    let arr = &live.arr;
    let paging = Paging::first(30);
    live.one(arr.status(), r);
    live.list(arr.health(), r);
    live.list(arr.tasks(), r);
    live.list(arr.commands(), r);
    live.list(arr.backups(), r);
    live.list(arr.updates(), r);
    live.page(arr.log(&paging, Some("info")), r);
    live.list(arr.log_files(), r);
    live.list(arr.update_log_files(), r);
    live.one(arr.browse("/", true), r);
    live.list(arr.tag_details(), r);
    live.list(arr.list::<Tag>(), r);
    live.list(arr.list::<CustomFilter>(), r);
    live.list(arr.list::<Indexer>(), r);
    live.list(arr.schemas::<Indexer>(), r);
    live.list(arr.list::<DownloadClient>(), r);
    live.list(arr.schemas::<DownloadClient>(), r);
    live.list(arr.list::<Notification>(), r);
    live.list(arr.schemas::<Notification>(), r);
    live.one(arr.config::<HostConfig>(), r);
    live.one(arr.config::<UiConfig>(), r);
    live.one(arr.config::<DownloadClientConfig>(), r);
    live.page(arr.history(&paging.clone().sort("date", true), Some(1)), r);
    live.list(arr.history_since(1_798_000_000), r);
}

fn library(live: &Live, r: &Report) {
    let arr = &live.arr;
    let paging = Paging::first(30);
    live.list(arr.disk_space(), r);
    live.page(arr.queue(&paging), r);
    live.one(arr.queue_summary(), r);
    live.page(arr.blocklist(&paging), r);
    live.list(arr.list::<ImportList>(), r);
    live.list(arr.schemas::<ImportList>(), r);
    live.list(arr.list::<Metadata>(), r);
    live.list(arr.schemas::<Metadata>(), r);
    live.list(arr.list::<ImportListExclusion>(), r);
    live.list(arr.list::<QualityProfile>(), r);
    live.one(arr.quality_profile_schema(), r);
    live.list(arr.quality_definitions(), r);
    live.list(arr.list::<CustomFormat>(), r);
    live.list(arr.custom_format_schema(), r);
    live.list(arr.list::<DelayProfile>(), r);
    live.list(arr.list::<ReleaseProfile>(), r);
    live.list(arr.list::<RootFolder>(), r);
    live.list(arr.list::<RemotePathMapping>(), r);
    live.list(arr.list::<AutoTagging>(), r);
    live.list(arr.auto_tagging_schema(), r);
    live.list(arr.languages(), r);
    live.list(arr.indexer_flags(), r);
    live.one(arr.config::<MediaManagementConfig>(), r);
    live.one(arr.config::<IndexerConfig>(), r);
    let naming = arr.config::<NamingConfig>();
    if let Some((config, _)) = live.read(naming.clone(), r) {
        live.one(naming, r);
        live.one(arr.naming_examples(&config), r);
    }
    live.one(arr.parse("Some.Title.2020.1080p.WEB-DL.x264-GRP"), r);
}

const START: i64 = 1_796_000_000;
const END: i64 = 1_801_000_000;

fn radarr(live: &Live, r: &Report) {
    let (arr, paging) = (&live.arr, Paging::first(30));
    let movies = live.list(radarr::movies(arr), r);
    live.list(radarr::calendar(arr, START, END, true), r);
    live.page(radarr::missing(arr, &paging), r);
    live.page(radarr::cutoff_unmet(arr, &paging), r);
    live.list(radarr::collections(arr), r);
    live.list(radarr::discover(arr), r);
    live.list(radarr::lookup(arr, "tmdb:603"), r);
    live.one(radarr::lookup_tmdb(arr, 603), r);
    live.one(arr.quality_limits(), r);
    live.page(arr.exclusions(&paging), r);
    live.one(arr.config::<ImportListConfig>(), r);
    live.one(arr.config::<MetadataConfig>(), r);
    if let Some(movie) = movies.iter().find(|movie| movie.has_file) {
        live.one(radarr::movie(arr, movie.id), r);
        live.list(radarr::files(arr, movie.id), r);
        live.list(radarr::extra_files(arr, movie.id), r);
        live.list(radarr::credits(arr, movie.id), r);
        live.list(radarr::rename_preview(arr, movie.id), r);
        live.list(arr.history_of(movie.id), r);
        live.list(arr.queue_of(movie.id), r);
    }
}

fn sonarr(live: &Live, r: &Report) {
    let (arr, paging) = (&live.arr, Paging::first(30));
    let all = live.list(sonarr::all_series(arr), r);
    live.list(sonarr::calendar(arr, START, END, true), r);
    live.page(sonarr::missing(arr, &paging), r);
    live.page(sonarr::cutoff_unmet(arr, &paging), r);
    live.list(sonarr::lookup(arr, "tvdb:81189"), r);
    live.one(arr.quality_limits(), r);
    live.page(arr.exclusions(&paging), r);
    live.one(arr.config::<ImportListConfig>(), r);
    live.list(arr.list::<LanguageProfile>(), r);
    let filled = |series: &&Series| {
        series
            .statistics
            .as_ref()
            .is_some_and(|s| s.episode_file_count > 0)
    };
    if let Some(series) = all.iter().find(filled) {
        live.one(sonarr::series(arr, series.id), r);
        let episodes = live.list(sonarr::episodes(arr, series.id), r);
        if let Some(episode) = episodes.first() {
            live.one(sonarr::episode(arr, episode.id), r);
        }
        live.list(sonarr::files(arr, series.id), r);
        live.list(sonarr::rename_preview(arr, series.id, None), r);
        live.list(arr.history_of(series.id), r);
        live.list(arr.queue_of(series.id), r);
    }
}

fn lidarr(live: &Live, r: &Report) {
    let (arr, paging) = (&live.arr, Paging::first(30));
    let artists = live.list(lidarr::artists(arr), r);
    live.list(lidarr::calendar(arr, START, END, true), r);
    live.page(lidarr::missing(arr, &paging), r);
    live.page(lidarr::cutoff_unmet(arr, &paging), r);
    live.list(lidarr::lookup(arr, "daft punk"), r);
    live.list(lidarr::lookup_artist(arr, "daft punk"), r);
    live.list(lidarr::lookup_album(arr, "discovery"), r);
    live.list(arr.list::<MetadataProfile>(), r);
    live.one(arr.metadata_profile_schema(), r);
    live.one(arr.config::<MetadataProviderConfig>(), r);
    let filled = |artist: &&Artist| {
        artist
            .statistics
            .as_ref()
            .is_some_and(|s| s.track_file_count > 0)
    };
    if let Some(artist) = artists.iter().find(filled) {
        live.one(lidarr::artist(arr, artist.id), r);
        let albums = live.list(lidarr::albums(arr, artist.id), r);
        if let Some(album) = albums.first() {
            live.one(lidarr::album(arr, album.id), r);
            live.list(lidarr::tracks(arr, artist.id, album.id), r);
        }
        live.list(lidarr::files(arr, artist.id, None), r);
        live.list(lidarr::rename_preview(arr, artist.id, None), r);
        live.list(lidarr::retag_preview(arr, artist.id, None), r);
        live.list(arr.history_of(artist.id), r);
        live.list(arr.queue_of(artist.id), r);
    }
}

fn prowlarr(live: &Live, r: &Report) {
    let arr = &live.arr;
    live.list(arr.list::<Application>(), r);
    live.list(arr.schemas::<Application>(), r);
    live.list(arr.list::<IndexerProxy>(), r);
    live.list(arr.schemas::<IndexerProxy>(), r);
    live.list(arr.list::<AppProfile>(), r);
    live.one(arr.app_profile_schema(), r);
    live.one(arr.config::<DevelopmentConfig>(), r);
    live.list(prowlarr::categories(arr), r);
    live.one(prowlarr::stats(arr, None, None), r);
    live.list(prowlarr::statuses(arr), r);
    live.list(prowlarr::interface_languages(arr), r);
}

fn bazarr(live: &Live, r: &Report) {
    use api::bazarr::*;
    let arr = &live.arr;
    live.one(badges(arr), r);
    let series = live.list(all_series(arr), r);
    let films = live.list(movies(arr), r);
    if let Some(series) = series.first() {
        live.list(bazarr::series(arr, series.sonarr_series_id), r);
        live.list(episodes(arr, series.sonarr_series_id), r);
    }
    if let Some(film) = films.first() {
        live.list(movie(arr, film.radarr_id), r);
    }
    live.page(wanted_episodes(arr, 0, 30), r);
    live.page(wanted_movies(arr, 0, 30), r);
    live.page(episode_history(arr, 0, 30), r);
    live.page(movie_history(arr, 0, 30), r);
    live.one(history_stats(arr, "week"), r);
    live.list(episode_blacklist(arr), r);
    live.list(movie_blacklist(arr), r);
    live.list(languages(arr), r);
    live.list(profiles(arr), r);
    live.list(providers(arr), r);
    live.list(tasks(arr), r);
    live.list(jobs(arr), r);
    live.one(status(arr), r);
    live.list(health(arr), r);
    live.list(backups(arr), r);
    live.list(logs(arr), r);
    live.list(announcements(arr), r);
    live.list(releases(arr), r);
    live.list(find(arr, "the"), r);
    live.list(series_tags(arr), r);
    live.list(movie_tags(arr), r);
    live.list(browse(arr, "/"), r);
}

#[test]
#[ignore = "reads the real servers"]
fn every_get_decodes() {
    let report = Report::default();
    let servers = servers();
    assert_eq!(servers.len(), 5, "one server of each kind");
    std::thread::scope(|scope| {
        for live in &servers {
            let r = &report;
            if live.arr.app == AppType::Bazarr {
                scope.spawn(move || bazarr(live, r));
                continue;
            }
            scope.spawn(move || shared(live, r));
            match live.arr.app {
                AppType::Radarr => scope.spawn(move || radarr(live, r)),
                AppType::Sonarr => scope.spawn(move || sonarr(live, r)),
                AppType::Lidarr => scope.spawn(move || lidarr(live, r)),
                _ => scope.spawn(move || prowlarr(live, r)),
            };
            if live.arr.app != AppType::Prowlarr {
                scope.spawn(move || library(live, r));
            }
        }
    });
    let mut lines = report.lock().expect("report").clone();
    lines.sort();
    let bad = lines.iter().filter(|(good, _)| !good).count();
    for (good, line) in &lines {
        println!("{} {line}", if *good { "ok " } else { "BAD" });
    }
    println!("{} requests, {bad} with a problem", lines.len());
    assert_eq!(bad, 0);
}
