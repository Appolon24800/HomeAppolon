//! Radarr: movies, collections, discovery.

use model::Method;

use crate::prelude::*;

pub(crate) mod types;

/// What a change to a movie makes old.
const MOVIES: &[&str] = &[
    "movie",
    "collection",
    "calendar",
    "wanted",
    "importlist/movie",
];
const FILES: &[&str] = &["movie", "extrafile", "wanted", "history", "rename"];

pub fn movies(arr: &Arr) -> Get<List<Movie>> {
    arr.get("movie", ttl::LIBRARY)
}

pub fn movie(arr: &Arr, id: i64) -> Get<Movie> {
    arr.get(&format!("movie/{id}"), ttl::LIBRARY)
}

/// Movies to add. `term` is a title, `tmdb:603` or `imdb:tt0133093`.
pub fn lookup(arr: &Arr, term: &str) -> Get<List<Movie>> {
    arr.get("movie/lookup", ttl::SEARCH).query("term", term)
}

pub fn lookup_tmdb(arr: &Arr, tmdb_id: i64) -> Get<Movie> {
    arr.get("movie/lookup/tmdb", ttl::SEARCH)
        .query("tmdbId", tmdb_id)
}

/// Adds a movie from [`lookup`], after its root folder, profile and options are set.
pub fn add_movie(arr: &Arr, movie: &Movie) -> Write<Movie> {
    let write = arr.write(
        Method::Post,
        "movie",
        format!("Add {}", movie.title_and_year()),
        &[
            "movie",
            "collection",
            "calendar",
            "wanted",
            "importlist/movie",
            "queue",
        ],
    );
    with_body(write, movie)
}

pub fn save_movie(arr: &Arr, movie: &Movie, move_files: bool) -> Write<Movie> {
    let write = arr.write(
        Method::Put,
        &format!("movie/{}", movie.id),
        format!("Save {}", movie.title_and_year()),
        MOVIES,
    );
    with_body(write.query("moveFiles", move_files), movie)
}

pub fn delete_movie(arr: &Arr, movie: &Movie, files: bool, exclude: bool) -> Write {
    arr.write(
        Method::Delete,
        &format!("movie/{}", movie.id),
        format!("Delete {}", movie.title_and_year()),
        &[
            "movie",
            "collection",
            "calendar",
            "wanted",
            "queue",
            "exclusions",
            "diskspace",
        ],
    )
    .query("deleteFiles", files)
    .query("addImportExclusion", exclude)
}

pub fn edit_movies(arr: &Arr, edit: &MovieEditor) -> Write {
    let what = format!("Edit {} movies", edit.movie_ids.len());
    with_body(arr.write(Method::Put, "movie/editor", what, MOVIES), edit)
}

pub fn delete_movies(arr: &Arr, ids: &[i64], files: bool, exclude: bool) -> Write {
    let what = format!("Delete {} movies", ids.len());
    let body = json!({ "movieIds": ids, "deleteFiles": files, "addImportExclusion": exclude });
    with_body(
        arr.write(Method::Delete, "movie/editor", what, MOVIES),
        &body,
    )
}

pub fn calendar(arr: &Arr, start: i64, end: i64, unmonitored: bool) -> Get<List<Movie>> {
    arr.get("calendar", ttl::CALENDAR)
        .query("start", iso(start))
        .query("end", iso(end))
        .query("unmonitored", unmonitored)
}

pub fn missing(arr: &Arr, paging: &Paging) -> Get<Page<Movie>> {
    paging
        .apply(arr.get("wanted/missing", ttl::LIBRARY))
        .query("monitored", true)
}

pub fn cutoff_unmet(arr: &Arr, paging: &Paging) -> Get<Page<Movie>> {
    paging
        .apply(arr.get("wanted/cutoff", ttl::LIBRARY))
        .query("monitored", true)
}

pub fn files(arr: &Arr, movie: i64) -> Get<List<MovieFile>> {
    arr.get("moviefile", ttl::LIBRARY).query("movieId", movie)
}

/// Subtitles and metadata files next to the movie.
pub fn extra_files(arr: &Arr, movie: i64) -> Get<List<ExtraFile>> {
    arr.get("extrafile", ttl::LIBRARY).query("movieId", movie)
}

/// Changes quality, languages, edition or release group of several files.
pub fn edit_files(arr: &Arr, edit: &MovieFileList) -> Write {
    let what = format!("Edit {} files", edit.movie_file_ids.len());
    with_body(
        arr.write(Method::Put, "moviefile/editor", what, FILES),
        edit,
    )
}

pub fn delete_files(arr: &Arr, ids: &[i64]) -> Write {
    let what = format!("Delete {} files", ids.len());
    let write = arr.write(Method::Delete, "moviefile/bulk", what, FILES);
    with_body(write, &json!({ "movieFileIds": ids }))
}

pub fn credits(arr: &Arr, movie: i64) -> Get<List<Credit>> {
    arr.get("credit", ttl::FIXED).query("movieId", movie)
}

/// How files would be renamed.
pub fn rename_preview(arr: &Arr, movie: i64) -> Get<List<RenameMovie>> {
    arr.get("rename", ttl::QUEUE).query("movieId", movie)
}

pub fn rename_files(arr: &Arr, movie: i64, files: &[i64]) -> Write<Command> {
    let body = json!({ "movieId": movie, "files": files });
    changed(arr, arr.command("RenameFiles", body, "Rename files"), FILES)
}

/// `None` refreshes the whole library.
pub fn refresh(arr: &Arr, ids: Option<&[i64]>) -> Write<Command> {
    let body = ids.map_or(Value::Null, |ids| json!({ "movieIds": ids }));
    changed(
        arr,
        arr.command("RefreshMovie", body, "Refresh movies"),
        MOVIES,
    )
}

pub fn rescan(arr: &Arr, movie: i64) -> Write<Command> {
    let command = arr.command("RescanMovie", json!({ "movieId": movie }), "Rescan movie");
    changed(arr, command, FILES)
}

/// Searches for the movies and grabs the best releases.
pub fn search(arr: &Arr, ids: &[i64]) -> Write<Command> {
    let command = arr.command("MoviesSearch", json!({ "movieIds": ids }), "Search movies");
    changed(arr, command, &["queue", "history"])
}

pub fn search_missing(arr: &Arr) -> Write<Command> {
    let command = arr.command("MissingMoviesSearch", Value::Null, "Search missing movies");
    changed(arr, command, &["queue", "history"])
}

pub fn search_cutoff_unmet(arr: &Arr) -> Write<Command> {
    let what = "Search movies below the cutoff";
    let command = arr.command("CutoffUnmetMoviesSearch", Value::Null, what);
    changed(arr, command, &["queue", "history"])
}

pub fn collections(arr: &Arr) -> Get<List<Collection>> {
    arr.get("collection", ttl::LIBRARY)
}

pub fn save_collection(arr: &Arr, collection: &Collection) -> Write<Collection> {
    let write = arr.write(
        Method::Put,
        &format!("collection/{}", collection.id),
        format!("Save {}", collection.title),
        &["collection", "movie"],
    );
    with_body(write, collection)
}

pub fn edit_collections(arr: &Arr, edit: &CollectionUpdate) -> Write {
    let what = format!("Edit {} collections", edit.collection_ids.len());
    let write = arr.write(Method::Put, "collection", what, &["collection", "movie"]);
    with_body(write, edit)
}

pub fn refresh_collections(arr: &Arr) -> Write<Command> {
    let command = arr.command("RefreshCollections", Value::Null, "Refresh collections");
    changed(arr, command, &["collection"])
}

/// Movies from the import lists and from Radarr's own recommendations.
pub fn discover(arr: &Arr) -> Get<List<ImportListMovies>> {
    arr.get("importlist/movie", ttl::LIBRARY)
        .query("includeRecommendations", true)
        .query("includeTrending", true)
        .query("includePopular", true)
}

/// Adds several discovered movies at once.
pub fn add_movies(arr: &Arr, movies: &[Movie]) -> Write<Value> {
    let what = format!("Add {} movies", movies.len());
    with_body(
        arr.write(Method::Post, "importlist/movie", what, MOVIES),
        &movies,
    )
}

pub(crate) fn changed<T>(arr: &Arr, write: Write<T>, stale: &[&str]) -> Write<T> {
    stale
        .iter()
        .fold(write, |write, prefix| write.invalidates(arr.path(prefix)))
}

impl Movie {
    pub fn title_and_year(&self) -> String {
        match self.year {
            0 => self.title.clone(),
            year => format!("{} ({year})", self.title),
        }
    }
}
