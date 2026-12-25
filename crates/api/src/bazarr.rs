//! Bazarr: subtitles of the series in Sonarr and the movies in Radarr.
//!
//! Its interface describes no types, so these come from the answers of a live server. Changes
//! carry everything in the query, and truth values are the words `True` and `False`.

use std::time::Duration;

use model::{Method, Upload};

use crate::prelude::*;

record! {
    SubtitleLanguage {
        name: String,
        code2: String,
        code3: String,
        enabled: bool,
        forced: bool,
        /// For the hearing impaired.
        hi: bool,
    }
    /// A subtitle file, or a track inside the video when `path` is empty.
    Subtitle {
        id: i64,
        name: String,
        code2: String,
        code3: String,
        path: String,
        forced: bool,
        hi: bool,
        file_size("file_size"): i64,
        embedded_track_id("embedded_track_id"): Option<i64>,
    }
    SubtitledSeries {
        sonarr_series_id: i64,
        title: String,
        path: String,
        year: String,
        poster: String,
        fanart: String,
        overview: String,
        imdb_id: String,
        tvdb_id: i64,
        monitored: bool,
        ended: bool,
        last_aired: When,
        series_type: String,
        audio_language("audio_language"): Vec<SubtitleLanguage>,
        alternative_titles: Vec<String>,
        tags: Vec<String>,
        /// The language profile, or 0 when none is set and nothing is looked for.
        profile_id: i64,
        episode_file_count: i64,
        episode_missing_count: i64,
    }
    SubtitledEpisode {
        sonarr_series_id: i64,
        sonarr_episode_id: i64,
        season: i64,
        episode: i64,
        title: String,
        path: String,
        monitored: bool,
        scene_name: String,
        audio_language("audio_language"): Vec<SubtitleLanguage>,
        subtitles: Vec<Subtitle>,
        missing_subtitles("missing_subtitles"): Vec<SubtitleLanguage>,
    }
    SubtitledMovie {
        radarr_id: i64,
        title: String,
        path: String,
        year: String,
        poster: String,
        fanart: String,
        overview: String,
        imdb_id: String,
        monitored: bool,
        scene_name: String,
        audio_language("audio_language"): Vec<SubtitleLanguage>,
        alternative_titles: Vec<String>,
        subtitles: Vec<Subtitle>,
        missing_subtitles("missing_subtitles"): Vec<SubtitleLanguage>,
        tags: Vec<String>,
        profile_id: i64,
    }
    WantedSubtitle {
        series_title: String,
        /// Such as `2x05`.
        episode_number("episode_number"): String,
        episode_title: String,
        /// The movie's title.
        title: String,
        missing_subtitles("missing_subtitles"): Vec<SubtitleLanguage>,
        sonarr_series_id: i64,
        sonarr_episode_id: i64,
        radarr_id: i64,
        scene_name: String,
        series_type: String,
        tags: Vec<String>,
    }
    /// A row of the history or the blacklist.
    SubtitleEvent {
        /// 0 deleted, 1 downloaded, 2 manually downloaded, 3 upgraded, 4 uploaded, 5 synced,
        /// 6 translated.
        action: Option<i64>,
        series_title: String,
        episode_number("episode_number"): String,
        episode_title: String,
        title: String,
        description: String,
        /// Such as `3 days ago`.
        timestamp: String,
        parsed_timestamp("parsed_timestamp"): When,
        language: Option<SubtitleLanguage>,
        provider: String,
        /// Such as `96.67%`.
        score: String,
        subs_id("subs_id"): String,
        subtitles_path("subtitles_path"): String,
        sonarr_series_id: i64,
        sonarr_episode_id: i64,
        radarr_id: i64,
        monitored: bool,
        upgradable: bool,
        blacklisted: bool,
        matches: Vec<String>,
        dont_matches("dont_matches"): Vec<String>,
    }
    /// A result of a manual search.
    SubtitleResult {
        provider: String,
        /// An opaque text that [`download_for_episode`] sends back.
        subtitle: String,
        language: String,
        hearing_impaired("hearing_impaired"): String,
        forced: String,
        original_format("original_format"): String,
        score: f64,
        orig_score("orig_score"): f64,
        score_without_hash("score_without_hash"): f64,
        release_info("release_info"): Vec<String>,
        uploader: String,
        url: String,
        matches: Vec<String>,
        dont_matches("dont_matches"): Vec<String>,
    }
    LanguageProfileRule {
        id: i64,
        language: String,
        audio_exclude("audio_exclude"): bool,
        hi: String,
        forced: String,
    }
    SubtitleProfile {
        profile_id: i64,
        name: String,
        cutoff: Option<i64>,
        items: Vec<LanguageProfileRule>,
        must_contain: Vec<String>,
        must_not_contain: Vec<String>,
        original_format: bool,
        tag: String,
    }
    /// The counters beside the menu entries.
    Badges {
        episodes: i64,
        movies: i64,
        providers: i64,
        /// Health issues.
        status: i64,
        sonarr_signalr("sonarr_signalr"): String,
        radarr_signalr("radarr_signalr"): String,
        announcements: i64,
    }
    SubtitleProvider {
        name: String,
        status: String,
        retry: String,
    }
    SubtitleTask {
        job_id("job_id"): String,
        name: String,
        interval: String,
        next_run_in("next_run_in"): String,
        next_run_time("next_run_time"): String,
        job_running("job_running"): bool,
    }
    SubtitleJob {
        job_id("job_id"): i64,
        job_name("job_name"): String,
        /// `pending`, `running`, `failed` or `completed`.
        status: String,
        last_run_time("last_run_time"): When,
        is_cancellable("is_cancellable"): bool,
        is_progress("is_progress"): bool,
        progress_value("progress_value"): i64,
        progress_max("progress_max"): i64,
        progress_message("progress_message"): String,
    }
    SubtitleBackup {
        filename: String,
        /// `series`-like word such as `backup`.
        kind("type"): String,
        size: String,
        date: String,
    }
    SubtitleLogEntry {
        timestamp: When,
        kind("type"): String,
        message: String,
        exception: String,
    }
    SubtitleHealth {
        object: String,
        issue: String,
    }
    Announcement {
        text: String,
        link: String,
        hash: String,
        dismissible: bool,
        timestamp: When,
    }
    BazarrRelease {
        name: String,
        date: String,
        body: Vec<String>,
        prerelease: bool,
        current: bool,
    }
    BazarrFile {
        name: String,
        path: String,
        children: bool,
    }
    /// A series, or a movie when `radarr_id` is set.
    SubtitleSearchHit {
        title: String,
        year: String,
        poster: String,
        sonarr_series_id: i64,
        radarr_id: i64,
    }
    TagName {
        tag: String,
    }
    HistoryDay {
        date: When,
        count: i64,
    }
    HistoryStats {
        series: Vec<HistoryDay>,
        movies: Vec<HistoryDay>,
    }
    /// The answer wraps the object, and its values are of all types.
    BazarrStatus {
        data: BTreeMap<String, Value>,
    }
}

/// Which subtitle a change is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubtitleChoice {
    /// Two letters, such as `en`.
    pub language: String,
    pub forced: bool,
    pub hi: bool,
}

/// What a subtitle belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Video {
    Episode { series: i64, episode: i64 },
    Movie(i64),
}

const SUBTITLES: &[&str] = &["episodes", "movies", "series", "badges"];

fn word(value: bool) -> &'static str {
    if value { "True" } else { "False" }
}

impl Video {
    fn group(self) -> &'static str {
        match self {
            Self::Episode { .. } => "episodes",
            Self::Movie(_) => "movies",
        }
    }

    fn name<T>(self, write: Write<T>) -> Write<T> {
        match self {
            Self::Episode { series, episode } => {
                write.query("seriesid", series).query("episodeid", episode)
            }
            Self::Movie(id) => write.query("radarrid", id),
        }
    }
}

fn chosen(write: Write, video: Video, choice: &SubtitleChoice) -> Write {
    video
        .name(write)
        .query("language", &choice.language)
        .query("forced", word(choice.forced))
        .query("hi", word(choice.hi))
}

pub fn badges(arr: &Arr) -> Get<Badges> {
    arr.get("badges", ttl::SETTINGS)
}

pub fn all_series(arr: &Arr) -> Get<List<SubtitledSeries>> {
    arr.get("series", ttl::LIBRARY)
}

pub fn series(arr: &Arr, id: i64) -> Get<List<SubtitledSeries>> {
    arr.get("series", ttl::LIBRARY).query("seriesid[]", id)
}

pub fn episodes(arr: &Arr, series: i64) -> Get<List<SubtitledEpisode>> {
    arr.get("episodes", ttl::LIBRARY)
        .query("seriesid[]", series)
}

pub fn movies(arr: &Arr) -> Get<List<SubtitledMovie>> {
    arr.get("movies", ttl::LIBRARY)
}

pub fn movie(arr: &Arr, id: i64) -> Get<List<SubtitledMovie>> {
    arr.get("movies", ttl::LIBRARY).query("radarrid[]", id)
}

fn set_profile(arr: &Arr, path: &str, name: &str, ids: &[i64], profile: Option<i64>) -> Write {
    let what = format!("Set the language profile of {} {path}", ids.len());
    // The server pairs the two lists, so there is one profile for each id.
    ids.iter().fold(
        arr.write(Method::Post, path, what, SUBTITLES),
        |write, id| {
            let profile = profile.map_or_else(|| "none".to_owned(), |id| id.to_string());
            write.query(name, id).query("profileid", profile)
        },
    )
}

pub fn set_series_profile(arr: &Arr, ids: &[i64], profile: Option<i64>) -> Write {
    set_profile(arr, "series", "seriesid", ids, profile)
}

pub fn set_movie_profile(arr: &Arr, ids: &[i64], profile: Option<i64>) -> Write {
    set_profile(arr, "movies", "radarrid", ids, profile)
}

/// Runs `scan-disk`, `search-missing` or `sync` on one series.
pub fn series_action(arr: &Arr, id: i64, action: &str) -> Write {
    arr.write(Method::Patch, "series", format!("Run {action}"), SUBTITLES)
        .query("seriesid", id)
        .query("action", action)
}

pub fn movie_action(arr: &Arr, id: i64, action: &str) -> Write {
    arr.write(Method::Patch, "movies", format!("Run {action}"), SUBTITLES)
        .query("radarrid", id)
        .query("action", action)
}

fn part<T: serde::de::DeserializeOwned>(get: Get<T>, start: i64, length: i64) -> Get<T> {
    get.query("start", start).query("length", length)
}

pub fn wanted_episodes(arr: &Arr, start: i64, length: i64) -> Get<Page<WantedSubtitle>> {
    part(arr.get("episodes/wanted", ttl::SETTINGS), start, length)
}

pub fn wanted_movies(arr: &Arr, start: i64, length: i64) -> Get<Page<WantedSubtitle>> {
    part(arr.get("movies/wanted", ttl::SETTINGS), start, length)
}

pub fn episode_history(arr: &Arr, start: i64, length: i64) -> Get<Page<SubtitleEvent>> {
    part(arr.get("episodes/history", ttl::SETTINGS), start, length)
}

pub fn movie_history(arr: &Arr, start: i64, length: i64) -> Get<Page<SubtitleEvent>> {
    part(arr.get("movies/history", ttl::SETTINGS), start, length)
}

/// Subtitle downloads for each day of a `week`, `month`, `trimester` or `year`.
pub fn history_stats(arr: &Arr, span: &str) -> Get<HistoryStats> {
    ["action", "provider", "language"].iter().fold(
        arr.get("history/stats", ttl::SETTINGS)
            .query("timeFrame", span),
        |get, name| get.query(name, "All"),
    )
}

pub fn episode_blacklist(arr: &Arr) -> Get<List<SubtitleEvent>> {
    arr.get("episodes/blacklist", ttl::SETTINGS)
}

pub fn movie_blacklist(arr: &Arr) -> Get<List<SubtitleEvent>> {
    arr.get("movies/blacklist", ttl::SETTINGS)
}

/// Deletes a subtitle from the history, blocks it and looks for another one.
pub fn blacklist(arr: &Arr, event: &SubtitleEvent) -> Write {
    let video = match event.radarr_id {
        0 => Video::Episode {
            series: event.sonarr_series_id,
            episode: event.sonarr_episode_id,
        },
        id => Video::Movie(id),
    };
    let path = format!("{}/blacklist", video.group());
    let language = event.language.as_ref();
    video
        .name(arr.write(Method::Post, &path, "Blacklist a subtitle", SUBTITLES))
        .query("provider", &event.provider)
        .query("subs_id", &event.subs_id)
        .query("language", language.map_or("", |language| &language.code2))
        .query("subtitles_path", &event.subtitles_path)
}

/// Removes one entry of the movie or episode blacklist, or all of them for `None`.
pub fn unblacklist(arr: &Arr, movies: bool, entry: Option<&SubtitleEvent>) -> Write {
    let path = if movies {
        "movies/blacklist"
    } else {
        "episodes/blacklist"
    };
    match entry {
        Some(entry) => arr
            .write(Method::Delete, path, "Remove from the blacklist", &[path])
            .query("provider", &entry.provider)
            .query("subs_id", &entry.subs_id),
        None => arr
            .write(Method::Delete, path, "Clear the blacklist", &[path])
            .query("all", "true"),
    }
}

/// Lets Bazarr find and download the best subtitle.
pub fn download(arr: &Arr, video: Video, choice: &SubtitleChoice) -> Write {
    let path = format!("{}/subtitles", video.group());
    let what = format!("Download {} subtitles", choice.language);
    chosen(
        arr.write(Method::Patch, &path, what, SUBTITLES),
        video,
        choice,
    )
}

/// Uploads a subtitle file from the phone.
pub fn upload(
    arr: &Arr,
    video: Video,
    choice: &SubtitleChoice,
    file: std::path::PathBuf,
    name: &str,
) -> Write {
    let path = format!("{}/subtitles", video.group());
    let what = format!("Upload {name}");
    chosen(
        arr.write(Method::Post, &path, what, SUBTITLES),
        video,
        choice,
    )
    .upload(Upload {
        field: "file".to_owned(),
        path: file,
        file_name: name.to_owned(),
    })
}

pub fn delete(arr: &Arr, video: Video, subtitle: &Subtitle) -> Write {
    let choice = SubtitleChoice {
        language: subtitle.code2.clone(),
        forced: subtitle.forced,
        hi: subtitle.hi,
    };
    let path = format!("{}/subtitles", video.group());
    let what = format!("Delete {} subtitles", choice.language);
    chosen(
        arr.write(Method::Delete, &path, what, SUBTITLES),
        video,
        &choice,
    )
    .query("path", &subtitle.path)
}

/// Asks every provider, which can take a minute.
pub fn search(arr: &Arr, video: Video) -> Get<List<SubtitleResult>> {
    match video {
        Video::Episode { episode, .. } => arr
            .get("providers/episodes", ttl::SEARCH)
            .query("episodeid", episode),
        Video::Movie(id) => arr
            .get("providers/movies", ttl::SEARCH)
            .query("radarrid", id),
    }
}

pub fn download_result(arr: &Arr, video: Video, result: &SubtitleResult) -> Write {
    let path = format!("providers/{}", video.group());
    let what = format!("Download subtitles from {}", result.provider);
    video
        .name(arr.write(Method::Post, &path, what, SUBTITLES))
        .query("hi", &result.hearing_impaired)
        .query("forced", &result.forced)
        .query("original_format", &result.original_format)
        .query("provider", &result.provider)
        .query("subtitle", &result.subtitle)
        .now_only()
}

/// Runs `sync`, a translation or a mod such as `remove_HI` on a subtitle file.
pub fn modify(arr: &Arr, video: Video, subtitle: &Subtitle, action: &str) -> Write {
    let (kind, id) = match video {
        Video::Episode { episode, .. } => ("episode", episode),
        Video::Movie(id) => ("movie", id),
    };
    arr.write(
        Method::Patch,
        "subtitles",
        format!("Run {action}"),
        SUBTITLES,
    )
    .query("action", action)
    .query("language", &subtitle.code2)
    .query("path", &subtitle.path)
    .query("type", kind)
    .query("id", id)
    .query("forced", word(subtitle.forced))
    .query("hi", word(subtitle.hi))
    .now_only()
}

/// The lines of a subtitle file.
pub fn contents(arr: &Arr, path: &str) -> Get<Value> {
    arr.get("subtitles/contents", ttl::LIBRARY)
        .query("subtitlePath", path)
}

pub fn languages(arr: &Arr) -> Get<List<SubtitleLanguage>> {
    arr.get("system/languages", ttl::FIXED)
}

pub fn profiles(arr: &Arr) -> Get<List<SubtitleProfile>> {
    arr.get("system/languages/profiles", ttl::SETTINGS)
}

pub fn providers(arr: &Arr) -> Get<List<SubtitleProvider>> {
    arr.get("providers", ttl::SETTINGS)
}

/// Forgets why providers were paused, so that Bazarr asks them again.
pub fn reset_providers(arr: &Arr) -> Write {
    let what = "Reset subtitle providers";
    arr.write(Method::Post, "providers", what, &["providers", "badges"])
        .query("action", "reset")
}

pub fn tasks(arr: &Arr) -> Get<List<SubtitleTask>> {
    arr.get("system/tasks", ttl::QUEUE)
}

pub fn run_task(arr: &Arr, task: &SubtitleTask) -> Write {
    let stale = &["system/tasks", "system/jobs"];
    let what = format!("Run {}", task.name);
    arr.write(Method::Post, "system/tasks", what, stale)
        .query("taskid", &task.job_id)
}

pub fn jobs(arr: &Arr) -> Get<List<SubtitleJob>> {
    arr.get("system/jobs", ttl::QUEUE)
}

/// Runs `force_start`, `move_top`, `move_bottom` or `cancel` on a job.
pub fn job_action(arr: &Arr, id: i64, action: &str) -> Write {
    arr.write(Method::Post, "system/jobs", "Change job", &["system/jobs"])
        .query("id", id)
        .query("action", action)
        .now_only()
}

pub fn delete_job(arr: &Arr, id: i64) -> Write {
    arr.write(
        Method::Delete,
        "system/jobs",
        "Delete job",
        &["system/jobs"],
    )
    .query("id", id)
}

/// Empties the `pending`, `failed` or `completed` jobs.
pub fn empty_jobs(arr: &Arr, queue: &str) -> Write {
    let what = format!("Empty {queue} jobs");
    arr.write(Method::Patch, "system/jobs", what, &["system/jobs"])
        .query("queueName", queue)
}

pub fn status(arr: &Arr) -> Get<BazarrStatus> {
    arr.get("system/status", ttl::LIBRARY)
}

pub fn health(arr: &Arr) -> Get<List<SubtitleHealth>> {
    arr.get("system/health", ttl::SETTINGS)
}

pub fn backups(arr: &Arr) -> Get<List<SubtitleBackup>> {
    arr.get("system/backups", ttl::SETTINGS)
}

pub fn create_backup(arr: &Arr) -> Write {
    let path = "system/backups";
    arr.write(Method::Post, path, "Create backup", &[path])
        .now_only()
}

/// Bazarr restarts while it restores.
pub fn restore_backup(arr: &Arr, backup: &SubtitleBackup) -> Write {
    let what = format!("Restore backup {}", backup.filename);
    arr.write(Method::Patch, "system/backups", what, &[""])
        .query("filename", &backup.filename)
        .now_only()
}

pub fn delete_backup(arr: &Arr, backup: &SubtitleBackup) -> Write {
    let what = format!("Delete backup {}", backup.filename);
    arr.write(Method::Delete, "system/backups", what, &["system/backups"])
        .query("filename", &backup.filename)
}

pub fn logs(arr: &Arr) -> Get<List<SubtitleLogEntry>> {
    arr.get("system/logs", ttl::QUEUE)
}

/// Starts a new log file.
pub fn rotate_logs(arr: &Arr) -> Write {
    arr.write(Method::Delete, "system/logs", "Empty log", &["system/logs"])
}

pub fn announcements(arr: &Arr) -> Get<List<Announcement>> {
    arr.get("system/announcements", ttl::LIBRARY)
}

pub fn dismiss_announcement(arr: &Arr, announcement: &Announcement) -> Write {
    let path = "system/announcements";
    arr.write(
        Method::Post,
        path,
        "Dismiss announcement",
        &[path, "badges"],
    )
    .query("hash", &announcement.hash)
}

pub fn releases(arr: &Arr) -> Get<List<BazarrRelease>> {
    arr.get("system/releases", ttl::LIBRARY)
}

/// Sends a test message through the external webhook.
pub fn test_webhook(arr: &Arr) -> Write {
    let path = "system/webhooks/test";
    arr.write(Method::Post, path, "Test webhook", &[])
        .now_only()
}

/// Finds series and movies in the library.
pub fn find(arr: &Arr, text: &str) -> Get<List<SubtitleSearchHit>> {
    arr.get("system/searches", Duration::from_secs(60))
        .query("query", text)
}

pub fn series_tags(arr: &Arr) -> Get<List<TagName>> {
    arr.get("series/tags", ttl::SETTINGS)
}

pub fn movie_tags(arr: &Arr) -> Get<List<TagName>> {
    arr.get("movies/tags", ttl::SETTINGS)
}

/// The folders and files that Bazarr sees below `path`.
pub fn browse(arr: &Arr, path: &str) -> Get<List<BazarrFile>> {
    arr.get("files", ttl::QUEUE).query("path", path)
}

impl SubtitledSeries {
    /// Episodes that have every wanted subtitle.
    pub fn complete(&self) -> i64 {
        (self.episode_file_count - self.episode_missing_count).max(0)
    }
}
