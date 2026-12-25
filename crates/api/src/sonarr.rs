//! Sonarr: series, seasons and episodes.

use model::Method;

use crate::prelude::*;
use crate::radarr::changed;

pub(crate) mod types;

const SERIES: &[&str] = &["series", "episode", "calendar", "wanted"];
const FILES: &[&str] = &[
    "episodefile",
    "episode",
    "series",
    "wanted",
    "history",
    "rename",
];

pub fn all_series(arr: &Arr) -> Get<List<Series>> {
    arr.get("series", ttl::LIBRARY)
        .query("includeSeasonImages", false)
}

pub fn series(arr: &Arr, id: i64) -> Get<Series> {
    arr.get(&format!("series/{id}"), ttl::LIBRARY)
        .query("includeSeasonImages", true)
}

/// Series to add. `term` is a title or `tvdb:81189`.
pub fn lookup(arr: &Arr, term: &str) -> Get<List<Series>> {
    arr.get("series/lookup", ttl::SEARCH).query("term", term)
}

pub fn add_series(arr: &Arr, series: &Series) -> Write<Series> {
    let write = arr.write(
        Method::Post,
        "series",
        format!("Add {}", series.title),
        &["series", "calendar", "wanted", "queue"],
    );
    with_body(write, series)
}

/// Season monitoring is part of the series, so it is saved here too.
pub fn save_series(arr: &Arr, series: &Series, move_files: bool) -> Write<Series> {
    let write = arr.write(
        Method::Put,
        &format!("series/{}", series.id),
        format!("Save {}", series.title),
        SERIES,
    );
    with_body(write.query("moveFiles", move_files), series)
}

pub fn delete_series(arr: &Arr, series: &Series, files: bool, exclude: bool) -> Write {
    arr.write(
        Method::Delete,
        &format!("series/{}", series.id),
        format!("Delete {}", series.title),
        &[
            "series",
            "episode",
            "calendar",
            "wanted",
            "queue",
            "importlistexclusion",
            "diskspace",
        ],
    )
    .query("deleteFiles", files)
    .query("addImportListExclusion", exclude)
}

pub fn edit_series(arr: &Arr, edit: &SeriesEditor) -> Write {
    let what = format!("Edit {} series", edit.series_ids.len());
    with_body(arr.write(Method::Put, "series/editor", what, SERIES), edit)
}

pub fn delete_all_series(arr: &Arr, ids: &[i64], files: bool, exclude: bool) -> Write {
    let what = format!("Delete {} series", ids.len());
    let body = json!({ "seriesIds": ids, "deleteFiles": files, "addImportListExclusion": exclude });
    with_body(
        arr.write(Method::Delete, "series/editor", what, SERIES),
        &body,
    )
}

/// Sets what is monitored in several series at once.
pub fn season_pass(arr: &Arr, pass: &SeasonPass) -> Write {
    let what = format!("Change monitoring of {} series", pass.series.len());
    with_body(arr.write(Method::Post, "seasonpass", what, SERIES), pass)
}

pub fn episodes(arr: &Arr, series: i64) -> Get<List<Episode>> {
    arr.get("episode", ttl::LIBRARY)
        .query("seriesId", series)
        .query("includeEpisodeFile", true)
        .query("includeImages", true)
}

pub fn episode(arr: &Arr, id: i64) -> Get<Episode> {
    arr.get(&format!("episode/{id}"), ttl::LIBRARY)
}

pub fn monitor_episodes(arr: &Arr, ids: &[i64], monitored: bool) -> Write {
    let verb = if monitored {
        "Monitor"
    } else {
        "Stop monitoring"
    };
    let what = match ids.len() {
        1 => format!("{verb} an episode"),
        count => format!("{verb} {count} episodes"),
    };
    let body = json!({ "episodeIds": ids, "monitored": monitored });
    with_body(
        arr.write(Method::Put, "episode/monitor", what, SERIES),
        &body,
    )
}

pub fn calendar(arr: &Arr, start: i64, end: i64, unmonitored: bool) -> Get<List<Episode>> {
    arr.get("calendar", ttl::CALENDAR)
        .query("start", iso(start))
        .query("end", iso(end))
        .query("unmonitored", unmonitored)
        .query("includeSeries", true)
        .query("includeEpisodeFile", true)
}

pub fn missing(arr: &Arr, paging: &Paging) -> Get<Page<Episode>> {
    paging
        .apply(arr.get("wanted/missing", ttl::LIBRARY))
        .query("includeSeries", true)
        .query("monitored", true)
}

pub fn cutoff_unmet(arr: &Arr, paging: &Paging) -> Get<Page<Episode>> {
    paging
        .apply(arr.get("wanted/cutoff", ttl::LIBRARY))
        .query("includeSeries", true)
        .query("includeEpisodeFile", true)
        .query("monitored", true)
}

pub fn files(arr: &Arr, series: i64) -> Get<List<EpisodeFile>> {
    arr.get("episodefile", ttl::LIBRARY)
        .query("seriesId", series)
}

pub fn edit_files(arr: &Arr, edit: &EpisodeFileList) -> Write {
    let what = format!("Edit {} files", edit.episode_file_ids.len());
    with_body(
        arr.write(Method::Put, "episodefile/editor", what, FILES),
        edit,
    )
}

pub fn delete_files(arr: &Arr, ids: &[i64]) -> Write {
    let what = format!("Delete {} files", ids.len());
    let write = arr.write(Method::Delete, "episodefile/bulk", what, FILES);
    with_body(write, &json!({ "episodeFileIds": ids }))
}

/// How files would be renamed, for one season or the whole series.
pub fn rename_preview(arr: &Arr, series: i64, season: Option<i64>) -> Get<List<RenameEpisode>> {
    let get = arr.get("rename", ttl::QUEUE).query("seriesId", series);
    match season {
        Some(season) => get.query("seasonNumber", season),
        None => get,
    }
}

pub fn rename_files(arr: &Arr, series: i64, files: &[i64]) -> Write<Command> {
    let body = json!({ "seriesId": series, "files": files });
    changed(arr, arr.command("RenameFiles", body, "Rename files"), FILES)
}

/// `None` refreshes the whole library.
pub fn refresh(arr: &Arr, series: Option<i64>) -> Write<Command> {
    let body = series.map_or(Value::Null, |id| json!({ "seriesId": id }));
    changed(
        arr,
        arr.command("RefreshSeries", body, "Refresh series"),
        SERIES,
    )
}

pub fn rescan(arr: &Arr, series: i64) -> Write<Command> {
    let command = arr.command(
        "RescanSeries",
        json!({ "seriesId": series }),
        "Rescan series",
    );
    changed(arr, command, FILES)
}

pub fn search_series(arr: &Arr, series: i64) -> Write<Command> {
    let command = arr.command(
        "SeriesSearch",
        json!({ "seriesId": series }),
        "Search series",
    );
    changed(arr, command, &["queue", "history"])
}

pub fn search_season(arr: &Arr, series: i64, season: i64) -> Write<Command> {
    let body = json!({ "seriesId": series, "seasonNumber": season });
    let command = arr.command("SeasonSearch", body, "Search season");
    changed(arr, command, &["queue", "history"])
}

pub fn search_episodes(arr: &Arr, ids: &[i64]) -> Write<Command> {
    let command = arr.command(
        "EpisodeSearch",
        json!({ "episodeIds": ids }),
        "Search episodes",
    );
    changed(arr, command, &["queue", "history"])
}

pub fn search_missing(arr: &Arr) -> Write<Command> {
    let command = arr.command(
        "MissingEpisodeSearch",
        Value::Null,
        "Search missing episodes",
    );
    changed(arr, command, &["queue", "history"])
}

pub fn search_cutoff_unmet(arr: &Arr) -> Write<Command> {
    let what = "Search episodes below the cutoff";
    let command = arr.command("CutoffUnmetEpisodeSearch", Value::Null, what);
    changed(arr, command, &["queue", "history"])
}

impl Episode {
    /// `S01E02`.
    pub fn code(&self) -> String {
        let season = self.season_number.unwrap_or(0);
        format!("S{season:02}E{:02}", self.episode_number)
    }
}
