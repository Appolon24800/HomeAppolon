//! The queue, history, blocklist, interactive search and manual import.

use crate::prelude::*;

names! {
    QueueState {
        Unknown = "unknown",
        Queued = "queued",
        Paused = "paused",
        Downloading = "downloading",
        Completed = "completed",
        Failed = "failed",
        Warning = "warning",
        Delay = "delay",
        DownloadClientUnavailable = "downloadClientUnavailable",
        Fallback = "fallback",
    }
    TrackedDownloadStatus {
        Ok = "ok",
        Warning = "warning",
        Error = "error",
    }
    TrackedDownloadState {
        Downloading = "downloading",
        ImportBlocked = "importBlocked",
        ImportPending = "importPending",
        Importing = "importing",
        Imported = "imported",
        FailedPending = "failedPending",
        Failed = "failed",
        Ignored = "ignored",
        DownloadFailed = "downloadFailed",
        DownloadFailedPending = "downloadFailedPending",
        ImportFailed = "importFailed",
    }
    EventKind {
        Unknown = "unknown",
        Grabbed = "grabbed",
        DownloadFolderImported = "downloadFolderImported",
        DownloadFailed = "downloadFailed",
        MovieFileDeleted = "movieFileDeleted",
        MovieFolderImported = "movieFolderImported",
        MovieFileRenamed = "movieFileRenamed",
        DownloadIgnored = "downloadIgnored",
        SeriesFolderImported = "seriesFolderImported",
        EpisodeFileDeleted = "episodeFileDeleted",
        EpisodeFileRenamed = "episodeFileRenamed",
        ArtistFolderImported = "artistFolderImported",
        TrackFileImported = "trackFileImported",
        TrackFileDeleted = "trackFileDeleted",
        TrackFileRenamed = "trackFileRenamed",
        AlbumImportIncomplete = "albumImportIncomplete",
        DownloadImported = "downloadImported",
        TrackFileRetagged = "trackFileRetagged",
        ReleaseGrabbed = "releaseGrabbed",
        IndexerQuery = "indexerQuery",
        IndexerRss = "indexerRss",
        IndexerAuth = "indexerAuth",
        IndexerInfo = "indexerInfo",
    }
    RejectionKind {
        Permanent = "permanent",
        Temporary = "temporary",
    }
}

record! {
    QueueItem {
        id: i64,
        movie_id: i64,
        movie: Option<Box<Movie>>,
        languages: Vec<Language>,
        quality: Option<QualityModel>,
        custom_formats: Vec<CustomFormat>,
        custom_format_score: i64,
        size: f64,
        title: String,
        estimated_completion_time: When,
        added: When,
        status: QueueState,
        tracked_download_status: TrackedDownloadStatus,
        tracked_download_state: TrackedDownloadState,
        status_messages: Vec<StatusMessage>,
        error_message: String,
        download_id: String,
        protocol: DownloadProtocol,
        download_client: String,
        download_client_has_post_import_category: bool,
        indexer: String,
        output_path: String,
        sizeleft: f64,
        timeleft: String,
        series_id: i64,
        episode_id: Option<i64>,
        season_number: Option<i64>,
        series: Option<Box<Series>>,
        episode: Option<Box<Episode>>,
        episode_has_file: bool,
        artist_id: i64,
        album_id: i64,
        artist: Option<Box<Artist>>,
        album: Option<Box<Album>>,
        track_file_count: i64,
        track_has_file_count: i64,
        download_forced: bool,
    }
    StatusMessage {
        title: String,
        messages: Vec<String>,
    }
    QueueSummary {
        id: i64,
        total_count: i64,
        count: i64,
        unknown_count: i64,
        errors: bool,
        warnings: bool,
        unknown_errors: bool,
        unknown_warnings: bool,
    }
    HistoryItem {
        id: i64,
        movie_id: i64,
        source_title: String,
        languages: Vec<Language>,
        quality: Option<QualityModel>,
        custom_formats: Vec<CustomFormat>,
        custom_format_score: i64,
        quality_cutoff_not_met: bool,
        date: When,
        download_id: String,
        event_type: EventKind,
        data: BTreeMap<String, String>,
        movie: Option<Box<Movie>>,
        episode_id: Option<i64>,
        series_id: i64,
        episode: Option<Box<Episode>>,
        series: Option<Box<Series>>,
        album_id: i64,
        artist_id: i64,
        track_id: i64,
        album: Option<Box<Album>>,
        artist: Option<Box<Artist>>,
        track: Option<Box<Track>>,
        indexer_id: i64,
        successful: bool,
    }
    BlocklistItem {
        id: i64,
        movie_id: i64,
        source_title: String,
        languages: Vec<Language>,
        quality: Option<QualityModel>,
        custom_formats: Vec<CustomFormat>,
        date: When,
        protocol: DownloadProtocol,
        indexer: String,
        message: String,
        movie: Option<Box<Movie>>,
        series_id: i64,
        episode_ids: Vec<i64>,
        series: Option<Box<Series>>,
        artist_id: i64,
        album_ids: Vec<i64>,
        artist: Option<Box<Artist>>,
    }
    Release {
        id: i64,
        guid: String,
        quality: Option<QualityModel>,
        custom_formats: Vec<CustomFormat>,
        custom_format_score: i64,
        history: Option<ReleaseHistory>,
        quality_weight: i64,
        age: i64,
        age_hours: f64,
        age_minutes: f64,
        size: i64,
        indexer_id: i64,
        indexer: String,
        release_group: String,
        sub_group: String,
        release_hash: String,
        title: String,
        scene_source: bool,
        movie_titles: Vec<String>,
        languages: Vec<Language>,
        mapped_movie_id: i64,
        approved: bool,
        temporarily_rejected: bool,
        rejected: bool,
        tmdb_id: i64,
        imdb_id: String,
        rejections: Vec<String>,
        publish_date: When,
        comment_url: String,
        download_url: String,
        info_url: String,
        movie_requested: bool,
        download_allowed: bool,
        release_weight: i64,
        edition: String,
        magnet_url: String,
        info_hash: String,
        seeders: Option<i64>,
        leechers: Option<i64>,
        protocol: DownloadProtocol,
        indexer_flags: Value,
        movie_id: i64,
        download_client_id: i64,
        download_client: String,
        should_override: bool,
        full_season: bool,
        season_number: Option<i64>,
        season_numbers: Vec<i64>,
        language_weight: i64,
        air_date: When,
        series_title: String,
        episode_numbers: Vec<i64>,
        absolute_episode_numbers: Vec<i64>,
        mapped_season_number: i64,
        mapped_episode_numbers: Vec<i64>,
        mapped_absolute_episode_numbers: Vec<i64>,
        mapped_series_id: i64,
        mapped_episode_info: Vec<ReleaseEpisode>,
        tvdb_id: i64,
        tv_rage_id: i64,
        episode_requested: bool,
        scene_mapping: Option<AlternativeTitle>,
        is_daily: bool,
        is_absolute_numbering: bool,
        is_possible_special_episode: bool,
        special: bool,
        series_id: i64,
        episode_id: Option<i64>,
        episode_ids: Vec<i64>,
        discography: bool,
        artist_name: String,
        album_title: String,
        artist_id: i64,
        album_id: i64,
        files: Option<i64>,
        grabs: Option<i64>,
        sort_title: String,
        tv_maze_id: i64,
        poster_url: String,
        categories: Vec<IndexerCategory>,
        file_name: String,
    }
    ReleaseHistory {
        grabbed: When,
        failed: When,
    }
    ReleaseEpisode {
        id: i64,
        season_number: Option<i64>,
        episode_number: i64,
        absolute_episode_number: Option<i64>,
        title: String,
    }
    ImportCandidate {
        id: i64,
        path: String,
        relative_path: String,
        folder_name: String,
        name: String,
        size: i64,
        movie: Option<Box<Movie>>,
        movie_file_id: i64,
        release_group: String,
        quality: Option<QualityModel>,
        languages: Vec<Language>,
        quality_weight: i64,
        download_id: String,
        custom_formats: Vec<CustomFormat>,
        custom_format_score: i64,
        indexer_flags: i64,
        rejections: Vec<ImportRejection>,
        series: Option<Box<Series>>,
        season_number: Option<i64>,
        episodes: Vec<Episode>,
        episode_file_id: i64,
        release_type: ReleaseType,
        artist: Option<Box<Artist>>,
        album: Option<Box<Album>>,
        album_release_id: i64,
        tracks: Vec<Track>,
        audio_tags: Option<Box<ParsedTrackInfo>>,
        additional_file: bool,
        replace_existing_files: bool,
        disable_release_switching: bool,
    }
    ImportRejection {
        reason: String,
        kind("type"): RejectionKind,
    }
    ImportChoice {
        id: Option<i64>,
        path: Option<String>,
        movie_id: Option<i64>,
        movie: Option<Box<Movie>>,
        quality: Option<QualityModel>,
        languages: Option<Vec<Language>>,
        release_group: Option<String>,
        download_id: Option<String>,
        custom_formats: Option<Vec<CustomFormat>>,
        custom_format_score: Option<i64>,
        indexer_flags: Option<i64>,
        rejections: Option<Vec<ImportRejection>>,
        series_id: Option<i64>,
        season_number: Option<i64>,
        episodes: Option<Vec<Episode>>,
        episode_ids: Vec<i64>,
        release_type: Option<ReleaseType>,
        name: Option<String>,
        artist_id: Option<i64>,
        album_id: Option<i64>,
        album_release_id: Option<i64>,
        tracks: Option<Vec<Track>>,
        track_ids: Vec<i64>,
        additional_file: Option<bool>,
        replace_existing_files: Option<bool>,
        disable_release_switching: Option<bool>,
    }
    Parse {
        id: i64,
        title: String,
        parsed_movie_info: Option<ParsedMovieInfo>,
        movie: Option<Box<Movie>>,
        languages: Vec<Language>,
        custom_formats: Vec<CustomFormat>,
        custom_format_score: i64,
        parsed_episode_info: Option<ParsedEpisodeInfo>,
        series: Option<Box<Series>>,
        episodes: Vec<Episode>,
        parsed_album_info: Option<ParsedAlbumInfo>,
        artist: Option<Box<Artist>>,
        albums: Vec<Album>,
    }
}

/// What happens to a download that leaves the queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueueRemoval {
    pub remove_from_client: bool,
    pub blocklist: bool,
    /// Do not look for another release.
    pub skip_redownload: bool,
    /// Hand the download over to the client's post-import category instead of removing it.
    pub change_category: bool,
}

impl Default for QueueRemoval {
    fn default() -> Self {
        Self {
            remove_from_client: true,
            blocklist: false,
            skip_redownload: false,
            change_category: false,
        }
    }
}

impl QueueRemoval {
    fn apply(self, write: Write) -> Write {
        write
            .query("removeFromClient", self.remove_from_client)
            .query("blocklist", self.blocklist)
            .query("skipRedownload", self.skip_redownload)
            .query("changeCategory", self.change_category)
    }
}

/// Which releases to look for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wanted {
    Movie(i64),
    Episode(i64),
    Season { series: i64, season: i64 },
    Album { artist: i64, album: i64 },
    Artist(i64),
}

/// The files of `path`, or of a download, that a manual import can take.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportSource {
    pub folder: Option<String>,
    pub download_id: Option<String>,
    /// The movie, series or artist to import for.
    pub item: Option<i64>,
    pub season: Option<i64>,
    /// Lidarr only.
    pub replace_existing: bool,
}

/// What a manual import does with the files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportMode {
    /// Copy what is still seeding and move the rest.
    Auto,
    Move,
    Copy,
}

impl Arr {
    /// Asks the server to add the movie, series and episode, or artist and album of each row.
    fn with_items<T: serde::de::DeserializeOwned>(&self, get: Get<T>) -> Get<T> {
        use model::AppType::*;
        let names: &[&str] = match self.app {
            Radarr => &["includeMovie"],
            Sonarr => &["includeSeries", "includeEpisode"],
            Lidarr => &["includeArtist", "includeAlbum"],
            Prowlarr | Bazarr => &[],
        };
        names.iter().fold(get, |get, name| get.query(name, true))
    }

    /// The parameter that names a movie, series or artist.
    fn item_name(&self) -> &'static str {
        match self.app {
            model::AppType::Radarr => "movieId",
            model::AppType::Lidarr => "artistId",
            _ => "seriesId",
        }
    }

    pub fn queue(&self, paging: &Paging) -> Get<Page<QueueItem>> {
        let unknown = match self.app {
            model::AppType::Radarr => "includeUnknownMovieItems",
            model::AppType::Lidarr => "includeUnknownArtistItems",
            _ => "includeUnknownSeriesItems",
        };
        let get = paging.apply(self.get("queue", ttl::QUEUE));
        self.with_items(get).query(unknown, true)
    }

    /// The downloads of one movie, series or artist.
    pub fn queue_of(&self, item: i64) -> Get<List<QueueItem>> {
        let get = self.get("queue/details", ttl::QUEUE);
        self.with_items(get).query(self.item_name(), item)
    }

    pub fn queue_summary(&self) -> Get<QueueSummary> {
        self.get("queue/status", ttl::QUEUE)
    }

    pub fn remove_download(&self, item: &QueueItem, how: QueueRemoval) -> Write {
        how.apply(self.write(
            model::Method::Delete,
            &format!("queue/{}", item.id),
            format!("Remove {} from the queue", item.title),
            &["queue", "blocklist", "history"],
        ))
    }

    pub fn remove_downloads(&self, ids: &[i64], how: QueueRemoval) -> Write {
        let write = how.apply(self.write(
            model::Method::Delete,
            "queue/bulk",
            format!("Remove {} downloads from the queue", ids.len()),
            &["queue", "blocklist", "history"],
        ));
        with_body(write, &json!({ "ids": ids }))
    }

    /// Downloads an item that waits for its delay.
    pub fn grab_delayed(&self, ids: &[i64]) -> Write {
        let write = self.write(
            model::Method::Post,
            "queue/grab/bulk",
            "Grab delayed downloads",
            &["queue"],
        );
        with_body(write.now_only(), &json!({ "ids": ids }))
    }

    /// `event` is the number the application gives an event kind, see [`EventKind::number`].
    pub fn history(&self, paging: &Paging, event: Option<i64>) -> Get<Page<HistoryItem>> {
        let get = self.with_items(paging.apply(self.get("history", ttl::QUEUE)));
        match event {
            Some(event) => get.query("eventType", event),
            None => get,
        }
    }

    /// Everything since a time in seconds since 1970.
    pub fn history_since(&self, seconds: i64) -> Get<List<HistoryItem>> {
        let get = self.get("history/since", ttl::QUEUE);
        self.with_items(get).query("date", iso(seconds))
    }

    /// The history of one movie, series or artist.
    pub fn history_of(&self, item: i64) -> Get<List<HistoryItem>> {
        let path = match self.app {
            model::AppType::Radarr => "history/movie",
            model::AppType::Lidarr => "history/artist",
            _ => "history/series",
        };
        let get = self.get(path, ttl::QUEUE).query(self.item_name(), item);
        match self.app {
            model::AppType::Radarr => get,
            _ => self.with_items(get),
        }
    }

    /// Marks a grab as failed, so that the release is blocked and another one is looked for.
    pub fn mark_failed(&self, item: &HistoryItem) -> Write {
        self.write(
            model::Method::Post,
            &format!("history/failed/{}", item.id),
            format!("Mark {} as failed", item.source_title),
            &["history", "blocklist", "queue"],
        )
    }

    pub fn blocklist(&self, paging: &Paging) -> Get<Page<BlocklistItem>> {
        paging.apply(self.get("blocklist", ttl::SETTINGS))
    }

    pub fn unblock(&self, ids: &[i64]) -> Write {
        let write = self.write(
            model::Method::Delete,
            "blocklist/bulk",
            match ids.len() {
                1 => "Remove a release from the blocklist".to_owned(),
                count => format!("Remove {count} releases from the blocklist"),
            },
            &["blocklist"],
        );
        with_body(write, &json!({ "ids": ids }))
    }

    /// Asks every indexer, which can take a minute.
    pub fn releases(&self, wanted: Wanted) -> Get<List<Release>> {
        let get = self.get("release", ttl::SEARCH);
        match wanted {
            Wanted::Movie(id) => get.query("movieId", id),
            Wanted::Episode(id) => get.query("episodeId", id),
            Wanted::Season { series, season } => {
                get.query("seriesId", series).query("seasonNumber", season)
            }
            Wanted::Album { artist, album } => {
                get.query("artistId", artist).query("albumId", album)
            }
            Wanted::Artist(id) => get.query("artistId", id),
        }
    }

    pub fn grab(&self, release: &Release) -> Write {
        let write = self.write(
            model::Method::Post,
            "release",
            format!("Grab {}", release.title),
            &["queue", "history"],
        );
        with_body(write.now_only(), release)
    }

    /// Hands a release from elsewhere to the server, which then decides on it.
    pub fn push_release(
        &self,
        title: &str,
        download_url: &str,
        protocol: &DownloadProtocol,
        published: &str,
    ) -> Write<Value> {
        let write = self.write(
            model::Method::Post,
            "release/push",
            format!("Push {title}"),
            &["queue", "history"],
        );
        let body = json!({
            "title": title,
            "downloadUrl": download_url,
            "protocol": protocol,
            "publishDate": published,
        });
        with_body(write.now_only(), &body)
    }

    pub fn import_candidates(&self, source: &ImportSource) -> Get<List<ImportCandidate>> {
        let mut get = self
            .get("manualimport", std::time::Duration::ZERO)
            .query("filterExistingFiles", !source.replace_existing);
        if let Some(folder) = &source.folder {
            get = get.query("folder", folder);
        }
        if let Some(id) = &source.download_id {
            get = get.query("downloadId", id);
        }
        if let Some(item) = source.item {
            get = get.query(self.item_name(), item);
        }
        if let Some(season) = source.season {
            get = get.query("seasonNumber", season);
        }
        if self.app == model::AppType::Lidarr {
            get = get.query("replaceExistingFiles", source.replace_existing);
        }
        get
    }

    /// Lets the server judge changed choices again. It imports nothing.
    pub fn check_import(&self, choices: &[ImportChoice]) -> Write<Option<List<ImportCandidate>>> {
        let path = "manualimport";
        let write = self.write(model::Method::Post, path, "Check import", &[]);
        with_body(write.now_only(), &choices)
    }

    /// Imports files. The command takes each file with the ids it belongs to.
    pub fn import(&self, choices: &[ImportChoice], mode: ImportMode) -> Write<Command> {
        let mode = match mode {
            ImportMode::Auto => "auto",
            ImportMode::Move => "move",
            ImportMode::Copy => "copy",
        };
        self.command(
            "ManualImport",
            json!({ "files": choices, "importMode": mode }),
            &format!("Import {} files", choices.len()),
        )
        .invalidates(self.path("queue"))
        .invalidates(self.path("history"))
        .now_only()
    }

    /// What the server makes of a release title.
    pub fn parse(&self, title: &str) -> Get<Parse> {
        self.get("parse", ttl::SETTINGS).query("title", title)
    }
}

impl From<&ImportCandidate> for ImportChoice {
    /// The server's own proposal, for the user to change.
    fn from(from: &ImportCandidate) -> Self {
        let id = |id: i64| (id != 0).then_some(id);
        Self {
            id: id(from.id),
            path: Some(from.path.clone()),
            movie_id: from.movie.as_ref().and_then(|movie| id(movie.id)),
            series_id: from.series.as_ref().and_then(|series| id(series.id)),
            season_number: from.season_number,
            episode_ids: from.episodes.iter().map(|episode| episode.id).collect(),
            artist_id: from.artist.as_ref().and_then(|artist| id(artist.id)),
            album_id: from.album.as_ref().and_then(|album| id(album.id)),
            album_release_id: id(from.album_release_id),
            track_ids: from.tracks.iter().map(|track| track.id).collect(),
            quality: from.quality.clone(),
            languages: (!from.languages.is_empty()).then(|| from.languages.clone()),
            release_group: Some(from.release_group.clone()).filter(|group| !group.is_empty()),
            download_id: Some(from.download_id.clone()).filter(|id| !id.is_empty()),
            indexer_flags: id(from.indexer_flags),
            release_type: (!from.release_type.is_unset()).then(|| from.release_type.clone()),
            disable_release_switching: from.disable_release_switching.then_some(true),
            ..Self::default()
        }
    }
}

impl EventKind {
    /// The number that filters the history of `app` by this kind.
    pub fn number(&self, app: model::AppType) -> Option<i64> {
        use EventKind::*;
        use model::AppType::*;
        Some(match (app, self) {
            (Radarr | Sonarr | Lidarr, Grabbed) | (Prowlarr, ReleaseGrabbed) => 1,
            (Sonarr, SeriesFolderImported) | (Lidarr, ArtistFolderImported) => 2,
            (Prowlarr, IndexerQuery) => 2,
            (Radarr | Sonarr, DownloadFolderImported) | (Lidarr, TrackFileImported) => 3,
            (Prowlarr, IndexerRss) => 3,
            (Radarr | Sonarr | Lidarr, DownloadFailed) | (Prowlarr, IndexerAuth) => 4,
            (Sonarr, EpisodeFileDeleted) | (Lidarr, TrackFileDeleted) => 5,
            (Prowlarr, IndexerInfo) => 5,
            (Radarr, MovieFileDeleted) | (Sonarr, EpisodeFileRenamed) => 6,
            (Lidarr, TrackFileRenamed) => 6,
            (Radarr, MovieFolderImported) | (Sonarr, DownloadIgnored) => 7,
            (Lidarr, AlbumImportIncomplete) => 7,
            (Radarr, MovieFileRenamed) | (Lidarr, DownloadImported) => 8,
            (Radarr, DownloadIgnored) | (Lidarr, TrackFileRetagged) => 9,
            (Lidarr, DownloadIgnored) => 10,
            _ => return None,
        })
    }
}
