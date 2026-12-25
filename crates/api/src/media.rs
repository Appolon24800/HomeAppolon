//! Types that movies, series and music have in common.

use crate::prelude::*;

names! {
    TitleSource {
        Tmdb = "tmdb",
        Mappings = "mappings",
        User = "user",
        Indexer = "indexer",
    }
    CoverType {
        Unknown = "unknown",
        Poster = "poster",
        Banner = "banner",
        Fanart = "fanart",
        Screenshot = "screenshot",
        Headshot = "headshot",
        Clearlogo = "clearlogo",
        Cover = "cover",
        Disc = "disc",
        Logo = "logo",
    }
    Monitor {
        MovieOnly = "movieOnly",
        MovieAndCollection = "movieAndCollection",
        None = "none",
        Unknown = "unknown",
        All = "all",
        Future = "future",
        Missing = "missing",
        Existing = "existing",
        FirstSeason = "firstSeason",
        LastSeason = "lastSeason",
        LatestSeason = "latestSeason",
        Pilot = "pilot",
        Recent = "recent",
        MonitorSpecials = "monitorSpecials",
        UnmonitorSpecials = "unmonitorSpecials",
        Skip = "skip",
        Latest = "latest",
        First = "first",
        SpecificAlbum = "specificAlbum",
        EntireArtist = "entireArtist",
    }
    MonitorNew {
        All = "all",
        None = "none",
        New = "new",
    }
    RatingKind {
        User = "user",
        Critic = "critic",
    }
}

record! {
    Cover {
        cover_type: CoverType,
        url: String,
        remote_url: String,
        extension: String,
    }
    Ratings {
        imdb: Option<RatingChild>,
        tmdb: Option<RatingChild>,
        metacritic: Option<RatingChild>,
        rotten_tomatoes: Option<RatingChild>,
        trakt: Option<RatingChild>,
        votes: i64,
        value: f64,
    }
    RatingChild {
        votes: i64,
        value: f64,
        kind("type"): RatingKind,
    }
    MediaInfo {
        id: i64,
        audio_bitrate: Value,
        audio_channels: f64,
        audio_codec: String,
        audio_languages: String,
        audio_stream_count: i64,
        video_bit_depth: i64,
        video_bitrate: i64,
        video_codec: String,
        video_fps: f64,
        video_dynamic_range: String,
        video_dynamic_range_type: String,
        resolution: String,
        run_time: String,
        scan_type: String,
        subtitles: String,
        audio_bit_rate: String,
        audio_bits: String,
        audio_sample_rate: String,
    }
    AlternativeTitle {
        id: i64,
        source_type: TitleSource,
        movie_metadata_id: i64,
        title: String,
        clean_title: String,
        season_number: Option<i64>,
        scene_season_number: Option<i64>,
        scene_origin: String,
        comment: String,
    }
}
