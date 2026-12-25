//! Qualities, languages, custom formats, tags, folders and the profiles built from them.

use crate::prelude::*;

names! {
    QualitySource {
        Unknown = "unknown",
        Cam = "cam",
        Telesync = "telesync",
        Telecine = "telecine",
        Workprint = "workprint",
        Dvd = "dvd",
        Tv = "tv",
        Webdl = "webdl",
        Webrip = "webrip",
        Bluray = "bluray",
        Television = "television",
        TelevisionRaw = "televisionRaw",
        Web = "web",
        WebRip = "webRip",
        BlurayRaw = "blurayRaw",
    }
    Modifier {
        None = "none",
        Regional = "regional",
        Screener = "screener",
        Rawhd = "rawhd",
        Brdisk = "brdisk",
        Remux = "remux",
    }
}

record! {
    Quality {
        id: i64,
        name: String,
        source: QualitySource,
        resolution: i64,
        modifier: Modifier,
    }
    Revision {
        version: i64,
        real: i64,
        is_repack: bool,
    }
    QualityModel {
        quality: Option<Quality>,
        revision: Option<Revision>,
    }
    QualityDefinition {
        id: i64,
        quality: Option<Quality>,
        title: String,
        weight: i64,
        min_size: Option<f64>,
        max_size: Option<f64>,
        preferred_size: Option<f64>,
    }
    QualityDefinitionLimits {
        min: i64,
        max: i64,
    }
    QualityItem {
        id: i64,
        name: String,
        quality: Option<Quality>,
        items: Vec<QualityItem>,
        allowed: bool,
        min_size: Option<f64>,
        max_size: Option<f64>,
        preferred_size: Option<f64>,
    }
    FormatScore {
        id: i64,
        format: i64,
        name: String,
        score: i64,
    }
    QualityProfile {
        id: i64,
        name: String,
        upgrade_allowed: bool,
        cutoff: i64,
        items: Vec<QualityItem>,
        min_format_score: i64,
        cutoff_format_score: i64,
        min_upgrade_format_score: i64,
        format_items: Vec<FormatScore>,
        language: Option<Language>,
    }
    CustomFormat {
        id: i64,
        name: String,
        include_custom_format_when_renaming: bool,
        specifications: Vec<Specification>,
    }
    Specification {
        id: i64,
        name: String,
        implementation: String,
        implementation_name: String,
        info_link: String,
        negate: bool,
        required: bool,
        fields: Vec<ProviderField>,
        presets: Vec<Specification>,
    }
    AutoTagging {
        id: i64,
        name: String,
        remove_tags_automatically: bool,
        tags: Vec<i64>,
        specifications: Vec<Specification>,
    }
    DelayProfile {
        id: i64,
        enable_usenet: bool,
        enable_torrent: bool,
        preferred_protocol: DownloadProtocol,
        usenet_delay: i64,
        torrent_delay: i64,
        bypass_if_highest_quality: bool,
        bypass_if_above_custom_format_score: bool,
        minimum_custom_format_score: i64,
        order: i64,
        tags: Vec<i64>,
    }
    ReleaseProfile {
        id: i64,
        name: String,
        enabled: bool,
        required: Value,
        ignored: Value,
        indexer_id: i64,
        tags: Vec<i64>,
        air_date_restriction: bool,
        air_date_grace_period: i64,
        allow_season_pack_without_all_episodes_aired: bool,
        excluded_tags: Vec<i64>,
    }
    Language {
        id: i64,
        name: String,
        name_lower: String,
    }
    LanguageProfile {
        id: i64,
        name: String,
        upgrade_allowed: bool,
        cutoff: Option<Language>,
        languages: Vec<LanguageProfileItem>,
    }
    LanguageProfileItem {
        id: i64,
        language: Option<Language>,
        allowed: bool,
    }
    Tag {
        id: i64,
        label: String,
    }
    TagDetails {
        id: i64,
        label: String,
        delay_profile_ids: Vec<i64>,
        import_list_ids: Vec<i64>,
        notification_ids: Vec<i64>,
        release_profile_ids: Vec<i64>,
        indexer_ids: Vec<i64>,
        download_client_ids: Vec<i64>,
        auto_tag_ids: Vec<i64>,
        movie_ids: Vec<i64>,
        restriction_ids: Vec<i64>,
        excluded_release_profile_ids: Vec<i64>,
        series_ids: Vec<i64>,
        artist_ids: Vec<i64>,
        indexer_proxy_ids: Vec<i64>,
        application_ids: Vec<i64>,
    }
    RootFolder {
        id: i64,
        path: String,
        accessible: bool,
        free_space: i64,
        unmapped_folders: Vec<UnmappedFolder>,
        total_space: i64,
        name: String,
        default_metadata_profile_id: i64,
        default_quality_profile_id: i64,
        default_monitor_option: Monitor,
        default_new_item_monitor_option: MonitorNew,
        default_tags: Vec<i64>,
    }
    UnmappedFolder {
        name: String,
        path: String,
        relative_path: String,
    }
    RemotePathMapping {
        id: i64,
        host: String,
        remote_path: String,
        local_path: String,
    }
    IndexerFlag {
        id: i64,
        name: String,
        name_lower: String,
    }
    MetadataProfile {
        id: i64,
        name: String,
        primary_album_types: Vec<ProfilePrimaryAlbumTypeItem>,
        secondary_album_types: Vec<ProfileSecondaryAlbumTypeItem>,
        release_statuses: Vec<ProfileReleaseStatusItem>,
    }
    ProfilePrimaryAlbumTypeItem {
        id: i64,
        album_type: Option<PrimaryAlbumType>,
        allowed: bool,
    }
    ProfileSecondaryAlbumTypeItem {
        id: i64,
        album_type: Option<SecondaryAlbumType>,
        allowed: bool,
    }
    ProfileReleaseStatusItem {
        id: i64,
        release_status: Option<ReleaseStatus>,
        allowed: bool,
    }
    PrimaryAlbumType {
        id: i64,
        name: String,
    }
    SecondaryAlbumType {
        id: i64,
        name: String,
    }
    ReleaseStatus {
        id: i64,
        name: String,
    }
    AppProfile {
        id: i64,
        name: String,
        enable_rss: bool,
        enable_automatic_search: bool,
        enable_interactive_search: bool,
        minimum_seeders: Option<i64>,
    }
}
