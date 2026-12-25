//! What the demo servers hold: invented films, series and music, with the odd record real servers
//! have too.

use jiff::{Timestamp, ToSpan as _};
use model::{AppType, Method, RawGet, RawWrite};
use serde_json::{Value, json};

use super::settings;

const MOVIES: [(&str, i64, &str); 24] = [
    ("Dune: Part Two", 2024, "Science Fiction"),
    ("The Grand Budapest Hotel", 2014, "Comedy"),
    ("Arrival", 2016, "Science Fiction"),
    ("Amélie", 2001, "Romance"),
    ("Parasite", 2019, "Thriller"),
    ("千と千尋の神隠し", 2001, "Animation"),
    ("Mad Max: Fury Road", 2015, "Action"),
    (
        "The Lord of the Rings: The Fellowship of the Ring",
        2001,
        "Adventure",
    ),
    (
        "Dr. Strangelove or: How I Learned to Stop Worrying and Love the Bomb",
        1964,
        "Comedy",
    ),
    ("Blade Runner 2049", 2017, "Science Fiction"),
    ("Paddington 2", 2017, "Family"),
    ("كفرناحوم", 2018, "Drama"),
    ("Whiplash", 2014, "Drama"),
    ("Heat", 1995, "Crime"),
    ("Alien", 1979, "Horror"),
    ("Oppenheimer", 2023, "History"),
    ("Portrait of a Lady on Fire", 2019, "Romance"),
    ("Spider-Man: Into the Spider-Verse", 2018, "Animation"),
    ("Moon", 2009, "Science Fiction"),
    ("In the Mood for Love", 2000, "Romance"),
    ("Perfect Days", 2023, "Drama"),
    ("The Thing", 1982, "Horror"),
    ("Untitled Heist Project", 0, "Crime"),
    ("Past Lives", 2023, "Drama"),
];
const SERIES: [(&str, i64, &str); 12] = [
    ("The Bear", 2022, "FX"),
    ("Severance", 2022, "Apple TV+"),
    ("Andor", 2022, "Disney+"),
    ("Shōgun", 2024, "FX"),
    ("The Expanse", 2015, "Prime Video"),
    ("Slow Horses", 2022, "Apple TV+"),
    ("Twin Peaks", 1990, "ABC"),
    ("Arcane", 2021, "Netflix"),
    ("Fargo", 2014, "FX"),
    ("Planet Earth III", 2023, "BBC One"),
    ("Only Murders in the Building", 2021, "Hulu"),
    ("Foundation", 2021, "Apple TV+"),
];
const ARTISTS: [&str; 12] = [
    "Daft Punk",
    "Björk",
    "Radiohead",
    "Kendrick Lamar",
    "宇多田ヒカル",
    "Nils Frahm",
    "Stromae",
    "Khruangbin",
    "Fela Kuti",
    "Portishead",
    "Caroline Polachek",
    "Godspeed You! Black Emperor",
];
const PLOT: &str = "A stranger arrives in a town that does not want to be found, and stays longer \
    than planned. What starts as a favor turns into a promise, and the promise into a journey \
    that takes them through winter, across a border and back to a house they had sworn never to \
    enter again. Along the way they learn who kept the secret, and why.";

pub(super) struct Media {
    movies: Vec<Value>,
    series: Vec<Value>,
    artists: Vec<Value>,
    /// Albums and episodes that are monitored differently from how they started.
    changed: std::collections::HashMap<(String, i64), bool>,
    queue: Vec<Value>,
    blocked: Vec<Value>,
    pub(super) settings: settings::Store,
    items: usize,
}

pub(super) fn now() -> Timestamp {
    crate::format::now().timestamp()
}

/// A moment some days and hours from now.
pub(super) fn at(days: i64, hours: i64) -> String {
    let time = now()
        .checked_add((days * 24 + hours).hours())
        .unwrap_or_default();
    time.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()
}

fn day(days: i64) -> String {
    format!("{}T00:00:00Z", &at(days, 0)[..10])
}

fn cover(kind: &str, id: i64, what: &str) -> Value {
    json!({
        "coverType": kind,
        "url": format!("/MediaCover/{what}{id}/{kind}.jpg?lastWrite=1"),
        "remoteUrl": format!("https://img.example.org/{what}{id}/{kind}.jpg")
    })
}

fn quality(id: i64) -> Value {
    let name = match id {
        3 => "WEBDL-1080p",
        7 => "Bluray-1080p",
        18 => "WEBDL-2160p",
        19 => "Bluray-2160p",
        6 => "FLAC",
        _ => "HDTV-720p",
    };
    json!({ "quality": { "id": id, "name": name, "resolution": 1080 }, "revision": { "version": 1 } })
}

fn languages(id: i64) -> Value {
    match id % 4 {
        0 => json!([{ "id": 1, "name": "English" }, { "id": 2, "name": "French" }]),
        _ => json!([{ "id": 1, "name": "English" }]),
    }
}

fn movie(index: usize) -> Value {
    let (title, year, genre) = MOVIES[index % MOVIES.len()];
    let id = index as i64 + 1;
    let round = index / MOVIES.len();
    let title = match round {
        0 => title.to_owned(),
        round => format!("{title} {}", round + 1),
    };
    let has_file = id % 5 != 0 && year > 0;
    let mut images = vec![cover("poster", id, ""), cover("fanart", id, "")];
    if id % 11 == 4 {
        images.clear();
    }
    json!({
        "id": id,
        "title": title,
        "originalTitle": title,
        "sortTitle": title.to_lowercase().trim_start_matches("the "),
        "year": year,
        "status": if year == 0 { "announced" } else { "released" },
        "overview": PLOT,
        "images": images,
        "monitored": id % 7 != 0,
        "hasFile": has_file,
        "isAvailable": year > 0,
        "minimumAvailability": "released",
        "qualityProfileId": 1 + id % 3,
        "sizeOnDisk": if has_file { 1_500_000_000 * (1 + id % 17) } else { 0 },
        "path": format!("/movies/{title} ({year})"),
        "rootFolderPath": if id % 9 == 0 { "/movies-4k" } else { "/movies" },
        "genres": [genre, if id % 2 == 0 { "Drama" } else { "Adventure" }],
        "tags": if id % 6 == 0 { json!([1]) } else { json!([]) },
        "added": at(-id * 3, 0),
        "runtime": if year == 0 { 0 } else { 92 + id % 70 },
        "certification": if id % 3 == 0 { "PG-13" } else { "R" },
        "studio": "Northern Light Pictures",
        "tmdbId": 1000 + id,
        "imdbId": format!("tt{:07}", id),
        "inCinemas": match id { 1 => day(-2), 2 => day(3), 3 => day(3), _ => format!("{year}-03-01T00:00:00Z") },
        "digitalRelease": match id { 5 => day(0), 10 => day(6), 15 => day(-4), _ => format!("{year}-07-01T00:00:00Z") },
        "ratings": { "imdb": { "value": 7.9, "votes": 120_000 }, "tmdb": { "value": 81.0, "votes": 9000 },
            "rottenTomatoes": { "value": 93.0, "votes": 0 } },
        "collection": if id % 8 == 1 { json!({ "title": "Desert Saga Collection", "tmdbId": 9 }) } else { Value::Null },
        "unknownToThisApp": { "kept": true }
    })
}

fn series(index: usize) -> Value {
    let (title, year, network) = SERIES[index % SERIES.len()];
    let id = index as i64 + 1;
    let round = index / SERIES.len();
    let title = match round {
        0 => title.to_owned(),
        round => format!("{title} {}", round + 1),
    };
    let seasons = 1 + id % 5;
    let total = seasons * 10;
    let have = if id % 3 == 0 { total - 4 } else { total };
    json!({
        "id": id,
        "title": title,
        "sortTitle": title.to_lowercase().trim_start_matches("the "),
        "year": year,
        "status": if id % 4 == 0 { "ended" } else { "continuing" },
        "ended": id % 4 == 0,
        "overview": PLOT,
        "network": network,
        "airTime": "21:00",
        "images": [cover("poster", id, "s"), cover("fanart", id, "s")],
        "seasons": (0..=seasons).map(|season| json!({
            "seasonNumber": season,
            "monitored": season > 0,
            "statistics": { "episodeFileCount": 10, "episodeCount": 10, "totalEpisodeCount": 10 }
        })).collect::<Vec<_>>(),
        "monitored": id % 7 != 0,
        "monitorNewItems": "all",
        "qualityProfileId": 1 + id % 3,
        "seriesType": if id == 8 { "anime" } else { "standard" },
        "seasonFolder": true,
        "path": format!("/tv/{title}"),
        "rootFolderPath": "/tv",
        "genres": ["Drama", if id % 2 == 0 { "Thriller" } else { "Comedy" }],
        "tags": [],
        "added": at(-id * 5, 0),
        "certification": "TV-MA",
        "nextAiring": if id % 4 == 0 { Value::Null } else { at(id % 6, 3).into() },
        "tvdbId": 2000 + id,
        "statistics": {
            "seasonCount": seasons, "episodeFileCount": have, "episodeCount": total,
            "totalEpisodeCount": total + 8, "sizeOnDisk": have * 1_300_000_000_i64
        }
    })
}

fn artist(index: usize) -> Value {
    let id = index as i64 + 1;
    let round = index / ARTISTS.len();
    let name = match round {
        0 => ARTISTS[index].to_owned(),
        round => format!("{} {}", ARTISTS[index % ARTISTS.len()], round + 1),
    };
    let total = 60 + id * 7 % 90;
    json!({
        "id": id,
        "artistName": name,
        "sortName": name.to_lowercase(),
        "foreignArtistId": format!("mb-{id}"),
        "status": "continuing",
        "overview": PLOT,
        "artistType": if id % 3 == 0 { "Person" } else { "Group" },
        "disambiguation": if id == 5 { "Japanese singer" } else { "" },
        "images": [cover("poster", id, "a"), cover("fanart", id, "a")],
        "monitored": id % 6 != 0,
        "monitorNewItems": "all",
        "qualityProfileId": 1 + id % 2,
        "metadataProfileId": 1,
        "path": format!("/music/{name}"),
        "rootFolderPath": "/music",
        "genres": ["Electronic", "Pop"],
        "tags": [],
        "added": at(-id * 9, 0),
        "statistics": { "albumCount": 6, "trackFileCount": total - id % 4 * 9, "trackCount": total,
            "totalTrackCount": total, "sizeOnDisk": total * 32_000_000 }
    })
}

/// The episodes of a season: ten, the last three still to come in the newest season.
fn episodes(series: &Value) -> Vec<Value> {
    let id = series["id"].as_i64().unwrap_or(1);
    let newest = series["seasons"].as_array().map_or(1, Vec::len) as i64 - 1;
    let mut all = Vec::new();
    for season in 0..=newest {
        for number in 1..=if season == 0 { 2 } else { 10 } {
            let age = (newest - season) * 365 + (7 - number) * 7;
            let there = season > 0 && age > 0 && !(id % 3 == 0 && number > 6);
            let episode = id * 10_000 + season * 100 + number;
            all.push(json!({
                "id": episode,
                "seriesId": id,
                "seasonNumber": season,
                "episodeNumber": number,
                "title": match number {
                    8 if season == newest => String::new(),
                    2 => "The One Where the Long Title Does Not Fit on a Single Line of a Phone".to_owned(),
                    _ => format!("Chapter {number}"),
                },
                "airDateUtc": if number == 10 && season == newest { Value::Null } else { at(-age, 2).into() },
                "overview": PLOT,
                "hasFile": there,
                "monitored": season > 0,
                "episodeFileId": if there { episode } else { 0 },
                "episodeFile": if there { file(episode, "Chapter") } else { Value::Null }
            }));
        }
    }
    all
}

fn file(id: i64, name: &str) -> Value {
    json!({
        "id": id,
        "relativePath": format!("{name}.{id}.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv"),
        "size": 2_400_000_000_i64 + id * 1_000_000,
        "dateAdded": at(-12, 0),
        "releaseGroup": "GRP",
        "languages": languages(id),
        "quality": quality(if id % 3 == 0 { 7 } else { 3 }),
        "customFormats": [{ "id": 1, "name": "DDP" }],
        "customFormatScore": 25,
        "qualityCutoffNotMet": id % 4 == 0,
        "mediaInfo": { "videoCodec": "h264", "resolution": "1920x1080", "audioCodec": "EAC3",
            "audioChannels": 5.1, "audioLanguages": "eng/fre", "subtitles": "eng/fre/spa",
            "runTime": "1:52:10", "videoFps": 23.976, "videoDynamicRangeType": "" }
    })
}

fn albums(artist: &Value) -> Vec<Value> {
    let id = artist["id"].as_i64().unwrap_or(1);
    (0..6)
        .map(|index| {
            let album = id * 100 + index;
            let total = if index < 3 { 12 } else { 3 };
            let have = if index == 1 { 4 } else if index == 5 { 0 } else { total };
            json!({
                "id": album,
                "artistId": id,
                "title": (["Homework", "Discovery", "Random Access Memories", "Alive EP", "One More Time", "Next Year"][index as usize]),
                "foreignAlbumId": format!("mb-album-{album}"),
                "albumType": (["Album", "Album", "Album", "EP", "Single", "Album"][index as usize]),
                "secondaryTypes": if index == 3 { json!(["Live"]) } else { json!([]) },
                "releaseDate": if index == 5 { day(12) } else { format!("{}-05-17T00:00:00Z", 2001 + index * 4) },
                "monitored": index != 4,
                "overview": PLOT,
                "duration": 3_720_000,
                "genres": ["Electronic"],
                "images": [cover("cover", album, "album")],
                "artist": artist,
                "statistics": { "trackFileCount": have, "trackCount": total, "totalTrackCount": total, "sizeOnDisk": have * 40_000_000 }
            })
        })
        .collect()
}

fn page(records: Vec<Value>, get: &RawGet) -> Value {
    let number = |name: &str, other: usize| {
        get.query
            .iter()
            .find(|(key, _)| key == name)
            .and_then(|(_, value)| value.parse::<usize>().ok())
            .unwrap_or(other)
    };
    let (page, size) = (number("page", 1).max(1), number("pageSize", 50).max(1));
    json!({
        "page": page,
        "pageSize": size,
        "totalRecords": records.len(),
        "records": records.into_iter().skip((page - 1) * size).take(size).collect::<Vec<_>>()
    })
}

impl Media {
    pub(super) fn new(items: usize) -> Self {
        let few = |most: usize| if items > 1000 { items } else { items.min(most) };
        let movies: Vec<_> = (0..items).map(movie).collect();
        let series: Vec<_> = (0..few(24)).map(series).collect();
        let artists: Vec<_> = (0..few(24)).map(artist).collect();
        let queue = if items == 0 { 0 } else { 6 };
        Self {
            queue: (0..queue).map(queued).collect(),
            blocked: (0..if items == 0 { 0 } else { 4 })
                .map(|index: i64| {
                    json!({
                        "id": index + 1, "movieId": index + 1, "seriesId": index + 1, "artistId": index + 1,
                        "sourceTitle": "Some.Release.2160p.WEB-DL.x265-BAD",
                        "date": at(-index * 2 - 1, 0), "indexer": "Example Tracker", "protocol": "torrent",
                        "quality": quality(18), "message": "Marked as failed by hand"
                    })
                })
                .collect(),
            movies,
            series,
            artists,
            changed: std::collections::HashMap::new(),
            settings: settings::Store::default(),
            items,
        }
    }

    fn library(&mut self, app: AppType) -> &mut Vec<Value> {
        match app {
            AppType::Lidarr => &mut self.artists,
            AppType::Sonarr => &mut self.series,
            _ => &mut self.movies,
        }
    }

    fn find(&self, app: AppType, id: i64) -> Option<&Value> {
        let all = match app {
            AppType::Lidarr => &self.artists,
            AppType::Sonarr => &self.series,
            _ => &self.movies,
        };
        all.iter().find(|item| item["id"] == id)
    }

    /// The same record with what a change by hand says about it.
    fn with_changes(&self, kind: &str, mut records: Vec<Value>) -> Vec<Value> {
        for record in &mut records {
            let id = record["id"].as_i64().unwrap_or(0);
            if let Some(on) = self.changed.get(&(kind.to_owned(), id)) {
                record["monitored"] = (*on).into();
            }
        }
        records
    }

    fn all_episodes(&self) -> Vec<Value> {
        self.series
            .iter()
            .take(24)
            .flat_map(|series| {
                episodes(series).into_iter().map(|mut episode| {
                    episode["series"] = series.clone();
                    episode
                })
            })
            .collect()
    }

    fn all_albums(&self) -> Vec<Value> {
        self.artists.iter().take(24).flat_map(albums).collect()
    }

    /// The names and pictures a list shows beside its own rows.
    fn joined(&self, app: AppType, mut record: Value) -> Value {
        match app {
            AppType::Radarr => {
                let id = record["movieId"].as_i64().unwrap_or(0);
                record["movie"] = self.find(app, id).cloned().unwrap_or_default();
            }
            AppType::Sonarr => {
                let id = record["seriesId"].as_i64().unwrap_or(0);
                let series = self.find(app, id).cloned().unwrap_or_default();
                let episode = episodes(&series).into_iter().nth(4).unwrap_or_default();
                record["episodeId"] = episode["id"].clone();
                record["seasonNumber"] = episode["seasonNumber"].clone();
                record["episode"] = episode;
                record["series"] = series;
            }
            _ => {
                let id = record["artistId"].as_i64().unwrap_or(0);
                let artist = self.find(app, id).cloned().unwrap_or_default();
                record["album"] = albums(&artist).into_iter().nth(1).unwrap_or_default();
                record["albumId"] = record["album"]["id"].clone();
                record["artist"] = artist;
            }
        }
        record
    }

    fn history(&self, app: AppType, only: Option<i64>, count: i64) -> Vec<Value> {
        let kinds: [&str; 5] = match app {
            AppType::Lidarr => [
                "grabbed",
                "trackFileImported",
                "downloadFailed",
                "trackFileRenamed",
                "trackFileDeleted",
            ],
            AppType::Sonarr => [
                "grabbed",
                "downloadFolderImported",
                "downloadFailed",
                "episodeFileRenamed",
                "episodeFileDeleted",
            ],
            _ => [
                "grabbed",
                "downloadFolderImported",
                "downloadFailed",
                "movieFileRenamed",
                "movieFileDeleted",
            ],
        };
        let most = match app {
            AppType::Lidarr => self.artists.len(),
            AppType::Sonarr => self.series.len(),
            _ => self.movies.len(),
        } as i64;
        if most == 0 {
            return Vec::new();
        }
        (0..count)
            .map(|index| {
                let id = only.unwrap_or(1 + index % most);
                self.joined(app, json!({
                    "id": index + 1, "movieId": id, "seriesId": id, "artistId": id,
                    "sourceTitle": format!("Some.Release.{index}.1080p.WEB-DL.DDP5.1.H.264-GRP"),
                    "eventType": (kinds[(index % 5) as usize]),
                    "date": at(-index / 6, -(index % 6) * 3 - 1),
                    "quality": quality(3), "languages": languages(index),
                    "customFormatScore": 25,
                    "data": { "indexer": "Example Tracker", "downloadClientName": "qBittorrent", "releaseGroup": "GRP",
                        "size": "4200000000", "message": if index % 5 == 2 { "The download is incomplete" } else { "" } }
                }))
            })
            .collect()
    }

    pub(super) fn answer(&mut self, app: AppType, get: &RawGet) -> Option<Value> {
        let path = get
            .path
            .strip_prefix("api/v3/")
            .or_else(|| get.path.strip_prefix("api/v1/"))
            .or_else(|| get.path.strip_prefix("api/"))?;
        let query = |name: &str| {
            get.query
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
        };
        let id_of = |name: &str| query(name).and_then(|value| value.parse::<i64>().ok());
        let parts: Vec<&str> = path.split('/').collect();
        let last = parts.last().and_then(|part| part.parse::<i64>().ok());
        if path == "system/status" {
            return Some(settings::status(app));
        }
        let own = match app {
            AppType::Bazarr => super::bazarr::answer(get, self.items),
            AppType::Prowlarr => super::prowlarr::answer(get, self.items),
            _ => None,
        };
        if own.is_some() {
            return own;
        }
        // One record of a list.
        if let (AppType::Prowlarr, Some((list, id))) = (app, get.path.rsplit_once('/'))
            && let Ok(id) = id.parse::<i64>()
        {
            let mut whole = get.clone();
            whole.path = list.to_owned();
            let all = super::prowlarr::answer(&whole, self.items);
            let found = all.as_ref().and_then(Value::as_array);
            if let Some(one) = found.and_then(|all| all.iter().find(|one| one["id"] == id)) {
                return Some(one.clone());
            }
        }
        if !matches!(app, AppType::Radarr | AppType::Sonarr | AppType::Lidarr) {
            return self.settings.answer(app, path, get);
        }
        if let Some(answer) = self.settings.answer(app, path, get) {
            return Some(answer);
        }
        Some(match (parts[0], parts.get(1).copied()) {
            ("movie" | "series" | "artist", None) => {
                let small = |mut item: Value| {
                    // Lists leave out nothing real, so the whole record goes along.
                    item["overview"] = PLOT.into();
                    item
                };
                self.library(app).iter().cloned().map(small).collect()
            }
            ("movie" | "series", Some("lookup")) if parts.get(2) == Some(&"tmdb") => {
                let tmdb = id_of("tmdbId")?;
                let mut found = movie((tmdb % 24) as usize);
                found["id"] = 0.into();
                found["tmdbId"] = tmdb.into();
                found["rootFolderPath"] = "".into();
                found["qualityProfileId"] = 0.into();
                found
            }
            ("movie" | "series", Some("lookup")) => {
                let word = query("term").unwrap_or_default().to_lowercase();
                (0..24)
                    .map(|index| if app == AppType::Radarr { movie(index) } else { series(index) })
                    .filter(|item| {
                        item["title"].as_str().is_some_and(|title| title.to_lowercase().contains(&word))
                    })
                    .map(|mut item| {
                        if item["id"].as_i64().is_some_and(|id| id % 2 == 0) {
                            item["id"] = 0.into();
                            item["rootFolderPath"] = "".into();
                            item["qualityProfileId"] = 0.into();
                        }
                        item["remotePoster"] = item["images"][0]["remoteUrl"].clone();
                        item
                    })
                    .collect()
            }
            ("search", None) => {
                let mut found = artist(12);
                found["id"] = 0.into();
                let mut album = albums(&found)[0].clone();
                album["id"] = 0.into();
                json!([
                    { "foreignId": "a", "artist": self.artists.first() },
                    { "foreignId": "b", "artist": found },
                    { "foreignId": "c", "album": album }
                ])
            }
            ("movie" | "series" | "artist", Some(_)) => self.find(app, last?)?.clone(),
            ("moviefile", None) => {
                let id = id_of("movieId")?;
                let movie = self.find(app, id)?;
                match movie["hasFile"] == true {
                    true => json!([file(id, "Movie")]),
                    false => json!([]),
                }
            }
            ("extrafile", None) => json!([
                { "id": 1, "relativePath": "Movie.1.en.srt", "type": "subtitle" },
                { "id": 2, "relativePath": "movie.nfo", "type": "metadata" }
            ]),
            ("credit", None) => (0..14)
                .map(|index: i64| {
                    json!({
                        "id": index, "order": index,
                        "personName": (["Ada Kowalski", "Bruno Lindqvist-Montgomery", "Chidi Okafor", "Dana Reyes"][(index % 4) as usize]),
                        "character": if index < 9 { "The Stranger" } else { "" },
                        "job": if index < 9 { "" } else { "Director" },
                        "type": if index < 9 { "cast" } else { "crew" },
                        "images": if index % 3 == 1 { json!([]) } else { json!([cover("headshot", index, "p")]) }
                    })
                })
                .collect(),
            ("episode", None) => {
                let id = id_of("seriesId")?;
                self.with_changes("episode", episodes(self.find(app, id)?)).into()
            }
            ("album", None) => {
                let id = id_of("artistId")?;
                self.with_changes("album", albums(self.find(app, id)?)).into()
            }
            ("album", Some(_)) => {
                let id = last?;
                let found = albums(self.find(app, id / 100)?);
                self.with_changes("album", found).into_iter().find(|album| album["id"] == id)?
            }
            ("track", None) => {
                let album = id_of("albumId")?;
                (1..=12)
                    .map(|number: i64| {
                        let there = album % 100 != 1 || number < 5;
                        json!({
                            "id": album * 100 + number, "albumId": album, "trackNumber": number.to_string(),
                            "absoluteTrackNumber": number, "mediumNumber": 1, "title": format!("Track {number}"),
                            "duration": 180_000 + number * 7000, "hasFile": there,
                            "trackFileId": if there { album * 100 + number } else { 0 }
                        })
                    })
                    .collect()
            }
            ("trackfile", None) => {
                let album = id_of("albumId").unwrap_or(100);
                (1..=12)
                    .map(|number: i64| {
                        json!({
                            "id": album * 100 + number, "path": format!("/music/x/{number:02} - Track.flac"),
                            "size": 34_000_000, "quality": quality(6), "dateAdded": at(-30, 0),
                            "mediaInfo": { "audioCodec": "FLAC", "audioChannels": 2.0, "audioBitRate": "980 kbps", "audioSampleRate": "44.1kHz" }
                        })
                    })
                    .collect()
            }
            ("history", None) => {
                let mut all = self.history(app, None, 130);
                if let Some(kind) = id_of("eventType") {
                    let place = match kind { 1 => 0, 3 => 1, 4 => 2, 6 | 8 => 3, _ => 4 };
                    all.retain(|item| (item["id"].as_i64().unwrap_or(0) - 1) % 5 == place);
                }
                page(all, get)
            }
            ("history", Some(_)) => {
                let id = id_of("movieId").or(id_of("seriesId")).or(id_of("artistId"))?;
                self.history(app, Some(id), 7).into()
            }
            ("blocklist", None) => {
                let all = self.blocked.iter().map(|item| self.joined(app, item.clone())).collect();
                page(all, get)
            }
            ("queue", None) => {
                let all = self.queue.iter().map(|item| self.joined(app, item.clone())).collect();
                page(all, get)
            }
            ("queue", Some("status")) => json!({ "totalCount": self.queue.len(), "count": self.queue.len() }),
            ("queue", Some(_)) => json!([]),
            ("wanted", Some(kind)) => {
                let cutoff = kind == "cutoff";
                let all: Vec<Value> = match app {
                    AppType::Radarr => self
                        .movies
                        .iter()
                        .filter(|movie| (movie["hasFile"] == true) == cutoff && movie["monitored"] == true)
                        .take(if cutoff { 5 } else { 500 })
                        .cloned()
                        .collect(),
                    AppType::Sonarr => {
                        let all = self.with_changes("episode", self.all_episodes());
                        all.into_iter()
                            .filter(|episode| {
                                (episode["hasFile"] == true) == cutoff
                                    && episode["monitored"] == true
                                    && episode["airDateUtc"].as_str().is_some_and(|time| *time < *at(0, 0))
                            })
                            .take(if cutoff { 5 } else { 500 })
                            .collect()
                    }
                    _ => {
                        let all = self.with_changes("album", self.all_albums());
                        all.into_iter()
                            .filter(|album| {
                                album["monitored"] == true
                                    && (album["statistics"]["trackFileCount"] == album["statistics"]["trackCount"]) == cutoff
                            })
                            .take(if cutoff { 5 } else { 500 })
                            .collect()
                    }
                };
                page(all, get)
            }
            ("calendar", None) => {
                let (start, end) = (query("start")?.to_owned(), query("end")?.to_owned());
                let within = |value: &Value| {
                    value.as_str().is_some_and(|time| *time >= *start && *time <= *end)
                };
                match app {
                    AppType::Radarr => self
                        .movies
                        .iter()
                        .filter(|movie| within(&movie["inCinemas"]) || within(&movie["digitalRelease"]))
                        .cloned()
                        .collect(),
                    AppType::Sonarr => self
                        .all_episodes()
                        .into_iter()
                        .filter(|episode| within(&episode["airDateUtc"]))
                        .collect(),
                    _ => self
                        .all_albums()
                        .into_iter()
                        .filter(|album| within(&album["releaseDate"]))
                        .collect(),
                }
            }
            ("release", None) => (0..14).map(release).collect(),
            ("rename", None) => (1..4)
                .map(|index: i64| {
                    json!({
                        "movieFileId": index, "episodeFileId": index, "trackFileId": index,
                        "existingPath": format!("Season 01/show.s01e0{index}.1080p.web.h264-grp.mkv"),
                        "newPath": format!("Season 01/Show - S01E0{index} - Chapter {index} [WEBDL-1080p].mkv")
                    })
                })
                .collect(),
            ("retag", None) => json!([{ "trackFileId": 1, "path": "/music/x/01 - Track.flac",
                "changes": [{ "field": "Title", "oldValue": "track one", "newValue": "Track 1" },
                    { "field": "Year", "oldValue": "", "newValue": "2001" }] }]),
            ("manualimport", None) => self.candidates(app),
            ("filesystem", None) => {
                let path = query("path").unwrap_or_default().trim_end_matches('/').to_owned();
                json!({
                    "parent": path.rsplit_once('/').map_or("", |(parent, _)| if parent.is_empty() { "/" } else { parent }),
                    "directories": (["downloads", "movies", "music", "tv"].map(|name| json!({
                        "name": name, "path": format!("{path}/{name}"), "type": "folder"
                    }))),
                    "files": []
                })
            }
            ("collection", None) => (1..=7)
                .map(|id: i64| {
                    let films: Vec<_> = (0..4)
                        .map(|index| {
                            let mut film = movie(((id * 4 + index) % 30) as usize);
                            film["id"] = Value::Null;
                            film
                        })
                        .collect();
                    json!({
                        "id": id, "tmdbId": id, "monitored": id % 2 == 0, "missingMovies": id % 3,
                        "title": (["Desert Saga Collection", "Night City Collection", "Bear Family Collection"][(id % 3) as usize]),
                        "overview": PLOT, "images": [cover("poster", id, "c")], "movies": films,
                        "qualityProfileId": 1, "rootFolderPath": "/movies", "minimumAvailability": "released", "tags": []
                    })
                })
                .collect(),
            ("importlist", Some("movie")) => (30..54)
                .map(|index: usize| {
                    let mut film = movie(index);
                    film["id"] = Value::Null;
                    film["isTrending"] = index.is_multiple_of(3).into();
                    film["isPopular"] = (index % 3 == 1).into();
                    film["isRecommendation"] = (index % 3 == 2).into();
                    film["popularity"] = (100 - index).into();
                    film["remotePoster"] = film["images"][0]["remoteUrl"].clone();
                    film
                })
                .collect(),
            _ => return None,
        })
    }

    fn candidates(&self, app: AppType) -> Value {
        if self.movies.is_empty() {
            return json!([]);
        }
        (1..=4)
            .map(|index: i64| {
                let known = index < 3;
                let mut row = json!({
                    "id": index, "path": format!("/downloads/file{index}.mkv"),
                    "relativePath": format!("Some.File.{index}.1080p.WEB-DL.H264-GRP.mkv"),
                    "name": "Some.File", "size": 1_900_000_000_i64 * index,
                    "quality": quality(3), "languages": languages(index), "releaseGroup": "GRP",
                    "rejections": if known { json!([]) } else { json!([{ "reason": "Unknown title", "type": "permanent" }]) }
                });
                if known {
                    match app {
                        AppType::Radarr => row["movie"] = self.movies.first().cloned().unwrap_or_default(),
                        AppType::Sonarr => {
                            let series = self.series.first().cloned().unwrap_or_default();
                            row["episodes"] = json!([episodes(&series)[index as usize + 2]]);
                            row["seasonNumber"] = 1.into();
                            row["series"] = series;
                        }
                        _ => {
                            let artist = self.artists.first().cloned().unwrap_or_default();
                            row["album"] = albums(&artist)[0].clone();
                            row["tracks"] = json!([{ "id": 1, "title": "Track 1" }]);
                            row["artist"] = artist;
                        }
                    }
                }
                row
            })
            .collect()
    }

    /// Does what a change asks for, as far as a page would show it.
    pub(super) fn change(&mut self, app: AppType, write: &RawWrite) -> Value {
        let path = write
            .path
            .strip_prefix("api/v3/")
            .or_else(|| write.path.strip_prefix("api/v1/"))
            .unwrap_or(&write.path);
        let body: Value = write
            .body
            .as_deref()
            .and_then(|body| serde_json::from_str(body).ok())
            .unwrap_or_default();
        if let Some(answer) = self.settings.change(app, path, write.method, &body) {
            return answer;
        }
        let ids = |name: &str| -> Vec<i64> {
            body[name]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_i64)
                .collect()
        };
        let chosen: Vec<i64> = ["movieIds", "seriesIds", "artistIds"]
            .iter()
            .flat_map(|name| ids(name))
            .collect();
        let parts: Vec<&str> = path.split('/').collect();
        let last = parts.last().and_then(|part| part.parse::<i64>().ok());
        match (parts[0], parts.get(1).copied(), write.method) {
            ("movie" | "series" | "artist", Some("editor"), Method::Delete) => {
                self.library(app)
                    .retain(|item| !chosen.contains(&item["id"].as_i64().unwrap_or(0)));
            }
            ("movie" | "series" | "artist", Some("editor"), _) => {
                for item in self.library(app) {
                    if chosen.contains(&item["id"].as_i64().unwrap_or(0)) {
                        for name in [
                            "monitored",
                            "qualityProfileId",
                            "minimumAvailability",
                            "rootFolderPath",
                        ] {
                            if !body[name].is_null() {
                                item[name] = body[name].clone();
                            }
                        }
                    }
                }
            }
            ("movie" | "series" | "artist", Some(_), Method::Put) => {
                for item in self.library(app) {
                    if item["id"].as_i64() == last {
                        *item = body.clone();
                    }
                }
                return body;
            }
            ("movie" | "series" | "artist", None, Method::Post) => {
                let mut item = body;
                item["id"] = (self.library(app).len() as i64 + 1).into();
                self.library(app).push(item.clone());
                return item;
            }
            ("episode" | "album", Some("monitor"), _) => {
                let on = body["monitored"].as_bool().unwrap_or(false);
                for id in ids("episodeIds").into_iter().chain(ids("albumIds")) {
                    self.changed.insert((parts[0].to_owned(), id), on);
                }
            }
            ("queue", _, Method::Delete) => {
                let gone: Vec<i64> = last.into_iter().chain(ids("ids")).collect();
                self.queue
                    .retain(|item| !gone.contains(&item["id"].as_i64().unwrap_or(0)));
            }
            ("blocklist", _, Method::Delete) => {
                let gone = ids("ids");
                self.blocked
                    .retain(|item| !gone.contains(&item["id"].as_i64().unwrap_or(0)));
            }
            _ => {}
        }
        Value::Null
    }
}

fn queued(index: i64) -> Value {
    let (status, tracked, state) = [
        ("downloading", "ok", "downloading"),
        ("downloading", "ok", "downloading"),
        ("completed", "warning", "importPending"),
        ("paused", "ok", "downloading"),
        ("queued", "ok", "downloading"),
        ("failed", "error", "failed"),
    ][index as usize % 6];
    let size = 4_600_000_000_i64 * (index + 1);
    json!({
        "id": index + 1,
        "movieId": index + 1, "seriesId": index + 1, "artistId": index + 1,
        "title": format!("Some.Release.{index}.2024.1080p.WEB-DL.DDP5.1.H.264-GRP"),
        "size": size,
        "sizeleft": match index { 0 => size / 3, 1 => size - 1, 2 | 5 => 0, _ => size },
        "timeleft": if index == 0 { "00:12:30" } else { "1.02:03:04" },
        "status": status,
        "trackedDownloadStatus": tracked,
        "trackedDownloadState": state,
        "statusMessages": if index == 2 { json!([{ "title": "File", "messages": ["No files found are eligible for import in /downloads/some.release"] }]) } else { json!([]) },
        "errorMessage": if index == 5 { "The download is stalled with no connections" } else { "" },
        "downloadId": format!("ABC{index}"), "protocol": if index % 2 == 0 { "torrent" } else { "usenet" },
        "downloadClient": if index % 2 == 0 { "qBittorrent" } else { "SABnzbd" },
        "indexer": "Example Tracker", "outputPath": "/downloads/some.release", "added": at(0, -index),
        "quality": quality(if index % 2 == 0 { 3 } else { 18 }), "languages": languages(index),
        "customFormatScore": index * 10
    })
}

fn release(index: i64) -> Value {
    let rejected = index % 4 == 3;
    let usenet = index % 3 == 1;
    json!({
        "guid": format!("guid-{index}"),
        "title": format!("Some.Movie.2024.{}.WEB-DL.DDP5.1.Atmos.H.265-GROUP{index}", if index % 2 == 0 { "2160p" } else { "1080p" }),
        "quality": quality(if index % 2 == 0 { 18 } else { 3 }),
        "customFormatScore": 100 - index * 15,
        "ageMinutes": (90.0 + (index * index * 400) as f64),
        "size": 14_000_000_000_i64 - index * 700_000_000,
        "indexerId": 1 + index % 2, "indexer": if usenet { "Example Usenet" } else { "Example Tracker" },
        "languages": languages(index), "rejected": rejected, "approved": !rejected,
        "rejections": if rejected { json!(["Quality HDTV-720p is not wanted in the profile", "Not enough seeders"]) } else { json!([]) },
        "seeders": if usenet { Value::Null } else { (120 - index * 9).max(0).into() },
        "leechers": if usenet { Value::Null } else { 4.into() },
        "protocol": if usenet { "usenet" } else { "torrent" }, "infoUrl": "https://tracker.example.org/1"
    })
}
