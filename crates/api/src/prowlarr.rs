//! Prowlarr: search over indexers and their statistics.

use model::Method;

use crate::prelude::*;

pub(crate) mod types;

/// A search over the indexers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IndexerQuery {
    pub text: String,
    /// `search`, `tvsearch`, `movie`, `music` or `book`.
    pub kind: String,
    /// Empty asks all of them. -1 stands for all usenet indexers and -2 for all torrent indexers.
    pub indexers: Vec<i64>,
    pub categories: Vec<i64>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

/// Asks the indexers, which can take a minute.
pub fn search(arr: &Arr, query: &IndexerQuery) -> Get<List<Release>> {
    let kind = match query.kind.as_str() {
        "" => "search",
        kind => kind,
    };
    let mut get = arr
        .get("search", ttl::SEARCH)
        .query("query", &query.text)
        .query("type", kind);
    for id in &query.indexers {
        get = get.query("indexerIds", id);
    }
    for id in &query.categories {
        get = get.query("categories", id);
    }
    if let Some(limit) = query.limit {
        get = get.query("limit", limit);
    }
    if let Some(offset) = query.offset {
        get = get.query("offset", offset);
    }
    get
}

/// Sends a result to a download client.
pub fn grab(arr: &Arr, release: &Release) -> Write<Value> {
    let what = format!("Grab {}", release.title);
    let write = arr.write(Method::Post, "search", what, &["history", "indexerstats"]);
    with_body(write.now_only(), release)
}

pub fn grab_all(arr: &Arr, releases: &[Release]) -> Write<Value> {
    let what = format!("Grab {} releases", releases.len());
    let write = arr.write(
        Method::Post,
        "search/bulk",
        what,
        &["history", "indexerstats"],
    );
    with_body(write.now_only(), &releases)
}

/// The categories an indexer can have, with their parts.
pub fn categories(arr: &Arr) -> Get<List<IndexerCategory>> {
    arr.get("indexer/categories", ttl::FIXED)
}

/// Statistics between two times in seconds since 1970.
pub fn stats(arr: &Arr, start: Option<i64>, end: Option<i64>) -> Get<IndexerStats> {
    let mut get = arr.get("indexerstats", ttl::SETTINGS);
    if let Some(start) = start {
        get = get.query("startDate", iso(start));
    }
    if let Some(end) = end {
        get = get.query("endDate", iso(end));
    }
    get
}

/// Indexers that Prowlarr has paused after failures.
pub fn statuses(arr: &Arr) -> Get<List<IndexerStatus>> {
    arr.get("indexerstatus", ttl::SETTINGS)
}

/// The history of some indexers, or of all when `indexers` is empty.
pub fn history(
    arr: &Arr,
    paging: &Paging,
    event: Option<i64>,
    indexers: &[i64],
    successful: Option<bool>,
) -> Get<Page<HistoryItem>> {
    let mut get = arr.history(paging, event);
    for id in indexers {
        get = get.query("indexerIds", id);
    }
    match successful {
        Some(successful) => get.query("successful", successful),
        None => get,
    }
}

pub fn clear_history(arr: &Arr) -> Write<Command> {
    let command = arr.command("ClearHistory", Value::Null, "Clear history");
    crate::radarr::changed(arr, command, &["history"])
}

/// Sends the indexers to every application again.
pub fn sync_applications(arr: &Arr) -> Write<Command> {
    let body = json!({ "forceSync": true });
    arr.command("ApplicationIndexerSync", body, "Sync applications")
}

pub fn interface_languages(arr: &Arr) -> Get<List<LocalizationOption>> {
    arr.get("localization/options", ttl::FIXED)
}
