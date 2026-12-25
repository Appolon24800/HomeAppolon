//! The settings of the demo servers. Lists of resources can be changed like the real ones.

use std::collections::HashMap;

use model::{AppType, Method, RawGet};
use serde_json::{Value, json};

use super::media::at;

#[derive(Default)]
pub(super) struct Store {
    /// The records of each app and path, once something asked for them.
    lists: HashMap<(AppType, String), Vec<Value>>,
    configs: HashMap<(AppType, String), Value>,
}

pub(super) fn status(app: AppType) -> Value {
    let version = match app {
        AppType::Bazarr => return json!({ "data": { "bazarr_version": "1.5.1" } }),
        AppType::Radarr => "6.1.2.10347",
        AppType::Sonarr => "4.0.16.2944",
        AppType::Lidarr => "3.1.0.4875",
        AppType::Prowlarr => "2.3.0.5236",
    };
    json!({
        "version": version, "appName": app.name(), "instanceName": app.name(), "branch": "master",
        "osName": "debian", "osVersion": "13", "isDocker": true, "runtimeVersion": "8.0.12",
        "databaseType": "sqLite", "databaseVersion": "3.46.1", "authentication": "forms",
        "startTime": at(-9, 0), "appData": "/config", "packageAuthor": "linuxserver.io"
    })
}

fn quality_profile(id: i64, name: &str) -> Value {
    let quality = |id: i64, name: &str, allowed: bool| json!({ "quality": { "id": id, "name": name }, "items": [], "allowed": allowed });
    json!({
        "id": id, "name": name, "upgradeAllowed": true, "cutoff": 7, "minFormatScore": 0, "cutoffFormatScore": 100,
        "minUpgradeFormatScore": 1, "language": { "id": 1, "name": "English" },
        "items": [
            quality(4, "HDTV-720p", false),
            { "id": 1000, "name": "WEB 1080p", "allowed": true, "items": [
                quality(3, "WEBDL-1080p", true), quality(15, "WEBRip-1080p", true)] },
            quality(7, "Bluray-1080p", true),
            quality(18, "WEBDL-2160p", id == 2)
        ],
        "formatItems": [{ "format": 1, "name": "DDP", "score": 25 }, { "format": 2, "name": "x265", "score": -50 }]
    })
}

fn metadata_profile(id: i64, name: &str) -> Value {
    json!({
        "id": id, "name": name,
        "primaryAlbumTypes": [
            { "albumType": { "id": 0, "name": "Album" }, "allowed": true }, { "albumType": { "id": 1, "name": "EP" }, "allowed": false }],
        "secondaryAlbumTypes": [
            { "albumType": { "id": 0, "name": "Studio" }, "allowed": true }, { "albumType": { "id": 6, "name": "Live" }, "allowed": false }],
        "releaseStatuses": [{ "releaseStatus": { "id": 0, "name": "Official" }, "allowed": true }]
    })
}

fn condition(kind: &str, label: &str, name: &str, value: &str) -> Value {
    json!({ "name": name, "implementation": kind, "implementationName": label, "negate": name.starts_with("Not"),
        "required": true, "fields": [{ "order": 0, "name": "value", "label": label, "type": "textbox", "value": value }] })
}

fn indexer(id: i64, name: &str, protocol: &str) -> Value {
    json!({
        "id": id, "name": name, "protocol": protocol, "enableRss": id == 1, "enableAutomaticSearch": true,
        "enableInteractiveSearch": true, "supportsRss": true, "supportsSearch": true, "priority": 25,
        "implementation": if protocol == "usenet" { "Newznab" } else { "Torznab" },
        "implementationName": if protocol == "usenet" { "Newznab" } else { "Torznab" },
        "configContract": "TorznabSettings", "tags": [],
        "fields": [
            { "order": 0, "name": "baseUrl", "label": "URL", "type": "textbox", "value": "https://indexer.example.org" },
            { "order": 1, "name": "apiPath", "label": "API path", "type": "textbox", "value": "/api", "advanced": true, "helpText": "Path to the api, usually /api" },
            { "order": 2, "name": "apiKey", "label": "API key", "type": "textbox", "value": "********", "privacy": "apiKey" },
            { "order": 3, "name": "categories", "label": "Categories", "type": "select", "value": [2000, 2040], "selectOptions": [
                { "value": 2000, "name": "Movies", "order": 0 }, { "value": 2040, "name": "Movies/HD", "order": 1 }, { "value": 2045, "name": "Movies/UHD", "order": 2 }] },
            { "order": 4, "name": "minimumSeeders", "label": "Minimum seeders", "type": "number", "value": 1, "advanced": true },
            { "order": 5, "name": "seedCriteria.seedRatio", "label": "Seed ratio", "type": "number", "isFloat": true, "helpText": "The ratio a torrent should reach before stopping. Empty uses the download client's default." }
        ]
    })
}

fn client(id: i64, name: &str, protocol: &str, enable: bool) -> Value {
    json!({
        "id": id, "name": name, "protocol": protocol, "enable": enable, "priority": 1, "implementation": name,
        "implementationName": name, "configContract": "Settings", "removeCompletedDownloads": true, "removeFailedDownloads": true, "tags": [],
        "fields": [
            { "order": 0, "name": "host", "label": "Host", "type": "textbox", "value": name.to_lowercase() },
            { "order": 1, "name": "port", "label": "Port", "type": "textbox", "value": 8080 },
            { "order": 2, "name": "useSsl", "label": "Use SSL", "type": "checkbox", "value": false, "helpText": "Use a secure connection" },
            { "order": 3, "name": "username", "label": "Username", "type": "textbox", "value": "admin" },
            { "order": 4, "name": "password", "label": "Password", "type": "password", "value": "********" }
        ]
    })
}

fn config(app: AppType, name: &str) -> Option<Value> {
    Some(match name {
        "ui" => json!({ "id": 1, "firstDayOfWeek": 1, "theme": "auto" }),
        "host" => json!({
            "id": 1, "bindAddress": "*", "port": 7878, "sslPort": 9898, "enableSsl": false, "launchBrowser": true,
            "authenticationMethod": "forms", "authenticationRequired": "enabled", "analyticsEnabled": true, "username": "admin",
            "password": "********", "passwordConfirmation": "", "logLevel": "info", "logSizeLimit": 1, "branch": "master",
            "sslCertPath": "", "sslCertPassword": "", "urlBase": "", "instanceName": app.name(), "applicationUrl": "",
            "updateAutomatically": false, "proxyEnabled": false, "proxyType": "http", "proxyHostname": "", "proxyPort": 8080,
            "proxyUsername": "", "proxyPassword": "", "proxyBypassFilter": "", "proxyBypassLocalAddresses": true,
            "certificateValidation": "enabled", "backupFolder": "Backups", "backupInterval": 7, "backupRetention": 28
        }),
        "naming" => match app {
            AppType::Radarr => json!({
                "id": 1, "renameMovies": true, "replaceIllegalCharacters": true, "colonReplacementFormat": "delete",
                "standardMovieFormat": "{Movie Title} ({Release Year}) {Quality Full}", "movieFolderFormat": "{Movie Title} ({Release Year})"
            }),
            AppType::Sonarr => json!({
                "id": 1, "renameEpisodes": true, "replaceIllegalCharacters": true, "colonReplacementFormat": 4,
                "customColonReplacementFormat": "", "multiEpisodeStyle": 0,
                "standardEpisodeFormat": "{Series Title} - S{season:00}E{episode:00} - {Episode Title} {Quality Full}",
                "dailyEpisodeFormat": "{Series Title} - {Air-Date} - {Episode Title}", "animeEpisodeFormat": "{Series Title} - S{season:00}E{episode:00}",
                "seriesFolderFormat": "{Series Title}", "seasonFolderFormat": "Season {season}", "specialsFolderFormat": "Specials"
            }),
            _ => json!({
                "id": 1, "renameTracks": true, "replaceIllegalCharacters": true, "colonReplacementFormat": 4,
                "standardTrackFormat": "{Album Title} ({Release Year})/{track:00} - {Track Title}", "multiDiscTrackFormat": "{medium:00}/{track:00}",
                "artistFolderFormat": "{Artist Name}"
            }),
        },
        "naming/examples" => json!({
            "movieExample": "The Movie Title (2010) Bluray-1080p Proper", "movieFolderExample": "The Movie Title (2010)"
        }),
        "mediamanagement" => json!({
            "id": 1, "autoUnmonitorPreviouslyDownloadedMovies": false, "recycleBin": "", "recycleBinCleanupDays": 7,
            "downloadPropersAndRepacks": "preferAndUpgrade", "createEmptyMovieFolders": false, "deleteEmptyFolders": true,
            "fileDate": "none", "rescanAfterRefresh": "always", "setPermissionsLinux": false, "chmodFolder": "755", "chownGroup": "",
            "skipFreeSpaceCheckWhenImporting": false, "minimumFreeSpaceWhenImporting": 100, "copyUsingHardlinks": true,
            "useScriptImport": false, "scriptImportPath": "", "importExtraFiles": true, "extraFileExtensions": "srt", "enableMediaInfo": true
        }),
        "indexer" => {
            json!({ "id": 1, "minimumAge": 0, "maximumSize": 0, "retention": 0, "rssSyncInterval": 30, "preferIndexerFlags": false })
        }
        "downloadclient" => {
            json!({ "id": 1, "enableCompletedDownloadHandling": true, "autoRedownloadFailed": true,
            "autoRedownloadFailedFromInteractiveSearch": true, "checkForFinishedDownloadInterval": 1, "downloadClientWorkingFolders": "_UNPACK_|_FAILED_" })
        }
        "importlist" => json!({ "id": 1, "listSyncLevel": "disabled", "listSyncTag": 0 }),
        "metadata" => json!({ "id": 1, "certificationCountry": "us" }),
        "metadataprovider" => {
            json!({ "id": 1, "writeAudioTags": "no", "scrubAudioTags": false, "embedCoverArt": true, "metadataSource": "" })
        }
        _ => return None,
    })
}

/// What a new record of a kind can be.
fn schema(list: &str) -> Option<Value> {
    Some(match list {
        "qualityprofile" => quality_profile(0, ""),
        "metadataprofile" => metadata_profile(0, ""),
        "indexer" => json!([indexer(0, "", "torrent"), indexer(0, "", "usenet")]),
        "downloadclient" => json!([
            client(0, "qBittorrent", "torrent", false),
            client(0, "Transmission", "torrent", false),
            client(0, "SABnzbd", "usenet", false)
        ]),
        "customformat" | "autotagging" => json!([
            condition("ReleaseTitleSpecification", "Release Title", "", ""),
            condition("ReleaseGroupSpecification", "Release Group", "", ""),
            condition("LanguageSpecification", "Language", "", "")
        ]),
        "importlist" | "notification" | "metadata" | "applications" | "indexerproxy" => {
            starts(AppType::Radarr, list)?.into()
        }
        _ => return None,
    })
}

fn starts(app: AppType, path: &str) -> Option<Vec<Value>> {
    let list = match path {
        "qualityprofile" => ["HD-1080p", "Ultra-HD", "Any"]
            .into_iter()
            .enumerate()
            .map(|(index, name)| quality_profile(index as i64 + 1, name))
            .collect(),
        "metadataprofile" => json!([metadata_profile(1, "Standard")]),
        "customformat" => json!([
            { "id": 1, "name": "DDP", "includeCustomFormatWhenRenaming": false, "specifications": [
                condition("ReleaseTitleSpecification", "Release Title", "DDP", "\\bDDP|E-?AC-?3\\b")] },
            { "id": 2, "name": "x265", "includeCustomFormatWhenRenaming": true, "specifications": [
                condition("ReleaseTitleSpecification", "Release Title", "x265", "[xh][ ._-]?265"),
                condition("ReleaseGroupSpecification", "Release Group", "Not GRP", "GRP")] }
        ]),
        "autotagging" => {
            json!([{ "id": 1, "name": "Family films", "tags": [1], "removeTagsAutomatically": true,
            "specifications": [condition("GenreSpecification", "Genre", "Family", "family")] }])
        }
        "delayprofile" => json!([
            { "id": 2, "enableUsenet": true, "enableTorrent": true, "preferredProtocol": "usenet", "usenetDelay": 0,
              "torrentDelay": 120, "order": 1, "tags": [2] },
            { "id": 1, "enableUsenet": true, "enableTorrent": true, "preferredProtocol": "torrent", "usenetDelay": 30,
              "torrentDelay": 0, "bypassIfHighestQuality": true, "order": 2147483647, "tags": [] }
        ]),
        "releaseprofile" => json!([{ "id": 1, "name": "No cams", "enabled": true, "required": [],
            "ignored": ["CAM", "TELESYNC"], "indexerId": 0, "tags": [] }]),
        "remotepathmapping" => {
            json!([{ "id": 1, "host": "qbittorrent", "remotePath": "/data/", "localPath": "/downloads/" }])
        }
        "indexer" => json!([
            indexer(1, "Example Tracker", "torrent"),
            indexer(2, "Example Usenet", "usenet")
        ]),
        "downloadclient" => json!([
            client(1, "qBittorrent", "torrent", true),
            client(2, "SABnzbd", "usenet", false)
        ]),
        "importlist" => json!([{
            "id": 1, "name": "Popular", "implementation": "TMDbPopularImport", "implementationName": "TMDb Popular",
            "configContract": "TMDbPopularSettings", "enabled": true, "enableAuto": false, "monitor": "movieOnly",
            "enableAutomaticAdd": false, "shouldMonitor": "all", "rootFolderPath": "/movies", "qualityProfileId": 1,
            "minimumAvailability": "released", "searchOnAdd": true, "tags": [], "fields": [
                { "order": 0, "name": "minVoteAverage", "label": "Minimum rating", "type": "textbox", "value": "5" }]
        }]),
        "notification" => json!([{
            "id": 1, "name": "Phone", "implementation": "Ntfy", "implementationName": "ntfy.sh",
            "configContract": "NtfySettings", "onGrab": true, "onDownload": true, "onHealthIssue": false,
            "supportsOnGrab": true, "supportsOnDownload": true, "supportsOnUpgrade": true, "supportsOnHealthIssue": true,
            "supportsOnRename": false, "tags": [], "fields": [
                { "order": 0, "name": "serverUrl", "label": "Server URL", "type": "url", "value": "https://ntfy.example.org" },
                { "order": 1, "name": "accessToken", "label": "Access token", "type": "password", "value": "********" },
                { "order": 2, "name": "priority", "label": "Priority", "type": "select", "value": 3, "selectOptions": [
                    { "value": 1, "name": "Min", "order": 0 }, { "value": 3, "name": "Default", "order": 1 }, { "value": 5, "name": "Max", "order": 2 }] }]
        }]),
        "metadata" => json!([{
            "id": 1, "name": "Kodi (XBMC) / Emby", "implementation": "XbmcMetadata", "implementationName": "Kodi (XBMC) / Emby",
            "configContract": "XbmcMetadataSettings", "enable": false, "tags": [], "fields": [
                { "order": 0, "name": "movieMetadata", "label": "Movie metadata", "type": "checkbox", "value": true, "helpText": "movie.nfo with full movie metadata" }]
        }]),
        "applications" => json!([{
            "id": 1, "name": "Radarr", "implementation": "Radarr", "implementationName": "Radarr",
            "configContract": "RadarrSettings", "syncLevel": "fullSync", "tags": [], "fields": [
                { "order": 0, "name": "prowlarrUrl", "label": "Prowlarr server", "type": "textbox", "value": "http://prowlarr:9696" },
                { "order": 1, "name": "baseUrl", "label": "Radarr server", "type": "textbox", "value": "http://radarr:7878" },
                { "order": 2, "name": "apiKey", "label": "API key", "type": "textbox", "value": "********", "privacy": "apiKey" }]
        }]),
        "indexerproxy" => json!([{
            "id": 1, "name": "FlareSolverr", "implementation": "FlareSolverr", "implementationName": "FlareSolverr",
            "configContract": "FlareSolverrSettings", "tags": [2], "fields": [
                { "order": 0, "name": "host", "label": "Host", "type": "textbox", "value": "http://flaresolverr:8191/" },
                { "order": 1, "name": "requestTimeout", "label": "Request timeout", "type": "number", "value": 60 }]
        }]),
        "exclusions" | "importlistexclusion" => json!([
            { "id": 1, "tmdbId": 11, "movieTitle": "A Film Nobody Wants", "movieYear": 2019, "title": "A Series Nobody Wants",
              "tvdbId": 12, "artistName": "Somebody", "foreignId": "mb-9" }]),
        "health" => json!([
            { "id": 1, "source": "IndexerRssCheck", "type": "warning", "message": "Indexers unavailable due to failures: Example Tracker", "wikiUrl": "https://wiki.servarr.com" }]),
        "diskspace" => json!([
            { "path": "/config", "freeSpace": 90_000_000_000_i64, "totalSpace": 250_000_000_000_i64 },
            { "path": "/movies", "freeSpace": 4_200_000_000_000_i64, "totalSpace": 16_000_000_000_000_i64 }]),
        "system/task" => json!([
            { "id": 1, "name": "Refresh Monitored Downloads", "taskName": "RefreshMonitoredDownloads", "interval": 1, "lastExecution": at(0, 0), "nextExecution": at(0, 0) },
            { "id": 2, "name": "RSS Sync", "taskName": "RssSync", "interval": 30, "lastExecution": at(0, -1), "nextExecution": at(0, 1) },
            { "id": 3, "name": "Backup", "taskName": "Backup", "interval": 10080, "lastExecution": at(-3, 0), "nextExecution": at(4, 0) }]),
        "command" => json!([
            { "id": 1, "name": "RssSync", "commandName": "RSS Sync", "status": "started", "message": "Processing 412 releases", "queued": at(0, 0) },
            { "id": 2, "name": "RefreshMovie", "commandName": "Refresh Movie", "status": "queued", "queued": at(0, 0) },
            { "id": 3, "name": "Backup", "commandName": "Backup", "status": "completed", "queued": at(-3, 0) }]),
        "system/backup" => json!([
            { "id": 1, "name": "backup_v6.1.2_2026.12.22.zip", "type": "scheduled", "size": 48_000_000, "time": at(-3, 0) },
            { "id": 2, "name": "backup_v6.1.0_2026.12.15.zip", "type": "update", "size": 47_000_000, "time": at(-10, 0) }]),
        "update" => json!([
            { "id": 1, "version": "6.1.3.10400", "releaseDate": at(-1, 0), "installed": false, "installable": true, "latest": true,
              "changes": { "new": ["Show the size of collections"], "fixed": ["Import of files with a colon in the name", "Wrong time zone in the calendar"] } },
            { "id": 2, "version": "6.1.2.10347", "releaseDate": at(-20, 0), "installed": true, "installable": true, "latest": false,
              "changes": { "new": [], "fixed": ["A crash at start"] } }]),
        "log/file" => json!([
            { "id": 1, "filename": "radarr.txt", "lastWriteTime": at(0, 0) }, { "id": 2, "filename": "radarr.0.txt", "lastWriteTime": at(-1, 0) }]),
        "rootfolder" => match app {
            AppType::Radarr => json!([
                { "id": 1, "path": "/movies", "accessible": true, "freeSpace": 4_200_000_000_000_i64 },
                { "id": 2, "path": "/movies-4k", "accessible": true, "freeSpace": 900_000_000_000_i64 }
            ]),
            AppType::Sonarr => {
                json!([{ "id": 1, "path": "/tv", "accessible": true, "freeSpace": 4_200_000_000_000_i64 }])
            }
            _ => {
                json!([{ "id": 1, "path": "/music", "accessible": true, "freeSpace": 4_200_000_000_000_i64 }])
            }
        },
        "tag" => json!([{ "id": 1, "label": "family" }, { "id": 2, "label": "4k" }]),
        "language" => json!([
            { "id": 1, "name": "English" }, { "id": 2, "name": "French" },
            { "id": 3, "name": "Spanish" }, { "id": 8, "name": "Japanese" }
        ]),
        "qualitydefinition" => json!([
            { "id": 1, "title": "HDTV-720p", "weight": 1, "minSize": 0.0, "maxSize": 100.0, "preferredSize": 95.0, "quality": { "id": 4, "name": "HDTV-720p" } },
            { "id": 2, "title": "WEBDL-1080p", "weight": 2, "minSize": 5.0, "maxSize": 130.0, "preferredSize": 95.0, "quality": { "id": 3, "name": "WEBDL-1080p" } },
            { "id": 3, "title": "Bluray-1080p", "weight": 3, "minSize": 5.0, "maxSize": null, "preferredSize": null, "quality": { "id": 7, "name": "Bluray-1080p" } },
            { "id": 4, "title": "WEBDL-2160p", "weight": 4, "minSize": 10.0, "maxSize": null, "preferredSize": null, "quality": { "id": 18, "name": "WEBDL-2160p" } }
        ]),
        _ => return None,
    };
    list.as_array().cloned()
}

impl Store {
    fn list(&mut self, app: AppType, path: &str) -> Option<&mut Vec<Value>> {
        let key = (app, path.to_owned());
        if !self.lists.contains_key(&key) {
            self.lists.insert(key.clone(), starts(app, path)?);
        }
        self.lists.get_mut(&key)
    }

    pub(super) fn answer(&mut self, app: AppType, path: &str, get: &RawGet) -> Option<Value> {
        if let Some(name) = path.strip_prefix("config/") {
            let key = (app, name.to_owned());
            if let Some(config) = self.configs.get(&key) {
                return Some(config.clone());
            }
            return config(app, name);
        }
        if let Some(list) = path.strip_suffix("/schema") {
            return schema(list);
        }
        if path == "tag/detail" {
            let tags = self.list(app, "tag")?.clone();
            return Some(
                tags.into_iter()
                    .enumerate()
                    .map(|(index, mut tag)| {
                        tag["movieIds"] = if index == 0 {
                            json!([6, 12, 18])
                        } else {
                            json!([])
                        };
                        tag["delayProfileIds"] = if index == 1 { json!([2]) } else { json!([]) };
                        tag
                    })
                    .collect(),
            );
        }
        if path == "qualitydefinition/limits" {
            return Some(json!({ "min": 0, "max": 2000 }));
        }
        if path.ends_with("/paged") {
            let list = self.list(app, path.trim_end_matches("/paged"))?.clone();
            return Some(
                json!({ "page": 1, "pageSize": 50, "totalRecords": list.len(), "records": list }),
            );
        }
        if path == "log" {
            let level = get
                .query
                .iter()
                .find(|(name, _)| name == "level")
                .map(|(_, level)| level.clone());
            let entries: Vec<_> = (0..40)
                .map(|index: i64| {
                    let level = ["info", "info", "warn", "info", "error"][(index % 5) as usize];
                    json!({ "id": index, "time": at(0, -index), "level": level, "logger": "RssSyncService",
                        "message": if level == "error" { "Unable to connect to indexer: the request timed out" } else { "RSS Sync Completed. Reports found: 412, Reports grabbed: 0" },
                        "exception": if level == "error" { "System.TimeoutException at Download()" } else { "" } })
                })
                .filter(|entry| level.as_ref().is_none_or(|level| entry["level"] == level.as_str()))
                .collect();
            return Some(
                json!({ "page": 1, "pageSize": 50, "totalRecords": entries.len(), "records": entries }),
            );
        }
        if path.starts_with("log/file/") {
            let lines: Vec<_> = (0..20_000)
                .map(|index| format!("2026-12-25 04:{:02}:{:02}.0|{}|RssSyncService|Line {index} of a long log file", index / 60 % 60, index % 60, if index % 50 == 0 { "Error" } else { "Info" }))
                .collect();
            return Some(lines.join("\n").into());
        }
        if let Some((list, id)) = path.split_once('/')
            && let Ok(id) = id.parse::<i64>()
        {
            return self
                .list(app, list)?
                .iter()
                .find(|item| item["id"] == id)
                .cloned();
        }
        self.list(app, path).map(|list| list.clone().into())
    }

    pub(super) fn change(
        &mut self,
        app: AppType,
        path: &str,
        method: Method,
        body: &Value,
    ) -> Option<Value> {
        if let Some(rest) = path.strip_prefix("config/") {
            let name = rest.split('/').next()?;
            self.configs.insert((app, name.to_owned()), body.clone());
            return Some(body.clone());
        }
        let (name, id) = match path.split_once('/') {
            Some((name, id)) => (name, id.parse::<i64>().ok()?.into()),
            None => (path, None),
        };
        if name == "command" {
            return Some(Value::Null);
        }
        let list = self.list(app, name)?;
        match (method, id) {
            (Method::Post, None) => {
                let mut item = body.clone();
                let next = list
                    .iter()
                    .filter_map(|item| item["id"].as_i64())
                    .max()
                    .unwrap_or(0)
                    + 1;
                item["id"] = next.into();
                list.push(item.clone());
                Some(item)
            }
            (Method::Put, Some(id)) => {
                let item = list.iter_mut().find(|item| item["id"] == id)?;
                *item = body.clone();
                Some(body.clone())
            }
            (Method::Delete, Some(id)) => {
                list.retain(|item| item["id"] != id);
                Some(Value::Null)
            }
            _ => None,
        }
    }
}
