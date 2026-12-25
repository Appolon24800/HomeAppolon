//! Lidarr: artists, albums and tracks.

use model::Method;

use crate::prelude::*;
use crate::radarr::changed;

pub(crate) mod types;

const ARTISTS: &[&str] = &["artist", "album", "calendar", "wanted"];
const FILES: &[&str] = &[
    "trackfile",
    "track",
    "album",
    "artist",
    "wanted",
    "history",
    "rename",
    "retag",
];

pub fn artists(arr: &Arr) -> Get<List<Artist>> {
    arr.get("artist", ttl::LIBRARY)
}

pub fn artist(arr: &Arr, id: i64) -> Get<Artist> {
    arr.get(&format!("artist/{id}"), ttl::LIBRARY)
}

pub fn lookup_artist(arr: &Arr, term: &str) -> Get<List<Artist>> {
    arr.get("artist/lookup", ttl::SEARCH).query("term", term)
}

pub fn lookup_album(arr: &Arr, term: &str) -> Get<List<Album>> {
    arr.get("album/lookup", ttl::SEARCH).query("term", term)
}

/// Artists and albums together. `term` is a name or `lidarr:<MusicBrainz id>`.
pub fn lookup(arr: &Arr, term: &str) -> Get<List<SearchHit>> {
    arr.get("search", ttl::SEARCH).query("term", term)
}

pub fn add_artist(arr: &Arr, artist: &Artist) -> Write<Artist> {
    let what = format!("Add {}", artist.artist_name);
    let stale = &["artist", "album", "calendar", "wanted", "queue"];
    with_body(arr.write(Method::Post, "artist", what, stale), artist)
}

/// Adds an album. Its `artist` says where a new artist goes.
pub fn add_album(arr: &Arr, album: &Album) -> Write<Album> {
    let what = format!("Add {}", album.title);
    let stale = &["artist", "album", "calendar", "wanted", "queue"];
    with_body(arr.write(Method::Post, "album", what, stale), album)
}

pub fn save_artist(arr: &Arr, artist: &Artist, move_files: bool) -> Write<Artist> {
    let write = arr.write(
        Method::Put,
        &format!("artist/{}", artist.id),
        format!("Save {}", artist.artist_name),
        ARTISTS,
    );
    with_body(write.query("moveFiles", move_files), artist)
}

pub fn delete_artist(arr: &Arr, artist: &Artist, files: bool, exclude: bool) -> Write {
    arr.write(
        Method::Delete,
        &format!("artist/{}", artist.id),
        format!("Delete {}", artist.artist_name),
        &[
            "artist",
            "album",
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

pub fn edit_artists(arr: &Arr, edit: &ArtistEditor) -> Write {
    let what = format!("Edit {} artists", edit.artist_ids.len());
    with_body(arr.write(Method::Put, "artist/editor", what, ARTISTS), edit)
}

pub fn delete_artists(arr: &Arr, ids: &[i64], files: bool, exclude: bool) -> Write {
    let what = format!("Delete {} artists", ids.len());
    let body = json!({ "artistIds": ids, "deleteFiles": files, "addImportListExclusion": exclude });
    with_body(
        arr.write(Method::Delete, "artist/editor", what, ARTISTS),
        &body,
    )
}

pub fn albums(arr: &Arr, artist: i64) -> Get<List<Album>> {
    arr.get("album", ttl::LIBRARY).query("artistId", artist)
}

pub fn album(arr: &Arr, id: i64) -> Get<Album> {
    arr.get(&format!("album/{id}"), ttl::LIBRARY)
}

pub fn save_album(arr: &Arr, album: &Album) -> Write<Album> {
    let path = format!("album/{}", album.id);
    let what = format!("Save {}", album.title);
    with_body(arr.write(Method::Put, &path, what, ARTISTS), album)
}

pub fn delete_album(arr: &Arr, album: &Album, files: bool, exclude: bool) -> Write {
    let path = format!("album/{}", album.id);
    let what = format!("Delete {}", album.title);
    arr.write(Method::Delete, &path, what, ARTISTS)
        .query("deleteFiles", files)
        .query("addImportListExclusion", exclude)
}

pub fn monitor_albums(arr: &Arr, ids: &[i64], monitored: bool) -> Write {
    let verb = if monitored {
        "Monitor"
    } else {
        "Stop monitoring"
    };
    let what = match ids.len() {
        1 => format!("{verb} an album"),
        count => format!("{verb} {count} albums"),
    };
    let body = json!({ "albumIds": ids, "monitored": monitored });
    with_body(
        arr.write(Method::Put, "album/monitor", what, ARTISTS),
        &body,
    )
}

/// Sets what is monitored for several artists at once.
pub fn album_studio(arr: &Arr, studio: &AlbumStudio) -> Write {
    let what = format!("Change monitoring of {} artists", studio.artist.len());
    with_body(
        arr.write(Method::Post, "albumstudio", what, ARTISTS),
        studio,
    )
}

pub fn tracks(arr: &Arr, artist: i64, album: i64) -> Get<List<Track>> {
    arr.get("track", ttl::LIBRARY)
        .query("artistId", artist)
        .query("albumId", album)
}

/// The files of an artist, or of one of the artist's albums.
pub fn files(arr: &Arr, artist: i64, album: Option<i64>) -> Get<List<TrackFile>> {
    let get = arr.get("trackfile", ttl::LIBRARY);
    match album {
        Some(album) => get.query("albumId", album),
        None => get.query("artistId", artist),
    }
}

/// Files in the library's folders that belong to no known album.
pub fn unmapped_files(arr: &Arr) -> Get<List<TrackFile>> {
    arr.get("trackfile", ttl::LIBRARY).query("unmapped", true)
}

pub fn edit_files(arr: &Arr, edit: &TrackFileList) -> Write {
    let what = format!("Edit {} files", edit.track_file_ids.len());
    with_body(
        arr.write(Method::Put, "trackfile/editor", what, FILES),
        edit,
    )
}

pub fn delete_files(arr: &Arr, ids: &[i64]) -> Write {
    let what = format!("Delete {} files", ids.len());
    let write = arr.write(Method::Delete, "trackfile/bulk", what, FILES);
    with_body(write, &json!({ "trackFileIds": ids }))
}

pub fn calendar(arr: &Arr, start: i64, end: i64, unmonitored: bool) -> Get<List<Album>> {
    arr.get("calendar", ttl::CALENDAR)
        .query("start", iso(start))
        .query("end", iso(end))
        .query("unmonitored", unmonitored)
        .query("includeArtist", true)
}

pub fn missing(arr: &Arr, paging: &Paging) -> Get<Page<Album>> {
    paging
        .apply(arr.get("wanted/missing", ttl::LIBRARY))
        .query("includeArtist", true)
        .query("monitored", true)
}

pub fn cutoff_unmet(arr: &Arr, paging: &Paging) -> Get<Page<Album>> {
    paging
        .apply(arr.get("wanted/cutoff", ttl::LIBRARY))
        .query("includeArtist", true)
        .query("monitored", true)
}

fn of_artist<T: serde::de::DeserializeOwned>(
    get: Get<T>,
    artist: i64,
    album: Option<i64>,
) -> Get<T> {
    let get = get.query("artistId", artist);
    match album {
        Some(album) => get.query("albumId", album),
        None => get,
    }
}

pub fn rename_preview(arr: &Arr, artist: i64, album: Option<i64>) -> Get<List<RenameTrack>> {
    of_artist(arr.get("rename", ttl::QUEUE), artist, album)
}

/// Which tags in the files would change.
pub fn retag_preview(arr: &Arr, artist: i64, album: Option<i64>) -> Get<List<RetagTrack>> {
    of_artist(arr.get("retag", ttl::QUEUE), artist, album)
}

pub fn rename_files(arr: &Arr, artist: i64, files: &[i64]) -> Write<Command> {
    let body = json!({ "artistId": artist, "files": files });
    changed(arr, arr.command("RenameFiles", body, "Rename files"), FILES)
}

pub fn retag_files(arr: &Arr, artist: i64, files: &[i64]) -> Write<Command> {
    let body = json!({ "artistId": artist, "files": files });
    changed(
        arr,
        arr.command("RetagFiles", body, "Write tags to files"),
        FILES,
    )
}

/// `None` refreshes the whole library.
pub fn refresh(arr: &Arr, artist: Option<i64>) -> Write<Command> {
    let body = artist.map_or(Value::Null, |id| json!({ "artistId": id }));
    changed(
        arr,
        arr.command("RefreshArtist", body, "Refresh artists"),
        ARTISTS,
    )
}

pub fn rescan(arr: &Arr, artist: i64) -> Write<Command> {
    let command = arr.command(
        "RescanArtist",
        json!({ "artistId": artist }),
        "Rescan artist",
    );
    changed(arr, command, FILES)
}

pub fn search_artist(arr: &Arr, artist: i64) -> Write<Command> {
    let command = arr.command(
        "ArtistSearch",
        json!({ "artistId": artist }),
        "Search artist",
    );
    changed(arr, command, &["queue", "history"])
}

pub fn search_albums(arr: &Arr, ids: &[i64]) -> Write<Command> {
    let command = arr.command("AlbumSearch", json!({ "albumIds": ids }), "Search albums");
    changed(arr, command, &["queue", "history"])
}

pub fn search_missing(arr: &Arr) -> Write<Command> {
    let command = arr.command("MissingAlbumSearch", Value::Null, "Search missing albums");
    changed(arr, command, &["queue", "history"])
}

pub fn search_cutoff_unmet(arr: &Arr) -> Write<Command> {
    let what = "Search albums below the cutoff";
    let command = arr.command("CutoffUnmetAlbumSearch", Value::Null, what);
    changed(arr, command, &["queue", "history"])
}
