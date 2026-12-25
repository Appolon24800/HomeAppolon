//! The settings pages that hold one object each.

use crate::prelude::*;

names! {
    Authentication {
        None = "none",
        Basic = "basic",
        Forms = "forms",
        External = "external",
        Oidc = "oidc",
    }
    AuthenticationRequired {
        Enabled = "enabled",
        DisabledForLocalAddresses = "disabledForLocalAddresses",
        DisabledForLocalhost = "disabledForLocalhost",
    }
    CertificateValidation {
        Enabled = "enabled",
        DisabledForLocalAddresses = "disabledForLocalAddresses",
        Disabled = "disabled",
    }
    ProxyKind {
        Http = "http",
        Socks4 = "socks4",
        Socks5 = "socks5",
    }
    ProperDownloads {
        PreferAndUpgrade = "preferAndUpgrade",
        DoNotUpgrade = "doNotUpgrade",
        DoNotPrefer = "doNotPrefer",
    }
    FileDate {
        None = "none",
        Cinemas = "cinemas",
        Release = "release",
        LocalAirDate = "localAirDate",
        UtcAirDate = "utcAirDate",
        AlbumReleaseDate = "albumReleaseDate",
    }
    RescanAfterRefresh {
        Always = "always",
        AfterManual = "afterManual",
        Never = "never",
    }
    EpisodeTitleRequired {
        Always = "always",
        BulkSeasonReleases = "bulkSeasonReleases",
        Never = "never",
    }
    SeasonPackUpgrade {
        All = "all",
        Threshold = "threshold",
        Any = "any",
    }
    AllowFingerprinting {
        Never = "never",
        NewFiles = "newFiles",
        AllFiles = "allFiles",
    }
    ListSyncLevel {
        Disabled = "disabled",
        LogOnly = "logOnly",
        KeepAndUnmonitor = "keepAndUnmonitor",
        KeepAndTag = "keepAndTag",
    }
    RuntimeFormat {
        HoursMinutes = "hoursMinutes",
        Minutes = "minutes",
    }
    WriteAudioTags {
        No = "no",
        NewFiles = "newFiles",
        AllFiles = "allFiles",
        Sync = "sync",
    }
    Country {
        Au = "au",
        Br = "br",
        Ca = "ca",
        Fr = "fr",
        De = "de",
        Gb = "gb",
        In = "in",
        Ie = "ie",
        It = "it",
        Nz = "nz",
        Ro = "ro",
        Es = "es",
        Us = "us",
    }
}

record! {
    HostConfig {
        id: i64,
        bind_address: String,
        port: i64,
        ssl_port: i64,
        enable_ssl: bool,
        launch_browser: bool,
        authentication_method: Authentication,
        authentication_required: AuthenticationRequired,
        allowed_hosts: String,
        analytics_enabled: bool,
        username: String,
        password: String,
        password_confirmation: String,
        oidc_authority: String,
        oidc_client_id: String,
        oidc_client_secret: String,
        oidc_user_identifier: String,
        oidc_scopes: String,
        log_level: String,
        log_size_limit: i64,
        console_log_level: String,
        branch: String,
        api_key: String,
        ssl_cert_path: String,
        ssl_key_path: String,
        ssl_cert_password: String,
        url_base: String,
        trusted_networks: String,
        instance_name: String,
        application_url: String,
        update_automatically: bool,
        update_mechanism: UpdateMechanism,
        update_script_path: String,
        proxy_enabled: bool,
        proxy_type: ProxyKind,
        proxy_hostname: String,
        proxy_port: i64,
        proxy_username: String,
        proxy_password: String,
        proxy_bypass_filter: String,
        proxy_bypass_local_addresses: bool,
        certificate_validation: CertificateValidation,
        backup_folder: String,
        backup_interval: i64,
        backup_retention: i64,
        trust_cgnat_ip_addresses: bool,
        history_cleanup_days: i64,
    }
    UiConfig {
        id: i64,
        first_day_of_week: i64,
        calendar_week_column_header: String,
        movie_runtime_format: RuntimeFormat,
        short_date_format: String,
        long_date_format: String,
        time_format: String,
        show_relative_dates: bool,
        enable_color_impaired_mode: bool,
        movie_info_language: i64,
        ui_language: Value,
        theme: String,
        time_zone: String,
        expand_album_by_default: bool,
        expand_single_by_default: bool,
        expand_ep_by_default("expandEPByDefault"): bool,
        expand_broadcast_by_default: bool,
        expand_other_by_default: bool,
    }
    NamingConfig {
        id: i64,
        rename_movies: bool,
        replace_illegal_characters: bool,
        colon_replacement_format: Value,
        standard_movie_format: String,
        movie_folder_format: String,
        rename_episodes: bool,
        custom_colon_replacement_format: String,
        multi_episode_style: i64,
        standard_episode_format: String,
        daily_episode_format: String,
        anime_episode_format: String,
        series_folder_format: String,
        season_folder_format: String,
        specials_folder_format: String,
        rename_tracks: bool,
        standard_track_format: String,
        multi_disc_track_format: String,
        artist_folder_format: String,
        include_artist_name: bool,
        include_album_title: bool,
        include_quality: bool,
        replace_spaces: bool,
        separator: String,
        number_style: String,
    }
    MediaManagementConfig {
        id: i64,
        auto_unmonitor_previously_downloaded_movies: bool,
        recycle_bin: String,
        recycle_bin_cleanup_days: i64,
        download_propers_and_repacks: ProperDownloads,
        create_empty_movie_folders: bool,
        delete_empty_folders: bool,
        file_date: FileDate,
        rescan_after_refresh: RescanAfterRefresh,
        auto_rename_folders: bool,
        paths_default_static: bool,
        set_permissions_linux: bool,
        chmod_folder: String,
        chown_group: String,
        skip_free_space_check_when_importing: bool,
        minimum_free_space_when_importing: i64,
        copy_using_hardlinks: bool,
        use_script_import: bool,
        script_import_path: String,
        import_extra_files: bool,
        extra_file_extensions: String,
        enable_media_info: bool,
        auto_unmonitor_previously_downloaded_episodes: bool,
        create_empty_series_folders: bool,
        episode_title_required: EpisodeTitleRequired,
        skip_free_space_check_when_grabbing: bool,
        user_rejected_extensions: String,
        season_pack_upgrade: SeasonPackUpgrade,
        season_pack_upgrade_threshold: f64,
        auto_unmonitor_previously_downloaded_tracks: bool,
        create_empty_artist_folders: bool,
        watch_library_for_changes: bool,
        allow_fingerprinting: AllowFingerprinting,
    }
    IndexerConfig {
        id: i64,
        minimum_age: i64,
        maximum_size: i64,
        retention: i64,
        rss_sync_interval: i64,
        prefer_indexer_flags: bool,
        availability_delay: i64,
        allow_hardcoded_subs: bool,
        whitelisted_hardcoded_subs: String,
    }
    DownloadClientConfig {
        id: i64,
        download_client_working_folders: String,
        enable_completed_download_handling: bool,
        check_for_finished_download_interval: i64,
        auto_redownload_failed: bool,
        auto_redownload_failed_from_interactive_search: bool,
    }
    ImportListConfig {
        id: i64,
        list_sync_level: ListSyncLevel,
        list_sync_tag: i64,
    }
    MetadataConfig {
        id: i64,
        certification_country: Country,
    }
    MetadataProviderConfig {
        id: i64,
        metadata_source: String,
        write_audio_tags: WriteAudioTags,
        scrub_audio_tags: bool,
        embed_cover_art: bool,
    }
    DevelopmentConfig {
        id: i64,
        console_log_level: String,
        log_sql: bool,
        log_indexer_response: bool,
        log_rotate: i64,
        filter_sentry_events: bool,
    }
}

/// A settings page.
pub trait Config: serde::Serialize + serde::de::DeserializeOwned {
    const PATH: &'static str;
    const NAME: &'static str;

    fn id(&self) -> i64;
}

macro_rules! configs {
    ($($name:ident, $path:literal, $noun:literal;)*) => {$(
        impl Config for $name {
            const PATH: &'static str = $path;
            const NAME: &'static str = $noun;
            fn id(&self) -> i64 {
                self.id
            }
        }
    )*};
}

configs! {
    HostConfig, "config/host", "general settings";
    UiConfig, "config/ui", "interface settings";
    NamingConfig, "config/naming", "naming settings";
    MediaManagementConfig, "config/mediamanagement", "media management settings";
    IndexerConfig, "config/indexer", "indexer settings";
    DownloadClientConfig, "config/downloadclient", "download client settings";
    ImportListConfig, "config/importlist", "import list settings";
    MetadataConfig, "config/metadata", "metadata settings";
    MetadataProviderConfig, "config/metadataprovider", "metadata settings";
    DevelopmentConfig, "config/development", "development settings";
}

impl Arr {
    pub fn config<T: Config>(&self) -> Get<T> {
        self.get(T::PATH, ttl::SETTINGS)
    }

    pub fn save_config<T: Config>(&self, config: &T) -> Write<T> {
        let write = self.write(
            model::Method::Put,
            &format!("{}/{}", T::PATH, config.id()),
            format!("Save {}", T::NAME),
            &[T::PATH],
        );
        with_body(write, config)
    }

    /// File and folder names as these settings would write them, by example.
    pub fn naming_examples(&self, config: &NamingConfig) -> Get<BTreeMap<String, Value>> {
        let mut get = self.get("config/naming/examples", ttl::SETTINGS);
        if let Ok(Value::Object(fields)) = serde_json::to_value(config) {
            for (name, value) in fields {
                match value {
                    Value::Null | Value::Object(_) | Value::Array(_) => {}
                    Value::String(text) => get = get.query(&name, text),
                    other => get = get.query(&name, other),
                }
            }
        }
        get
    }
}
