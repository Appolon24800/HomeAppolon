//! Movies, series and artists as one thing, and the requests that change them.

use api::{
    AppProfile, ApplyTags, Arr, Artist, ArtistEditor, Command, Cover, CoverType, DownloadClient,
    List, MetadataProfile, Monitor, Movie, MovieEditor, MovieStatus, QualityProfile, RootFolder,
    Series, SeriesEditor, Tag, When,
};
use gpui::{App, Context, Entity, SharedString, Subscription};
use model::{AppType, Write};
use serde_json::{Value, json};

use crate::form::{Choice, Spec, names, tags_of};
use crate::format;
use crate::kit::Shape;
use crate::load::Remote;

/// What a person calls the things of an app.
pub struct Words {
    pub one: &'static str,
    pub many: &'static str,
    pub title: &'static str,
    /// The single thing that is searched and grabbed: a movie, an episode, an album.
    pub part: &'static str,
    pub parts: &'static str,
}

pub fn words(app: AppType) -> Words {
    let of = |one, many, title, part, parts| Words {
        one,
        many,
        title,
        part,
        parts,
    };
    match app {
        AppType::Lidarr => of("artist", "artists", "Artists", "album", "albums"),
        AppType::Sonarr => of("series", "series", "Series", "episode", "episodes"),
        _ => of("movie", "movies", "Movies", "movie", "movies"),
    }
}

/// The name of the items of an app in its paths.
pub fn kind(app: AppType) -> &'static str {
    match app {
        AppType::Lidarr => "artist",
        AppType::Sonarr => "series",
        _ => "movie",
    }
}

/// What a row says while a change to it waits.
pub const WAITING: &str = "Waiting for the connection";

pub fn shape(app: AppType) -> Shape {
    match app {
        AppType::Lidarr => Shape::Square,
        _ => Shape::Poster,
    }
}

/// A row of the library, ready to show, filter and sort.
#[derive(Clone, Debug, Default)]
pub struct Item {
    pub id: i64,
    pub title: SharedString,
    pub sort: String,
    /// What the search in the page looks through.
    pub haystack: String,
    pub year: i64,
    pub poster: Option<SharedString>,
    pub monitored: bool,
    /// Monitored, out, and without all of its files.
    pub missing: bool,
    pub have: i64,
    pub total: i64,
    pub size: i64,
    pub profile: i64,
    pub tags: Vec<i64>,
    pub genres: Vec<String>,
    pub folder: String,
    pub added: i64,
    /// When the next episode or album comes, in seconds since 1970.
    pub next: Option<i64>,
}

/// The picture of a kind, from the server's own copy when it has one.
pub fn picture(images: &[Cover], kinds: &[CoverType]) -> Option<SharedString> {
    let cover = kinds
        .iter()
        .find_map(|kind| images.iter().find(|image| image.cover_type == *kind))?;
    let url = match cover.url.is_empty() {
        true => cover.remote_url.clone(),
        // The servers keep a smaller copy beside the original, and answer with the original
        // when it is not made yet.
        false => cover.url.replacen("/poster.jpg", "/poster-500.jpg", 1),
    };
    (!url.is_empty()).then(|| url.into())
}

pub const POSTER: &[CoverType] = &[CoverType::Poster, CoverType::Cover, CoverType::Disc];
pub const WIDE: &[CoverType] = &[CoverType::Fanart, CoverType::Banner];

pub fn name_or(title: &str, id: i64) -> SharedString {
    match title.trim().is_empty() {
        true => format!("#{id}").into(),
        false => title.to_owned().into(),
    }
}

fn sort_key(sort: &str, title: &str) -> String {
    format::folded(if sort.trim().is_empty() { title } else { sort })
}

/// The folder that holds an item's own.
fn parent(path: &str) -> String {
    let path = path.trim_end_matches(['/', '\\']);
    path.rfind(['/', '\\'])
        .map(|end| path[..end].to_owned())
        .unwrap_or_default()
}

fn root(folder: &str, path: &str) -> String {
    match folder.is_empty() {
        true => parent(path),
        false => folder.trim_end_matches(['/', '\\']).to_owned(),
    }
}

impl From<Movie> for Item {
    fn from(movie: Movie) -> Self {
        let size = movie
            .statistics
            .as_ref()
            .map(|statistics| statistics.size_on_disk)
            .filter(|size| *size > 0)
            .unwrap_or(movie.size_on_disk);
        Self {
            id: movie.id,
            sort: sort_key(&movie.sort_title, &movie.title),
            haystack: format::folded(&format!(
                "{} {} {}",
                movie.title, movie.original_title, movie.year
            )),
            title: name_or(&movie.title, movie.id),
            year: movie.year,
            poster: picture(&movie.images, POSTER),
            monitored: movie.monitored,
            missing: movie.monitored && !movie.has_file && movie.is_available,
            have: movie.has_file.into(),
            total: 1,
            size,
            profile: movie.quality_profile_id,
            tags: movie.tags,
            genres: movie.genres,
            folder: root(&movie.root_folder_path, &movie.path),
            added: movie.added.seconds().unwrap_or(0),
            next: None,
        }
    }
}

impl From<Series> for Item {
    fn from(series: Series) -> Self {
        let statistics = series.statistics.unwrap_or_default();
        let (have, total) = (statistics.episode_file_count, statistics.episode_count);
        Self {
            id: series.id,
            sort: sort_key(&series.sort_title, &series.title),
            haystack: format::folded(&format!("{} {}", series.title, series.year)),
            title: name_or(&series.title, series.id),
            year: series.year,
            poster: picture(&series.images, POSTER),
            monitored: series.monitored,
            missing: series.monitored && have < total,
            have,
            total,
            size: statistics.size_on_disk,
            profile: series.quality_profile_id,
            tags: series.tags,
            genres: series.genres,
            folder: root(&series.root_folder_path, &series.path),
            added: series.added.seconds().unwrap_or(0),
            next: series.next_airing.seconds(),
        }
    }
}

impl From<Artist> for Item {
    fn from(artist: Artist) -> Self {
        let statistics = artist.statistics.unwrap_or_default();
        let (have, total) = (statistics.track_file_count, statistics.track_count);
        Self {
            id: artist.id,
            sort: sort_key(&artist.sort_name, &artist.artist_name),
            haystack: format::folded(&format!("{} {}", artist.artist_name, artist.disambiguation)),
            title: name_or(&artist.artist_name, artist.id),
            year: 0,
            poster: picture(&artist.images, POSTER),
            monitored: artist.monitored,
            missing: artist.monitored && have < total,
            have,
            total,
            size: statistics.size_on_disk,
            profile: artist.quality_profile_id,
            tags: artist.tags,
            genres: artist.genres,
            folder: root(&artist.root_folder_path, &artist.path),
            added: artist.added.seconds().unwrap_or(0),
            next: artist
                .next_album
                .and_then(|album| album.release_date.seconds()),
        }
    }
}

fn items<T: Into<Item>>(list: List<T>) -> Vec<Item> {
    let mut items: Vec<Item> = list.into_iter().map(Into::into).collect();
    items.sort_by(|a, b| a.sort.cmp(&b.sort).then(a.id.cmp(&b.id)));
    items
}

/// The whole library, by title.
pub fn library(arr: &Arr, cx: &mut App) -> Entity<Remote<Vec<Item>>> {
    match arr.app {
        AppType::Sonarr => Remote::map(api::sonarr::all_series(arr), items, cx),
        AppType::Lidarr => Remote::map(api::lidarr::artists(arr), items, cx),
        _ => Remote::map(api::radarr::movies(arr), items, cx),
    }
}

/// What forms and filters need to name: profiles, folders, tags.
pub struct Refs {
    pub profiles: Entity<Remote<Vec<QualityProfile>>>,
    pub metadata: Option<Entity<Remote<Vec<MetadataProfile>>>>,
    pub roots: Entity<Remote<Vec<RootFolder>>>,
    pub tags: Entity<Remote<Vec<Tag>>>,
    /// Prowlarr has these instead of the ones above.
    prowlarr: Option<ProwlarrRefs>,
    _watch: Vec<Subscription>,
}

struct ProwlarrRefs {
    sync: Entity<Remote<Vec<AppProfile>>>,
    clients: Entity<Remote<Vec<DownloadClient>>>,
}

impl Refs {
    pub fn new(arr: &Arr, cx: &mut Context<Self>) -> Self {
        let prowlarr = (arr.app == AppType::Prowlarr).then(|| ProwlarrRefs {
            sync: Remote::map(arr.list::<AppProfile>(), |list| list.items, cx),
            clients: Remote::map(arr.list::<DownloadClient>(), |list| list.items, cx),
        });
        let (profiles, roots) = match prowlarr {
            Some(_) => (Remote::ready(Vec::new(), cx), Remote::ready(Vec::new(), cx)),
            None => (
                Remote::map(arr.list::<QualityProfile>(), |list| list.items, cx),
                Remote::map(arr.list::<RootFolder>(), |list| list.items, cx),
            ),
        };
        let metadata = (arr.app == AppType::Lidarr)
            .then(|| Remote::map(arr.list::<MetadataProfile>(), |list| list.items, cx));
        let tags = tags_of(arr, cx);
        let mut watch = vec![
            cx.observe(&profiles, |_, _, cx| cx.notify()),
            cx.observe(&roots, |_, _, cx| cx.notify()),
            cx.observe(&tags, |_, _, cx| cx.notify()),
        ];
        watch.extend(
            metadata
                .iter()
                .map(|metadata| cx.observe(metadata, |_, _, cx| cx.notify())),
        );
        if let Some(prowlarr) = &prowlarr {
            watch.push(cx.observe(&prowlarr.sync, |_, _, cx| cx.notify()));
            watch.push(cx.observe(&prowlarr.clients, |_, _, cx| cx.notify()));
        }
        Self {
            profiles,
            metadata,
            roots,
            tags,
            prowlarr,
            _watch: watch,
        }
    }

    pub fn profile_name(&self, id: i64, cx: &App) -> String {
        self.profiles
            .read(cx)
            .value()
            .and_then(|all| all.iter().find(|profile| profile.id == id))
            .map(|profile| profile.name.clone())
            .unwrap_or_default()
    }

    pub fn tag_names(&self, ids: &[i64], cx: &App) -> Vec<String> {
        let tags = self.tags.read(cx).value();
        tags.iter()
            .flat_map(|tags| tags.iter())
            .filter(|tag| ids.contains(&tag.id))
            .map(|tag| tag.label.clone())
            .collect()
    }

    pub fn profile_choices(&self, cx: &App) -> Vec<Choice> {
        let all = self.profiles.read(cx).value().cloned().unwrap_or_default();
        all.iter()
            .map(|profile| Choice::new(profile.id, profile.name.clone()))
            .collect()
    }

    /// The sync profiles of Prowlarr.
    pub fn sync_choices(&self, cx: &App) -> Vec<Choice> {
        self.prowlarr
            .iter()
            .flat_map(|refs| refs.sync.read(cx).value().cloned())
            .flat_map(|all| {
                all.iter()
                    .map(|profile| Choice::new(profile.id, profile.name.clone()))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// The download clients of Prowlarr that take releases of a protocol.
    pub fn client_choices(&self, protocol: &str, cx: &App) -> Vec<Choice> {
        let clients = self
            .prowlarr
            .iter()
            .flat_map(|refs| refs.clients.read(cx).value().cloned())
            .flat_map(|all| {
                all.iter()
                    .filter(|client| client.protocol.as_str() == protocol)
                    .map(|client| Choice::new(client.id, client.name.clone()))
                    .collect::<Vec<_>>()
            });
        std::iter::once(Choice::new(0, "Any"))
            .chain(clients)
            .collect()
    }

    pub fn metadata_choices(&self, cx: &App) -> Vec<Choice> {
        let all = self
            .metadata
            .as_ref()
            .and_then(|metadata| metadata.read(cx).value().cloned())
            .unwrap_or_default();
        all.iter()
            .map(|profile| Choice::new(profile.id, profile.name.clone()))
            .collect()
    }

    pub fn root_choices(&self, cx: &App) -> Vec<Choice> {
        let all = self.roots.read(cx).value().cloned().unwrap_or_default();
        all.iter()
            .map(|root| {
                let mut choice = Choice::new(root.path.clone(), root.path.clone());
                choice.hint = match (root.accessible, root.free_space) {
                    (false, _) => "Not reachable".into(),
                    (true, 0) => SharedString::default(),
                    (true, free) => format!("{} free", format::bytes(free)).into(),
                };
                choice
            })
            .collect()
    }
}

pub fn availability() -> Vec<Choice> {
    names(&[
        MovieStatus::Announced,
        MovieStatus::InCinemas,
        MovieStatus::Released,
    ])
}

/// What to monitor of something new.
pub fn monitor(app: AppType) -> Vec<Choice> {
    use Monitor::*;
    match app {
        AppType::Radarr => names(&[MovieOnly, MovieAndCollection, None]),
        AppType::Lidarr => names(&[All, Future, Missing, Existing, First, Latest, None]),
        _ => names(&[
            All,
            Future,
            Missing,
            Existing,
            Recent,
            Pilot,
            FirstSeason,
            LastSeason,
            MonitorSpecials,
            UnmonitorSpecials,
            None,
        ]),
    }
}

/// The lines that edit one movie, series or artist.
pub fn edit_specs(app: AppType, refs: &Refs, cx: &App) -> Vec<Spec> {
    let mut specs = vec![
        Spec::toggle("/monitored", "Monitored"),
        Spec::choice(
            "/qualityProfileId",
            "Quality profile",
            refs.profile_choices(cx),
        ),
    ];
    match app {
        AppType::Radarr => specs.push(Spec::choice(
            "/minimumAvailability",
            "Minimum availability",
            availability(),
        )),
        AppType::Lidarr => {
            specs.push(Spec::choice(
                "/metadataProfileId",
                "Metadata profile",
                refs.metadata_choices(cx),
            ));
            specs.push(new_items("New albums"));
        }
        _ => {
            specs.push(Spec::choice(
                "/seriesType",
                "Series type",
                names(api::SeriesType::ALL),
            ));
            specs.push(new_items("New seasons"));
            specs.push(Spec::toggle("/seasonFolder", "Season folders"));
        }
    }
    specs.push(Spec::folder("/path", "Path"));
    specs.push(Spec::tags("/tags"));
    specs
}

fn new_items(label: &'static str) -> Spec {
    let choices = match label {
        "New albums" => names(api::MonitorNew::ALL),
        _ => names(&[api::MonitorNew::All, api::MonitorNew::None]),
    };
    Spec::choice("/monitorNewItems", label, choices)
}

/// The lines that edit several at once. Each can stay as it is.
pub fn bulk_specs(app: AppType, refs: &Refs, cx: &App) -> Vec<Spec> {
    let keep = |mut choices: Vec<Choice>| {
        choices.insert(0, Choice::new(Value::Null, "No change"));
        choices
    };
    let yes_no = || keep(vec![Choice::new(true, "Yes"), Choice::new(false, "No")]);
    let mut specs = vec![
        Spec::choice("/monitored", "Monitored", yes_no()),
        Spec::choice(
            "/qualityProfileId",
            "Quality profile",
            keep(refs.profile_choices(cx)),
        ),
    ];
    match app {
        AppType::Radarr => specs.push(Spec::choice(
            "/minimumAvailability",
            "Minimum availability",
            keep(availability()),
        )),
        AppType::Lidarr => specs.push(Spec::choice(
            "/metadataProfileId",
            "Metadata profile",
            keep(refs.metadata_choices(cx)),
        )),
        _ => {
            specs.push(Spec::choice(
                "/seriesType",
                "Series type",
                keep(names(api::SeriesType::ALL)),
            ));
            specs.push(Spec::choice("/seasonFolder", "Season folders", yes_no()));
            specs.push(Spec::choice(
                SEASONS,
                "Monitor episodes",
                keep(monitor(app)),
            ));
        }
    }
    specs.push(Spec::choice(
        "/rootFolderPath",
        "Root folder",
        keep(refs.root_choices(cx)),
    ));
    specs.push(Spec::toggle("/moveFiles", "Move the files too"));
    specs.push(Spec::tags("/tags"));
    specs.push(Spec::choice(
        "/applyTags",
        "Apply tags",
        names(ApplyTags::ALL),
    ));
    specs
}

/// An empty bulk edit for the form.
pub fn bulk_start() -> Value {
    json!({ "applyTags": ApplyTags::Add, "tags": [], "moveFiles": false })
}

/// Where the form for several series keeps which episodes to monitor.
const SEASONS: &str = "/episodes";

/// The request that monitors other episodes of several series, when the form asks for it. `chosen`
/// says whether each of them is monitored, since the request sets that too.
pub fn season_pass(arr: &Arr, chosen: &[(i64, bool)], form: &Value) -> Option<Write> {
    let monitor = form.pointer(SEASONS).filter(|monitor| !monitor.is_null())?;
    let monitored = form["monitored"].as_bool();
    let series = chosen.iter().map(|(id, before)| {
        json!({ "id": id, "monitored": monitored.unwrap_or(*before), "seasons": [] })
    });
    let pass = json!({
        "series": series.collect::<Vec<_>>(), "monitoringOptions": { "monitor": monitor }
    });
    Some(api::sonarr::season_pass(
        arr,
        &serde_json::from_value(pass).ok()?,
    ))
}

/// Turns what the form holds into the request. Tags count only when some were chosen.
pub fn bulk_edit(arr: &Arr, ids: &[i64], form: &Value) -> Option<Write> {
    let mut form = form.clone();
    let object = form.as_object_mut()?;
    let no_tags = object
        .get("tags")
        .and_then(Value::as_array)
        .is_none_or(Vec::is_empty);
    if no_tags && object.get("applyTags") != Some(&json!("replace")) {
        object.remove("tags");
        object.remove("applyTags");
    }
    object.remove(&SEASONS[1..]);
    object.retain(|_, value| !value.is_null());
    Some(match arr.app {
        AppType::Lidarr => {
            object.insert("artistIds".into(), json!(ids));
            api::lidarr::edit_artists(arr, &serde_json::from_value::<ArtistEditor>(form).ok()?)
        }
        AppType::Sonarr => {
            object.insert("seriesIds".into(), json!(ids));
            api::sonarr::edit_series(arr, &serde_json::from_value::<SeriesEditor>(form).ok()?)
        }
        _ => {
            object.insert("movieIds".into(), json!(ids));
            api::radarr::edit_movies(arr, &serde_json::from_value::<MovieEditor>(form).ok()?)
        }
    })
}

pub fn delete(arr: &Arr, ids: &[i64], files: bool, exclude: bool) -> Write {
    match arr.app {
        AppType::Lidarr => api::lidarr::delete_artists(arr, ids, files, exclude),
        AppType::Sonarr => api::sonarr::delete_all_series(arr, ids, files, exclude),
        _ => api::radarr::delete_movies(arr, ids, files, exclude),
    }
}

/// Reads the metadata again, for some or for the whole library.
pub fn refresh(arr: &Arr, ids: Option<&[i64]>) -> Write<Command> {
    match (arr.app, ids) {
        (AppType::Lidarr, None) => api::lidarr::refresh(arr, None),
        (AppType::Sonarr, None) => api::sonarr::refresh(arr, None),
        (AppType::Lidarr, Some([id])) => api::lidarr::refresh(arr, Some(*id)),
        (AppType::Sonarr, Some([id])) => api::sonarr::refresh(arr, Some(*id)),
        (AppType::Lidarr, Some(ids)) => arr
            .command(
                "BulkRefreshArtist",
                json!({ "artistIds": ids }),
                "Refresh artists",
            )
            .invalidates(arr.path("artist")),
        (AppType::Sonarr, Some(ids)) => arr
            .command(
                "RefreshSeries",
                json!({ "seriesIds": ids }),
                "Refresh series",
            )
            .invalidates(arr.path("series")),
        (_, ids) => api::radarr::refresh(arr, ids),
    }
}

/// Looks for the files of one item on the server's disk.
pub fn rescan(arr: &Arr, id: i64) -> Write<Command> {
    match arr.app {
        AppType::Lidarr => api::lidarr::rescan(arr, id),
        AppType::Sonarr => api::sonarr::rescan(arr, id),
        _ => api::radarr::rescan(arr, id),
    }
}

/// The day of a moment. Release dates are days, which no time zone may move.
pub fn day_of(when: &When, exact: bool) -> Option<jiff::civil::Date> {
    let time = jiff::Timestamp::from_second(when.seconds()?).ok()?;
    let zone = match exact && !when.is_day() {
        true => format::now().time_zone().clone(),
        false => jiff::tz::TimeZone::UTC,
    };
    let day = time.to_zoned(zone).date();
    (day.year() > 1900).then_some(day)
}

pub fn zoned(when: &When) -> Option<jiff::Zoned> {
    let time = jiff::Timestamp::from_second(when.seconds()?).ok()?;
    let time = time.to_zoned(format::now().time_zone().clone());
    (time.year() > 1900).then_some(time)
}

pub fn ago(when: &When) -> String {
    zoned(when).map_or_else(String::new, |time| format::ago(time.timestamp()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_with_little_in_it_still_makes_a_row() {
        let movie: Movie = serde_json::from_value(json!({ "id": 7 })).unwrap_or_default();
        let item = Item::from(movie);
        assert_eq!(item.title, "#7");
        assert_eq!(item.poster, None);
        assert_eq!((item.size, item.added, item.missing), (0, 0, false));
    }

    #[test]
    fn other_episodes_are_monitored_without_changing_the_series() {
        let arr = Arr::new(&model::ServerId("s".into()), AppType::Sonarr);
        let chosen = [(1, true), (2, false)];
        let mut form = bulk_start();
        assert!(season_pass(&arr, &chosen, &form).is_none());
        form["episodes"] = "future".into();
        let sent = season_pass(&arr, &chosen, &form).and_then(|write| write.raw.body);
        let sent: Value = sent
            .and_then(|body| serde_json::from_str(&body).ok())
            .unwrap_or_default();
        assert_eq!(sent["series"][0]["monitored"], true);
        assert_eq!(sent["series"][1]["monitored"], false);
        assert_eq!(sent["monitoringOptions"]["monitor"], "future");
        let edit = bulk_edit(&arr, &[1, 2], &form).and_then(|write| write.raw.body);
        assert!(!edit.unwrap_or_default().contains("episodes"));
    }

    #[test]
    fn a_bulk_edit_sends_only_what_changed() {
        let arr = Arr::new(&model::ServerId("a".into()), AppType::Radarr);
        let mut form = bulk_start();
        form["monitored"] = json!(false);
        let body = |form: &Value| {
            let write = bulk_edit(&arr, &[1, 2], form);
            let body = write.and_then(|write| write.raw.body).unwrap_or_default();
            serde_json::from_str::<Value>(&body).unwrap_or_default()
        };
        let sent = body(&form);
        assert_eq!(sent["movieIds"], json!([1, 2]));
        assert_eq!(sent["monitored"], json!(false));
        assert!(sent.get("tags").is_none_or(Value::is_null));
        form["applyTags"] = json!("replace");
        assert_eq!(body(&form)["applyTags"], json!("replace"));
    }

    #[test]
    fn a_release_day_stays_in_every_time_zone() {
        let day = |text: &str| day_of(&When(text.to_owned()), false).map(|day| day.to_string());
        assert_eq!(day("2026-01-01T00:00:00Z").as_deref(), Some("2026-01-01"));
        assert_eq!(day("0001-01-01T00:00:00Z"), None);
        assert_eq!(day(""), None);
    }
}
