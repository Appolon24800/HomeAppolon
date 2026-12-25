//! What this application calls its own.

use crate::prelude::*;

names! {
    SeriesStatus {
        Continuing = "continuing",
        Ended = "ended",
        Upcoming = "upcoming",
        Deleted = "deleted",
    }
    SeriesType {
        Standard = "standard",
        Daily = "daily",
        Anime = "anime",
    }
    ReleaseType {
        Unknown = "unknown",
        SingleEpisode = "singleEpisode",
        MultiEpisode = "multiEpisode",
        SeasonPack = "seasonPack",
    }
}

record! {
    Series {
        id: i64,
        title: String,
        alternate_titles: Vec<AlternativeTitle>,
        sort_title: String,
        status: SeriesStatus,
        ended: bool,
        profile_name: String,
        overview: String,
        next_airing: When,
        previous_airing: When,
        network: String,
        air_time: String,
        images: Vec<Cover>,
        language: Option<Language>,
        original_language: Option<Language>,
        remote_poster: String,
        season_type: String,
        seasons: Vec<Season>,
        season_types: Vec<SeasonType>,
        translations: Vec<SeriesTranslation>,
        year: i64,
        path: String,
        pending_path: String,
        quality_profile_id: i64,
        season_folder: bool,
        monitored: bool,
        monitor_new_items: MonitorNew,
        use_scene_numbering: bool,
        runtime: i64,
        tvdb_id: i64,
        tv_rage_id: i64,
        tv_maze_id: i64,
        tmdb_id: i64,
        first_aired: When,
        last_aired: When,
        series_type: SeriesType,
        clean_title: String,
        original_title: String,
        clean_original_title: String,
        imdb_id: String,
        title_slug: String,
        root_folder_path: String,
        folder: String,
        folders: Vec<SeriesFolder>,
        certification: String,
        genres: Vec<String>,
        tags: Vec<i64>,
        added: When,
        add_options: Option<AddSeriesOptions>,
        ratings: Option<Ratings>,
        statistics: Option<SeriesStatistics>,
        episodes_changed: bool,
        language_profile_id: i64,
    }
    AddSeriesOptions {
        ignore_episodes_with_files: bool,
        ignore_episodes_without_files: bool,
        monitor: Monitor,
        search_for_missing_episodes: bool,
        search_for_cutoff_unmet_episodes: bool,
    }
    SeriesStatistics {
        season_count: i64,
        episode_file_count: i64,
        episode_count: i64,
        total_episode_count: i64,
        size_on_disk: i64,
        release_groups: Vec<String>,
        percent_of_episodes: f64,
    }
    SeriesTranslation {
        language: Option<Language>,
        title: String,
        overview: String,
    }
    SeriesFolder {
        language: Option<Language>,
        folder: String,
    }
    Season {
        season_number: Option<i64>,
        monitored: bool,
        title: String,
        statistics: Option<SeasonStatistics>,
        images: Vec<Cover>,
    }
    SeasonStatistics {
        next_airing: When,
        previous_airing: When,
        episode_file_count: i64,
        episode_count: i64,
        total_episode_count: i64,
        size_on_disk: i64,
        release_groups: Vec<String>,
        percent_of_episodes: f64,
    }
    SeasonType {
        name: String,
        kind("type"): String,
        season_numbers: Vec<i64>,
        episode_count: i64,
    }
    Episode {
        id: i64,
        series_id: i64,
        tvdb_id: i64,
        episode_file_id: i64,
        season_number: Option<i64>,
        episode_number: i64,
        title: String,
        air_date: When,
        air_date_utc: When,
        last_search_time: When,
        runtime: i64,
        finale_type: String,
        overview: String,
        episode_file: Option<Box<EpisodeFile>>,
        has_file: bool,
        monitored: bool,
        absolute_episode_number: Option<i64>,
        scene_absolute_episode_number: Option<i64>,
        scene_episode_number: Option<i64>,
        scene_season_number: Option<i64>,
        unverified_scene_numbering: bool,
        series: Option<Box<Series>>,
        images: Vec<Cover>,
    }
    EpisodeFile {
        id: i64,
        series_id: i64,
        season_number: Option<i64>,
        relative_path: String,
        path: String,
        size: i64,
        date_added: When,
        scene_name: String,
        release_group: String,
        languages: Vec<Language>,
        quality: Option<QualityModel>,
        custom_formats: Vec<CustomFormat>,
        custom_format_score: i64,
        indexer_flags: i64,
        release_type: ReleaseType,
        media_info: Option<MediaInfo>,
        quality_cutoff_not_met: bool,
    }
    EpisodeFileList {
        episode_file_ids: Vec<i64>,
        languages: Option<Vec<Language>>,
        quality: Option<QualityModel>,
        scene_name: Option<String>,
        release_group: Option<String>,
    }
    EpisodesMonitored {
        episode_ids: Vec<i64>,
        monitored: bool,
    }
    SeriesEditor {
        series_ids: Vec<i64>,
        monitored: Option<bool>,
        monitor_new_items: Option<MonitorNew>,
        quality_profile_id: Option<i64>,
        language: Option<Language>,
        series_type: Option<SeriesType>,
        season_folder: Option<bool>,
        root_folder_path: Option<String>,
        tags: Option<Vec<i64>>,
        apply_tags: Option<ApplyTags>,
        move_files: Option<bool>,
        delete_files: Option<bool>,
        add_import_list_exclusion: Option<bool>,
    }
    SeasonPass {
        series: Vec<SeasonPassSeries>,
        monitoring_options: Option<MonitoringOptions>,
    }
    SeasonPassSeries {
        id: i64,
        monitored: bool,
        seasons: Vec<Season>,
    }
    MonitoringOptions {
        ignore_episodes_with_files: bool,
        ignore_episodes_without_files: bool,
        monitor: Monitor,
        albums_to_monitor: Vec<String>,
        monitored: bool,
    }
    RenameEpisode {
        id: i64,
        series_id: i64,
        season_number: Option<i64>,
        episode_numbers: Vec<i64>,
        episode_file_id: i64,
        existing_path: String,
        new_path: String,
    }
    ParsedEpisodeInfo {
        release_title: String,
        series_title: String,
        series_title_info: Option<SeriesTitleInfo>,
        quality: Option<QualityModel>,
        season_numbers: Vec<i64>,
        season_number: Option<i64>,
        episode_numbers: Vec<i64>,
        absolute_episode_numbers: Vec<i64>,
        special_absolute_episode_numbers: Vec<f64>,
        air_date: When,
        languages: Vec<Language>,
        full_season: bool,
        is_partial_season: bool,
        is_multi_season: bool,
        is_season_extra: bool,
        is_split_episode: bool,
        is_mini_series: bool,
        special: bool,
        release_group: String,
        release_hash: String,
        season_part: i64,
        release_tokens: String,
        daily_part: i64,
        is_daily: bool,
        is_absolute_numbering: bool,
        is_possible_special_episode: bool,
        is_possible_scene_season_special: bool,
        release_type: ReleaseType,
    }
    SeriesTitleInfo {
        title: String,
        title_without_year: String,
        year: i64,
        all_titles: Vec<String>,
    }
}
