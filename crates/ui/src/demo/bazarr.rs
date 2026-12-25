//! What the demo's Bazarr answers.

use model::RawGet;
use serde_json::{Value, json};

const TITLES: [&str; 12] = [
    "The Expanse",
    "Severance",
    "Andor",
    "A Series of Unfortunate Events",
    "Dark",
    "The Bear",
    "Élite",
    "For All Mankind",
    "Slow Horses",
    "Silo",
    "Shōgun",
    "Fallout",
];

fn provider(index: usize) -> &'static str {
    ["opensubtitlescom", "subdl", "podnapisi"][index % 3]
}

fn language(code: &str, name: &str, hi: bool, forced: bool) -> Value {
    json!({"code2": code, "code3": code, "name": name, "hi": hi, "forced": forced})
}

fn subtitle(code: &str, name: &str, hi: bool, path: &str) -> Value {
    json!({"code2": code, "name": name, "hi": hi, "forced": false, "path": path, "file_size": 48213})
}

fn title(index: usize) -> String {
    let name = TITLES[index % TITLES.len()];
    match index / TITLES.len() {
        0 => name.to_owned(),
        round => format!("{name} {}", round + 1),
    }
}

fn series(index: usize) -> Value {
    let files = 8 + index as i64 % 30;
    json!({
        "sonarrSeriesId": index + 1, "title": title(index), "year": format!("{}", 2012 + index % 13),
        "poster": format!("/images/series/{}.jpg", index + 1), "monitored": !index.is_multiple_of(5),
        "profileId": if index % 7 == 6 { 0 } else { 1 + index % 2 },
        "audio_language": [language("en", "English", false, false)],
        "tags": if index.is_multiple_of(4) { json!(["anime"]) } else { json!([]) },
        "episodeFileCount": if index % 11 == 10 { 0 } else { files },
        "episodeMissingCount": if index.is_multiple_of(3) { files / 4 } else { 0 },
    })
}

fn movie(index: usize) -> Value {
    let missing = match index % 3 {
        0 => json!([
            language("fr", "French", false, false),
            language("en", "English", true, false)
        ]),
        _ => json!([]),
    };
    json!({
        "radarrId": index + 1, "title": format!("{} movie", title(index)), "year": format!("{}", 1998 + index % 26),
        "poster": format!("/images/movies/{}.jpg", index + 1), "monitored": true,
        "profileId": 1 + index % 2, "path": format!("/movies/{}/file.mkv", title(index)),
        "sceneName": "Movie.2021.1080p.BluRay.x264-GROUP", "tags": [],
        "audio_language": [language("en", "English", false, false)],
        "subtitles": [
            subtitle("en", "English", false, "/movies/file.en.srt"),
            {"code2": "es", "name": "Spanish", "path": null, "forced": false, "hi": false},
        ],
        "missing_subtitles": missing,
    })
}

fn episode(series: i64, index: usize) -> Value {
    let (season, number) = (1 + index / 10, 1 + index % 10);
    json!({
        "sonarrSeriesId": series, "sonarrEpisodeId": series * 1000 + index as i64,
        "season": season, "episode": number, "title": format!("Chapter {}", index + 1), "monitored": true,
        "path": format!("/tv/show/S{season:02}E{number:02}.mkv"), "sceneName": "",
        "audio_language": [language("en", "English", false, false)],
        "subtitles": if index.is_multiple_of(4) { json!([]) } else {
            json!([subtitle("en", "English", index % 5 == 1, &format!("/tv/show/S{season:02}E{number:02}.en.srt"))])
        },
        "missing_subtitles": if index.is_multiple_of(4) {
            json!([language("en", "English", false, false), language("fr", "French", false, true)])
        } else { json!([]) },
    })
}

fn event(index: usize, movies: bool) -> Value {
    let mut event = json!({
        "action": index % 7, "language": language("en", "English", index.is_multiple_of(4), false),
        "provider": provider(index), "score": "96.67%",
        "subs_id": format!("{index}"), "subtitles_path": "/tv/show/a.en.srt",
        "timestamp": format!("{index} hours ago"), "description": format!("event {index}"),
        "parsed_timestamp": "2026-12-01T10:00:00", "blacklisted": index % 9 == 8,
    });
    if let Some(fields) = event.as_object_mut() {
        if movies {
            fields.insert("title".into(), json!(format!("{} movie", title(index))));
            fields.insert("radarrId".into(), json!(index + 1));
        } else {
            fields.insert("seriesTitle".into(), json!(title(index)));
            fields.insert(
                "episode_number".into(),
                json!(format!("2x{:02}", index % 10 + 1)),
            );
            fields.insert("episodeTitle".into(), json!(format!("Chapter {index}")));
            fields.insert("sonarrSeriesId".into(), json!(index + 1));
            fields.insert("sonarrEpisodeId".into(), json!((index + 1) * 1000));
        }
    }
    event
}

/// `count` records from `start` to `length` of the question, as Bazarr sends a part of a list.
fn part(get: &RawGet, count: usize, make: impl Fn(usize) -> Value) -> Value {
    let number = |name| query(get, name).and_then(|value| usize::try_from(value).ok());
    let (start, length) = (
        number("start").unwrap_or(0),
        number("length").unwrap_or(count),
    );
    let rows: Vec<Value> = (start..count.min(start + length)).map(make).collect();
    json!({"data": rows, "total": count})
}

fn query(get: &RawGet, name: &str) -> Option<i64> {
    let (_, value) = get.query.iter().find(|(key, _)| key == name)?;
    value.parse().ok()
}

pub(super) fn answer(get: &RawGet, items: usize) -> Option<Value> {
    let some = items.min(12);
    let all = |count: usize, make: &dyn Fn(usize) -> Value| json!({"data": (0..count).map(make).collect::<Vec<_>>()});
    Some(match get.path.strip_prefix("api/")? {
        "series" => match query(get, "seriesid[]") {
            Some(id) => json!({"data": [series(id.max(1) as usize - 1)]}),
            None => all(items, &series),
        },
        "movies" => match query(get, "radarrid[]") {
            Some(id) => json!({"data": [movie(id.max(1) as usize - 1)]}),
            None => all(items, &movie),
        },
        "episodes" => {
            let id = query(get, "seriesid[]").unwrap_or(1);
            all(items.min(28), &|index| episode(id, index))
        }
        "episodes/wanted" | "movies/wanted" => {
            let movies = get.path.contains("movies");
            part(get, items * 2, |index| {
                let mut wanted = event(index, movies);
                if let Some(fields) = wanted.as_object_mut() {
                    fields.insert(
                        "missing_subtitles".into(),
                        json!([
                            language("en", "English", false, false),
                            language("fr", "French", index.is_multiple_of(2), false)
                        ]),
                    );
                }
                wanted
            })
        }
        "episodes/history" => part(get, items * 3, |index| event(index, false)),
        "movies/history" => part(get, items, |index| event(index, true)),
        "episodes/blacklist" => all(some.min(4), &|index| event(index, false)),
        "movies/blacklist" => all(0, &|index| event(index, true)),
        "providers/episodes" | "providers/movies" => all(some, &|index| {
            json!({
                "provider": provider(index), "language": "en",
                "hearing_impaired": if index % 4 == 1 { "True" } else { "False" }, "forced": "False",
                "score": 98 - index * 7, "release_info": [format!("Show.S01E0{index}.1080p.WEB.H264-GROUP")],
                "uploader": "someone", "subtitle": format!("s{index}"), "original_format": "False",
            })
        }),
        "subtitles/contents" => json!({"data": (1..40).map(|index| {
            json!({"index": index, "content": format!("Line {index} of the subtitle.")})
        }).collect::<Vec<_>>()}),
        "system/languages" => json!([
            {"name": "English", "code2": "en", "code3": "eng", "enabled": true},
            {"name": "French", "code2": "fr", "code3": "fra", "enabled": true},
            {"name": "German", "code2": "de", "code3": "deu", "enabled": false},
            {"name": "Japanese", "code2": "ja", "code3": "jpn", "enabled": false},
        ]),
        "system/languages/profiles" => json!([
            {"profileId": 1, "name": "English and French", "cutoff": 2, "items": [
                {"id": 1, "language": "en", "hi": "False", "forced": "False", "audio_exclude": "False"},
                {"id": 2, "language": "fr", "hi": "False", "forced": "True", "audio_exclude": "False"},
            ], "mustContain": [], "mustNotContain": ["CAM"]},
            {"profileId": 2, "name": "English", "cutoff": null, "items": [
                {"id": 1, "language": "en", "hi": "True", "forced": "False", "audio_exclude": "False"},
            ], "mustContain": [], "mustNotContain": []},
        ]),
        "providers" => json!({"data": [
            {"name": "opensubtitlescom", "status": "Good", "retry": "-"},
            {"name": "subdl", "status": "Throttled: too many requests", "retry": "in 2 hours"},
            {"name": "podnapisi", "status": "Good", "retry": "-"},
        ]}),
        "system/tasks" => json!({"data": [
            {"job_id": "update_series", "name": "Sync with Sonarr", "interval": "every hour", "next_run_in": "in 24 minutes", "job_running": false},
            {"job_id": "wanted", "name": "Search for wanted series subtitles", "interval": "every 6 hours", "next_run_in": "in 3 hours", "job_running": true},
            {"job_id": "backup", "name": "Backup database and configuration file", "interval": "every week", "next_run_in": "in 4 days", "job_running": false},
        ]}),
        "system/jobs" => json!({"data": [
            {"job_id": 1, "job_name": "Searching missing subtitles", "status": "running", "is_progress": true, "progress_value": 34, "progress_max": 80, "progress_message": "Severance 2x04", "is_cancellable": true},
            {"job_id": 2, "job_name": "Synchronizing Andor", "status": "pending"},
            {"job_id": 3, "job_name": "Downloading for Silo", "status": "failed", "last_run_time": "2026-12-20T10:00:00"},
            {"job_id": 4, "job_name": "Update series", "status": "completed", "last_run_time": "2026-12-20T09:00:00"},
        ]}),
        "system/backups" => json!({"data": [
            {"filename": "bazarr_backup_v1.5.1_2026.12.20_03.00.00.zip", "type": "backup", "size": "14.2 MB", "date": "Dec 20 2026"},
            {"filename": "bazarr_backup_v1.5.1_2026.12.13_03.00.00.zip", "type": "backup", "size": "14.1 MB", "date": "Dec 13 2026"},
        ]}),
        "system/logs" => json!({"data": [
            {"timestamp": "2026-12-20T10:00:00", "type": "ERROR", "message": "BAZARR cannot reach the provider subdl", "exception": "Traceback (most recent call last):\n  File \"get.py\", line 12"},
            {"timestamp": "2026-12-20T09:00:00", "type": "INFO", "message": "BAZARR finished searching for missing series subtitles"},
            {"timestamp": "2026-12-20T08:00:00", "type": "WARNING", "message": "Throttling subdl for 2 hours"},
        ]}),
        "system/health" => {
            json!({"data": [{"object": "/tv/Dark", "issue": "This Sonarr root directory does not exist."}]})
        }
        "system/announcements" => {
            json!({"data": [{"text": "Version 1.5.2 is out", "link": "https://example.com", "hash": "a", "dismissible": true, "timestamp": 1_766_000_000}]})
        }
        "system/status" => {
            json!({"data": {"bazarr_version": "1.5.1", "sonarr_version": "4.0.16.2944", "radarr_version": "6.1.2.10347", "operating_system": "Linux-6.12", "python_version": "3.12.9", "database_engine": "Sqlite 3.45", "start_time": 1_766_000_000.5}})
        }
        "badges" => {
            json!({"episodes": 12, "movies": 3, "providers": 1, "status": 1, "sonarr_signalr": "LIVE", "radarr_signalr": "LIVE", "announcements": 1})
        }
        _ => return None,
    })
}
