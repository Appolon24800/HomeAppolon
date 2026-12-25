//! Where requests go, and the resources that all work the same way: list, add, save, delete, and
//! for providers also schema, test and action.

use std::time::Duration;

use model::{AppType, Method, Server, ServerId};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::prelude::*;

/// How long a stored answer counts as fresh.
pub mod ttl {
    use std::time::Duration;

    /// Libraries change through imports, which live updates report.
    pub const LIBRARY: Duration = Duration::from_secs(5 * 60);
    pub const QUEUE: Duration = Duration::from_secs(15);
    pub const CALENDAR: Duration = Duration::from_secs(10 * 60);
    pub const SETTINGS: Duration = Duration::from_secs(60);
    /// What only an update of the application changes: schemas, languages, categories.
    pub const FIXED: Duration = Duration::from_secs(24 * 60 * 60);
    /// Searches ask other services, so returning to the results does not repeat them.
    pub const SEARCH: Duration = Duration::from_secs(5 * 60);
}

/// A server and the application it runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arr {
    pub id: ServerId,
    pub app: AppType,
}

impl From<&Server> for Arr {
    fn from(server: &Server) -> Self {
        Self::new(&server.id, server.app)
    }
}

/// One page of a list, sorted by the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paging {
    /// Counts from 1.
    pub page: i64,
    pub size: i64,
    pub sort: Option<String>,
    pub descending: bool,
}

impl Paging {
    pub fn first(size: i64) -> Self {
        Self {
            page: 1,
            size,
            sort: None,
            descending: true,
        }
    }

    pub fn page(mut self, page: i64) -> Self {
        self.page = page;
        self
    }

    pub fn sort(mut self, key: &str, descending: bool) -> Self {
        self.sort = Some(key.to_owned());
        self.descending = descending;
        self
    }

    pub(crate) fn apply<T: DeserializeOwned>(&self, get: Get<T>) -> Get<T> {
        let get = get.query("page", self.page).query("pageSize", self.size);
        let Some(sort) = &self.sort else { return get };
        get.query("sortKey", sort).query(
            "sortDirection",
            if self.descending {
                "descending"
            } else {
                "ascending"
            },
        )
    }
}

/// Percent-encodes text that becomes one segment of a path.
pub fn segment(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte.into());
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Adds `body`. Records always turn into JSON: the only values that cannot are maps whose keys
/// are not text, and none exists here.
pub(crate) fn with_body<T>(mut write: Write<T>, body: &impl Serialize) -> Write<T> {
    write.raw.body = serde_json::to_string(body).ok();
    write
}

impl Arr {
    pub fn new(id: &ServerId, app: AppType) -> Self {
        Self {
            id: id.clone(),
            app,
        }
    }

    /// `rest` below the application's API, such as `api/v3/movie`.
    pub fn path(&self, rest: &str) -> String {
        match self.app {
            AppType::Radarr | AppType::Sonarr => format!("api/v3/{rest}"),
            AppType::Lidarr | AppType::Prowlarr => format!("api/v1/{rest}"),
            AppType::Bazarr => format!("api/{rest}"),
        }
    }

    pub(crate) fn get<T: DeserializeOwned>(&self, rest: &str, ttl: Duration) -> Get<T> {
        Get::new(&self.id, self.path(rest)).ttl(ttl)
    }

    /// A change that makes the answers below each of `stale` old.
    pub(crate) fn write<T>(
        &self,
        method: Method,
        rest: &str,
        description: impl Into<String>,
        stale: &[&str],
    ) -> Write<T> {
        stale.iter().fold(
            Write::new(&self.id, method, self.path(rest), description),
            |write, prefix| write.invalidates(self.path(prefix)),
        )
    }
}

/// Something a server keeps a list of, under one path and with an id.
pub trait Resource: Field + Serialize + DeserializeOwned {
    /// What a person calls it, for the description of a change.
    const NOUN: &'static str;
    /// Other paths whose answers a change makes old.
    const STALE: &'static [&'static str] = &[];

    fn path(app: AppType) -> &'static str;
    fn id(&self) -> i64;
    fn label(&self) -> &str;
}

/// A resource configured through a form that the server describes.
pub trait Provider: Resource {}

macro_rules! resources {
    ($($name:ident, $path:literal, $noun:literal, $label:ident, [$($stale:literal),*];)*) => {$(
        impl Resource for $name {
            const NOUN: &'static str = $noun;
            const STALE: &'static [&'static str] = &[$($stale),*];
            fn path(_: AppType) -> &'static str {
                $path
            }
            fn id(&self) -> i64 {
                self.id
            }
            fn label(&self) -> &str {
                &self.$label
            }
        }
    )*};
}

resources! {
    Indexer, "indexer", "indexer", name, ["tag", "health"];
    DownloadClient, "downloadclient", "download client", name, ["tag", "health"];
    ImportList, "importlist", "import list", name, ["tag", "health"];
    Notification, "notification", "notification", name, ["tag", "health"];
    Metadata, "metadata", "metadata", name, ["tag"];
    Application, "applications", "application", name, ["tag", "health"];
    IndexerProxy, "indexerproxy", "indexer proxy", name, ["tag", "health"];
    QualityProfile, "qualityprofile", "quality profile", name, [];
    CustomFormat, "customformat", "custom format", name, ["qualityprofile"];
    ReleaseProfile, "releaseprofile", "release profile", name, ["tag"];
    LanguageProfile, "languageprofile", "language profile", name, [];
    MetadataProfile, "metadataprofile", "metadata profile", name, [];
    AppProfile, "appprofile", "sync profile", name, ["indexer"];
    AutoTagging, "autotagging", "auto tagging rule", name, ["tag"];
    Tag, "tag", "tag", label, [];
    RootFolder, "rootfolder", "root folder", path, ["diskspace", "health"];
    RemotePathMapping, "remotepathmapping", "remote path mapping", remote_path, ["health"];
    CustomFilter, "customfilter", "filter", label, [];
}

impl Resource for DelayProfile {
    const NOUN: &'static str = "delay profile";
    const STALE: &'static [&'static str] = &["tag"];

    fn path(_: AppType) -> &'static str {
        "delayprofile"
    }

    fn id(&self) -> i64 {
        self.id
    }

    /// A delay profile has no name.
    fn label(&self) -> &str {
        ""
    }
}

impl Resource for ImportListExclusion {
    const NOUN: &'static str = "import list exclusion";

    fn path(app: AppType) -> &'static str {
        match app {
            AppType::Radarr => "exclusions",
            _ => "importlistexclusion",
        }
    }

    fn id(&self) -> i64 {
        self.id
    }

    fn label(&self) -> &str {
        [&self.movie_title, &self.title, &self.artist_name]
            .into_iter()
            .find(|name| !name.is_empty())
            .map_or("", |name| name)
    }
}

impl Provider for Indexer {}
impl Provider for DownloadClient {}
impl Provider for ImportList {}
impl Provider for Notification {}
impl Provider for Metadata {}
impl Provider for Application {}
impl Provider for IndexerProxy {}

fn describe<T: Resource>(verb: &str, label: &str) -> String {
    format!("{verb} {} {label}", T::NOUN).trim_end().to_owned()
}

fn stale<T: Resource>(app: AppType) -> Vec<&'static str> {
    std::iter::once(T::path(app))
        .chain(T::STALE.iter().copied())
        .collect()
}

record! {
    /// The same change to several indexers, download clients, import lists or applications.
    /// `None` leaves a setting alone.
    BulkEdit {
        ids: Vec<i64>,
        tags: Option<Vec<i64>>,
        apply_tags: Option<ApplyTags>,
        priority: Option<i64>,
        /// Download clients, and indexers of Prowlarr.
        enable: Option<bool>,
        remove_completed_downloads: Option<bool>,
        remove_failed_downloads: Option<bool>,
        enable_rss: Option<bool>,
        enable_automatic_search: Option<bool>,
        enable_interactive_search: Option<bool>,
        season_search_maximum_single_episode_age: Option<i64>,
        app_profile_id: Option<i64>,
        minimum_seeders: Option<i64>,
        seed_ratio: Option<f64>,
        seed_time: Option<i64>,
        pack_seed_time: Option<i64>,
        prefer_magnet_url: Option<bool>,
        /// Import lists.
        enabled: Option<bool>,
        enable_auto: Option<bool>,
        enable_automatic_add: Option<bool>,
        root_folder_path: Option<String>,
        quality_profile_id: Option<i64>,
        minimum_availability: Option<MovieStatus>,
        tag_existing: Option<TagExisting>,
        /// Applications of Prowlarr.
        sync_level: Option<SyncLevel>,
        /// Custom formats.
        include_custom_format_when_renaming: Option<bool>,
    }
}

impl Arr {
    pub fn list<T: Resource>(&self) -> Get<List<T>> {
        self.get(T::path(self.app), ttl::SETTINGS)
    }

    pub fn one<T: Resource>(&self, id: i64) -> Get<T> {
        self.get(&format!("{}/{id}", T::path(self.app)), ttl::SETTINGS)
    }

    /// `force` saves although the server's own test failed. Only providers have such a test.
    pub fn add<T: Resource>(&self, item: &T, force: bool) -> Write<T> {
        let write = self.write(
            Method::Post,
            T::path(self.app),
            describe::<T>("Add", item.label()),
            &stale::<T>(self.app),
        );
        with_body(forced(write, force), item)
    }

    /// Sends the whole resource back, with what this app does not know about it.
    pub fn save<T: Resource>(&self, item: &T, force: bool) -> Write<T> {
        let write = self.write(
            Method::Put,
            &format!("{}/{}", T::path(self.app), item.id()),
            describe::<T>("Save", item.label()),
            &stale::<T>(self.app),
        );
        with_body(forced(write, force), item)
    }

    pub fn delete<T: Resource>(&self, item: &T) -> Write {
        self.write(
            Method::Delete,
            &format!("{}/{}", T::path(self.app), item.id()),
            describe::<T>("Delete", item.label()),
            &stale::<T>(self.app),
        )
    }

    pub fn edit_all<T: Resource>(&self, edit: &BulkEdit) -> Write {
        let write = self.write(
            Method::Put,
            &format!("{}/bulk", T::path(self.app)),
            format!("Edit {} {}s", edit.ids.len(), T::NOUN),
            &stale::<T>(self.app),
        );
        with_body(write, edit)
    }

    pub fn delete_all<T: Resource>(&self, ids: &[i64]) -> Write {
        let write = self.write(
            Method::Delete,
            &format!("{}/bulk", T::path(self.app)),
            format!("Delete {} {}s", ids.len(), T::NOUN),
            &stale::<T>(self.app),
        );
        with_body(write, &json!({ "ids": ids }))
    }

    /// The forms a new provider can start from.
    pub fn schemas<T: Provider>(&self) -> Get<List<T>> {
        self.get(&format!("{}/schema", T::path(self.app)), ttl::FIXED)
    }

    /// Fails with the server's own explanation when the provider does not work. `force` ignores
    /// warnings.
    pub fn test<T: Provider>(&self, item: &T, force: bool) -> Write {
        let write = self.write(
            Method::Post,
            &format!("{}/test", T::path(self.app)),
            describe::<T>("Test", item.label()),
            &[],
        );
        let write = if force {
            write.query("forceTest", true)
        } else {
            write
        };
        with_body(write.now_only(), item)
    }

    /// The answer is `None` or a list with the providers that failed, by application.
    pub fn test_all<T: Provider>(&self) -> Write<Option<List<ProviderTestAllResult>>> {
        self.write(
            Method::Post,
            &format!("{}/testall", T::path(self.app)),
            format!("Test every {}", T::NOUN),
            &["health"],
        )
        .now_only()
    }

    /// Runs what a field's `select_options_provider_action` names, for its choices.
    pub fn action<T: Provider>(&self, item: &T, name: &str) -> Write<Value> {
        let write = self.write(
            Method::Post,
            &format!("{}/action/{}", T::path(self.app), segment(name)),
            describe::<T>("Load options of", item.label()),
            &[],
        );
        with_body(write.now_only(), item)
    }

    pub fn tag_details(&self) -> Get<List<TagDetails>> {
        self.get("tag/detail", ttl::SETTINGS)
    }

    /// Puts a delay profile behind `after`, or first when that is `None`.
    pub fn reorder_delay_profile(&self, id: i64, after: Option<i64>) -> Write {
        let name = match self.app {
            AppType::Lidarr => "afterId",
            _ => "after",
        };
        let write = self.write(
            Method::Put,
            &format!("delayprofile/reorder/{id}"),
            "Reorder delay profiles",
            &["delayprofile"],
        );
        match after {
            Some(after) => write.query(name, after),
            None => write,
        }
    }

    pub fn quality_profile_schema(&self) -> Get<QualityProfile> {
        self.get("qualityprofile/schema", ttl::SETTINGS)
    }

    pub fn metadata_profile_schema(&self) -> Get<MetadataProfile> {
        self.get("metadataprofile/schema", ttl::FIXED)
    }

    pub fn language_profile_schema(&self) -> Get<LanguageProfile> {
        self.get("languageprofile/schema", ttl::FIXED)
    }

    pub fn app_profile_schema(&self) -> Get<AppProfile> {
        self.get("appprofile/schema", ttl::FIXED)
    }

    /// The conditions a custom format can hold.
    pub fn custom_format_schema(&self) -> Get<List<Specification>> {
        self.get("customformat/schema", ttl::FIXED)
    }

    pub fn auto_tagging_schema(&self) -> Get<List<Specification>> {
        self.get("autotagging/schema", ttl::FIXED)
    }

    pub fn languages(&self) -> Get<List<Language>> {
        self.get("language", ttl::FIXED)
    }

    pub fn indexer_flags(&self) -> Get<List<IndexerFlag>> {
        self.get("indexerflag", ttl::FIXED)
    }

    pub fn quality_definitions(&self) -> Get<List<QualityDefinition>> {
        self.get("qualitydefinition", ttl::SETTINGS)
    }

    /// Radarr and Sonarr only.
    pub fn quality_limits(&self) -> Get<QualityDefinitionLimits> {
        self.get("qualitydefinition/limits", ttl::FIXED)
    }

    pub fn save_quality_definitions(&self, all: &[QualityDefinition]) -> Write {
        let write = self.write(
            Method::Put,
            "qualitydefinition/update",
            "Save quality sizes",
            &["qualitydefinition"],
        );
        with_body(write, &all)
    }

    /// The exclusions of Radarr and Sonarr, page by page.
    pub fn exclusions(&self, paging: &Paging) -> Get<Page<ImportListExclusion>> {
        let path = format!("{}/paged", ImportListExclusion::path(self.app));
        paging.apply(self.get(&path, ttl::SETTINGS))
    }
}

fn forced<T>(write: Write<T>, force: bool) -> Write<T> {
    if force {
        write.query("forceSave", true)
    } else {
        write
    }
}
