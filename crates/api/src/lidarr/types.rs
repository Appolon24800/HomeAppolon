//! What this application calls its own.

use crate::prelude::*;

names! {
    ArtistStatus {
        Continuing = "continuing",
        Ended = "ended",
        Deleted = "deleted",
    }
    AlbumAdd {
        Automatic = "automatic",
        Manual = "manual",
    }
}

record! {
    Artist {
        id: i64,
        status: ArtistStatus,
        ended: bool,
        artist_name: String,
        foreign_artist_id: String,
        mb_id: String,
        tadb_id: i64,
        discogs_id: i64,
        all_music_id: String,
        overview: String,
        artist_type: String,
        disambiguation: String,
        links: Vec<Link>,
        next_album: Option<Box<Album>>,
        last_album: Option<Box<Album>>,
        images: Vec<Cover>,
        members: Vec<Member>,
        remote_poster: String,
        path: String,
        quality_profile_id: i64,
        metadata_profile_id: i64,
        monitored: bool,
        monitor_new_items: MonitorNew,
        root_folder_path: String,
        folder: String,
        genres: Vec<String>,
        clean_name: String,
        sort_name: String,
        tags: Vec<i64>,
        added: When,
        add_options: Option<AddArtistOptions>,
        ratings: Option<Ratings>,
        statistics: Option<ArtistStatistics>,
    }
    ArtistStatistics {
        album_count: i64,
        track_file_count: i64,
        track_count: i64,
        total_track_count: i64,
        size_on_disk: i64,
        percent_of_tracks: f64,
    }
    AddArtistOptions {
        monitor: Monitor,
        albums_to_monitor: Vec<String>,
        monitored: bool,
        search_for_missing_albums: bool,
    }
    Member {
        name: String,
        instrument: String,
        images: Vec<Cover>,
    }
    Link {
        url: String,
        name: String,
    }
    Album {
        id: i64,
        title: String,
        disambiguation: String,
        overview: String,
        artist_id: i64,
        foreign_album_id: String,
        monitored: bool,
        any_release_ok: bool,
        profile_id: i64,
        duration: i64,
        album_type: String,
        secondary_types: Vec<String>,
        medium_count: i64,
        ratings: Option<Ratings>,
        release_date: When,
        releases: Vec<AlbumRelease>,
        genres: Vec<String>,
        media: Vec<Medium>,
        artist: Option<Box<Artist>>,
        images: Vec<Cover>,
        links: Vec<Link>,
        last_search_time: When,
        statistics: Option<AlbumStatistics>,
        add_options: Option<AddAlbumOptions>,
        remote_cover: String,
    }
    AlbumStatistics {
        track_file_count: i64,
        track_count: i64,
        total_track_count: i64,
        size_on_disk: i64,
        percent_of_tracks: f64,
    }
    AddAlbumOptions {
        add_type: AlbumAdd,
        search_for_new_album: bool,
    }
    AlbumRelease {
        id: i64,
        album_id: i64,
        foreign_release_id: String,
        title: String,
        status: String,
        duration: i64,
        track_count: i64,
        media: Vec<Medium>,
        medium_count: i64,
        disambiguation: String,
        country: Vec<String>,
        label: Vec<String>,
        format: String,
        monitored: bool,
    }
    Medium {
        medium_number: i64,
        medium_name: String,
        medium_format: String,
    }
    Track {
        id: i64,
        artist_id: i64,
        foreign_track_id: String,
        foreign_recording_id: String,
        track_file_id: i64,
        album_id: i64,
        absolute_track_number: i64,
        track_number: String,
        title: String,
        duration: i64,
        track_file: Option<Box<TrackFile>>,
        medium_number: i64,
        has_file: bool,
        artist: Option<Box<Artist>>,
        ratings: Option<Ratings>,
    }
    TrackFile {
        id: i64,
        artist_id: i64,
        album_id: i64,
        path: String,
        size: i64,
        date_added: When,
        scene_name: String,
        release_group: String,
        quality: Option<QualityModel>,
        quality_weight: i64,
        custom_formats: Vec<CustomFormat>,
        custom_format_score: i64,
        indexer_flags: i64,
        media_info: Option<MediaInfo>,
        quality_cutoff_not_met: bool,
        audio_tags: Option<Box<ParsedTrackInfo>>,
    }
    TrackFileList {
        track_file_ids: Vec<i64>,
        quality: Option<QualityModel>,
        scene_name: Option<String>,
        release_group: Option<String>,
    }
    ArtistEditor {
        artist_ids: Vec<i64>,
        monitored: Option<bool>,
        monitor_new_items: Option<MonitorNew>,
        quality_profile_id: Option<i64>,
        metadata_profile_id: Option<i64>,
        root_folder_path: Option<String>,
        tags: Option<Vec<i64>>,
        apply_tags: Option<ApplyTags>,
        move_files: Option<bool>,
        delete_files: Option<bool>,
        add_import_list_exclusion: Option<bool>,
    }
    AlbumStudio {
        artist: Vec<AlbumStudioArtist>,
        monitoring_options: Option<MonitoringOptions>,
        monitor_new_items: MonitorNew,
    }
    AlbumStudioArtist {
        id: i64,
        monitored: bool,
        albums: Vec<Album>,
    }
    AlbumsMonitored {
        album_ids: Vec<i64>,
        monitored: bool,
    }
    RenameTrack {
        id: i64,
        artist_id: i64,
        album_id: i64,
        track_numbers: Vec<i64>,
        track_file_id: i64,
        existing_path: String,
        new_path: String,
    }
    RetagTrack {
        id: i64,
        artist_id: i64,
        album_id: i64,
        track_numbers: Vec<i64>,
        track_file_id: i64,
        path: String,
        changes: Vec<TagDifference>,
    }
    TagDifference {
        field: String,
        old_value: String,
        new_value: String,
    }
    SearchHit {
        id: i64,
        foreign_id: String,
        artist: Option<Box<Artist>>,
        album: Option<Box<Album>>,
    }
    ParsedAlbumInfo {
        release_title: String,
        album_title: String,
        artist_name: String,
        album_type: String,
        artist_title_info: Option<ArtistTitleInfo>,
        quality: Option<QualityModel>,
        release_date: When,
        discography: bool,
        discography_start: i64,
        discography_end: i64,
        release_group: String,
        release_hash: String,
        release_version: String,
    }
    ArtistTitleInfo {
        title: String,
        title_without_year: String,
        year: i64,
    }
    ParsedTrackInfo {
        title: String,
        clean_title: String,
        artist_title: String,
        album_title: String,
        artist_title_info: Option<ArtistTitleInfo>,
        artist_mb_id("artistMBId"): String,
        album_mb_id("albumMBId"): String,
        release_mb_id("releaseMBId"): String,
        recording_mb_id("recordingMBId"): String,
        track_mb_id("trackMBId"): String,
        disc_number: i64,
        disc_count: i64,
        country: Option<IsoCountry>,
        year: i64,
        label: String,
        catalog_number: String,
        disambiguation: String,
        duration: String,
        quality: Option<QualityModel>,
        media_info: Option<MediaInfoModel>,
        track_numbers: Vec<i64>,
        release_group: String,
        release_hash: String,
    }
    IsoCountry {
        two_letter_code: String,
        name: String,
    }
    MediaInfoModel {
        audio_format: String,
        audio_bitrate: i64,
        audio_channels: i64,
        audio_bits: i64,
        audio_sample_rate: i64,
    }
}
