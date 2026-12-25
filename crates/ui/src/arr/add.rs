//! Adding: search by title, the lists of Radarr, and the form that says how to add.

use std::sync::Arc;
use std::time::Duration;

use api::{Album, Arr, Artist, ImportListMovies, Movie, Series};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, Entity, SharedString, Subscription, Task, UniformListScrollHandle,
    Window, div, px, uniform_list,
};
use model::AppType;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::edit::{form_sheet, send_form};
use super::item::{self, POSTER, Refs, monitor, name_or, picture, shape, words};
use super::library::{Card, card, columns};
use super::{Page as ArrPage, open_item, open_page};
use crate::action::Action;
use crate::form::{Choice, Form, Spec, names};
use crate::kit::{
    Chip, FieldEvent, Icon, IconButton, Keyboard, Poster, Row, Scaffold, Section, SectionList,
    Sections, Shape, TextField, Type as _, col, content_width, empty, line, pull, skeleton_grid,
    skeleton_rows,
};
use crate::load::{self, Remote};
use crate::shell::{self, Page};
use crate::theme::ActiveTheme as _;
use crate::{Services, format, prefs};

/// Something a search found.
#[derive(Clone)]
pub enum Hit {
    Movie(Movie),
    Series(Series),
    Artist(Artist),
    Album(Album),
}

impl Hit {
    fn title(&self) -> String {
        match self {
            Self::Movie(movie) => movie.title_and_year(),
            Self::Series(series) if series.year > 0 => {
                format!("{} ({})", series.title, series.year)
            }
            Self::Series(series) => series.title.clone(),
            Self::Artist(artist) => artist.artist_name.clone(),
            Self::Album(album) => album.title.clone(),
        }
    }

    /// Whether it is in the library.
    pub fn known(&self) -> bool {
        self.id() > 0
    }

    /// Its id in the library, or zero.
    fn id(&self) -> i64 {
        match self {
            Self::Movie(movie) => movie.id,
            Self::Series(series) => series.id,
            Self::Artist(artist) => artist.id,
            Self::Album(album) => album.id,
        }
    }

    fn line(&self) -> String {
        match self {
            Self::Movie(movie) => format::joined([movie.studio.clone(), movie.genres.join(", ")]),
            Self::Series(series) => format::joined([
                series.network.clone(),
                match series
                    .seasons
                    .iter()
                    .filter(|season| season.season_number != Some(0))
                    .count()
                {
                    0 => String::new(),
                    count => format::count(count, "season", "seasons"),
                },
            ]),
            Self::Artist(artist) => {
                format::joined([artist.artist_type.clone(), artist.disambiguation.clone()])
            }
            Self::Album(album) => format::joined([
                album
                    .artist
                    .as_ref()
                    .map(|artist| artist.artist_name.clone())
                    .unwrap_or_default(),
                album.album_type.clone(),
                item::day_of(&album.release_date, false)
                    .map(format::date)
                    .unwrap_or_default(),
            ]),
        }
    }

    fn overview(&self) -> &str {
        match self {
            Self::Movie(movie) => &movie.overview,
            Self::Series(series) => &series.overview,
            Self::Artist(artist) => &artist.overview,
            Self::Album(album) => &album.overview,
        }
    }

    fn poster(&self) -> Option<SharedString> {
        let (images, remote) = match self {
            Self::Movie(movie) => (&movie.images, &movie.remote_poster),
            Self::Series(series) => (&series.images, &series.remote_poster),
            Self::Artist(artist) => (&artist.images, &artist.remote_poster),
            Self::Album(album) => (&album.images, &album.remote_cover),
        };
        match remote.is_empty() {
            false => Some(remote.clone().into()),
            true => picture(images, POSTER),
        }
    }
}

/// What the user chose last time, for the next one.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Last {
    root: Option<String>,
    profile: Option<i64>,
    metadata: Option<i64>,
    monitor: Option<String>,
    availability: Option<String>,
    season_folder: Option<bool>,
    search: Option<bool>,
}

fn last_key(arr: &Arr) -> String {
    format!("add/{}", arr.id.0)
}

/// The names of the switch that searches right after adding.
fn search_name(app: AppType) -> &'static str {
    match app {
        AppType::Lidarr => "searchForMissingAlbums",
        AppType::Sonarr => "searchForMissingEpisodes",
        _ => "searchForMovie",
    }
}

fn add_specs(arr: &Arr, hit: &Hit, refs: &Refs, cx: &App) -> Vec<Spec> {
    // An album carries its artist, and that is what goes into a folder.
    let base = if matches!(hit, Hit::Album(_)) {
        "/artist"
    } else {
        ""
    };
    let known_artist = matches!(
        hit,
        Hit::Album(album) if album.artist.as_ref().is_some_and(|artist| artist.id > 0)
    );
    let mut specs = Vec::new();
    if !known_artist {
        specs.push(Spec::choice(
            format!("{base}/rootFolderPath"),
            "Folder",
            refs.root_choices(cx),
        ));
        specs.push(Spec::choice(
            format!("{base}/qualityProfileId"),
            "Quality profile",
            refs.profile_choices(cx),
        ));
        if arr.app == AppType::Lidarr {
            specs.push(Spec::choice(
                format!("{base}/metadataProfileId"),
                "Metadata profile",
                refs.metadata_choices(cx),
            ));
        }
        let mut choices = monitor(arr.app);
        if arr.app == AppType::Sonarr {
            choices.push(Choice::new("skip", "Chosen seasons"));
        }
        specs.push(Spec::choice(
            format!("{base}/addOptions/monitor"),
            "Monitor",
            choices,
        ));
    }
    match hit {
        Hit::Movie(_) => specs.push(Spec::choice(
            "/minimumAvailability",
            "Minimum availability",
            item::availability(),
        )),
        Hit::Series(series) => {
            specs.extend(series.seasons.iter().enumerate().map(|(index, season)| {
                Spec::toggle(
                    format!("/seasons/{index}/monitored"),
                    super::detail::season_name(season.season_number.unwrap_or(0)),
                )
                .when("/addOptions/monitor", "skip")
            }));
            specs.push(Spec::choice(
                "/seriesType",
                "Series type",
                names(api::SeriesType::ALL),
            ));
            specs.push(Spec::toggle("/seasonFolder", "Season folders"));
        }
        _ => {}
    }
    if !known_artist {
        specs.push(Spec::tags(format!("{base}/tags")));
    }
    let search = match hit {
        Hit::Album(_) => "searchForNewAlbum",
        _ => search_name(arr.app),
    };
    specs.push(Spec::toggle(
        format!("/addOptions/{search}"),
        "Search right away",
    ));
    specs
}

/// Fills in what the server does not know yet, from the last time or the first there is.
fn fill(arr: &Arr, form: &mut Form, refs: &RefsCopy, album: bool, cx: &mut Context<Form>) {
    let last: Last = prefs::get(&last_key(arr), cx);
    let base = if album { "/artist" } else { "" };
    let empty = |form: &Form, at: &str| match form.at(at) {
        Value::Null => true,
        Value::String(text) => text.is_empty(),
        Value::Number(number) => number.as_i64() == Some(0),
        _ => false,
    };
    let chosen = |wanted: Option<Value>, choices: &[Choice]| {
        wanted
            .filter(|wanted| choices.iter().any(|choice| choice.value == *wanted))
            .or_else(|| choices.first().map(|choice| choice.value.clone()))
    };
    let mut set = |at: String, value: Option<Value>, form: &mut Form| {
        if let Some(value) = value.filter(|_| empty(form, &at)) {
            form.set(&at, value, cx);
        }
    };
    set(
        format!("{base}/rootFolderPath"),
        chosen(last.root.map(Into::into), &refs.roots),
        form,
    );
    set(
        format!("{base}/qualityProfileId"),
        chosen(last.profile.map(Into::into), &refs.profiles),
        form,
    );
    if arr.app == AppType::Lidarr {
        set(
            format!("{base}/metadataProfileId"),
            chosen(last.metadata.map(Into::into), &refs.metadata),
            form,
        );
    }
}

/// Asks how to add something, and adds it.
pub fn add_sheet(arr: &Arr, hit: Hit, refs: &Entity<Refs>, cx: &mut App) {
    let last: Last = prefs::get(&last_key(arr), cx);
    let album = matches!(hit, Hit::Album(_));
    let mut record = match &hit {
        Hit::Movie(movie) => serde_json::to_value(movie),
        Hit::Series(series) => serde_json::to_value(series),
        Hit::Artist(artist) => serde_json::to_value(artist),
        Hit::Album(album) => serde_json::to_value(album),
    }
    .unwrap_or_default();
    let search = last.search.unwrap_or(true);
    let start = last.monitor.clone().map(Value::from).unwrap_or_else(|| {
        monitor(arr.app)
            .first()
            .map(|choice| choice.value.clone())
            .unwrap_or_default()
    });
    record["monitored"] = true.into();
    record["addOptions"] = match &hit {
        Hit::Album(_) => json!({ "searchForNewAlbum": search }),
        _ => json!({ "monitor": start, search_name(arr.app): search }),
    };
    match &hit {
        Hit::Movie(_) => {
            record["minimumAvailability"] = last
                .availability
                .clone()
                .unwrap_or("released".to_owned())
                .into();
        }
        Hit::Series(_) => {
            record["seasonFolder"] = last.season_folder.unwrap_or(true).into();
        }
        Hit::Album(_) => {
            record["artist"]["monitored"] = true.into();
            record["artist"]["addOptions"] = json!({ "monitor": start });
        }
        Hit::Artist(_) => {}
    }
    let form = cx.new(|cx| {
        let mut form = Form::new(arr, &record, add_specs(arr, &hit, refs.read(cx), cx), cx);
        fill(arr, &mut form, &read_refs(refs, cx), album, cx);
        // Profiles and folders may still be on their way.
        let (arr, hit) = (arr.clone(), hit.clone());
        cx.observe(refs, move |form: &mut Form, refs, cx| {
            let specs = add_specs(&arr, &hit, refs.read(cx), cx);
            form.set_specs(specs, cx);
            fill(&arr, form, &read_refs(&refs, cx), album, cx);
        })
        .detach();
        form
    });
    let title = hit.title();
    let arr = arr.clone();
    form_sheet(
        title.clone(),
        "Add",
        form,
        "add",
        move |form, cx| {
            let value = form.read(cx).value().clone();
            let base = if album { &value["artist"] } else { &value };
            if base["rootFolderPath"].as_str().is_none_or(str::is_empty)
                && base["id"].as_i64().unwrap_or(0) == 0
            {
                return form.update(cx, |form, cx| {
                    form.set_error(Some("The server has no root folder"), cx);
                });
            }
            let text = |value: &Value| value.as_str().map(str::to_owned);
            let last = Last {
                root: text(&base["rootFolderPath"]),
                profile: base["qualityProfileId"].as_i64(),
                metadata: base["metadataProfileId"].as_i64(),
                monitor: text(&base["addOptions"]["monitor"])
                    // Which seasons were chosen says nothing about the next series.
                    .filter(|monitor| monitor != "skip"),
                availability: text(&value["minimumAvailability"]),
                season_folder: value["seasonFolder"].as_bool(),
                search: value["addOptions"]
                    .as_object()
                    .and_then(|options| options.values().find_map(Value::as_bool)),
            };
            prefs::set(&last_key(&arr), &last, cx);
            let opened = arr.clone();
            let then = move |id: i64, cx: &mut App| {
                if id > 0 {
                    shell::toast_with("Added", "Open", move |_, cx| open_item(&opened, id, cx), cx);
                }
            };
            macro_rules! send {
                ($record:ty, $add:path, $id:ident) => {{
                    if let Ok(record) = serde_json::from_value::<$record>(value) {
                        send_form(
                            form,
                            $add(&arr, &record),
                            "add",
                            "",
                            move |added, cx| {
                                if let Some(added) = added {
                                    then(added.$id, cx);
                                }
                            },
                            cx,
                        );
                    }
                }};
            }
            match &hit {
                Hit::Movie(_) => send!(Movie, api::radarr::add_movie, id),
                Hit::Series(_) => send!(Series, api::sonarr::add_series, id),
                Hit::Artist(_) => send!(Artist, api::lidarr::add_artist, id),
                Hit::Album(_) => send!(Album, api::lidarr::add_album, artist_id),
            }
        },
        cx,
    );
}

/// A copy of what the references hold, so the form can change while it reads them.
fn read_refs(refs: &Entity<Refs>, cx: &App) -> RefsCopy {
    let refs = refs.read(cx);
    RefsCopy {
        roots: refs.root_choices(cx),
        profiles: refs.profile_choices(cx),
        metadata: refs.metadata_choices(cx),
    }
}

struct RefsCopy {
    roots: Vec<Choice>,
    profiles: Vec<Choice>,
    metadata: Vec<Choice>,
}

pub struct Add {
    arr: Arr,
    field: Entity<TextField>,
    /// What was asked last.
    term: String,
    hits: Option<Entity<Remote<Vec<Hit>>>>,
    refs: Entity<Refs>,
    waiting: Option<Task<()>>,
    list: Sections,
    _watch: Vec<Subscription>,
}

impl Add {
    pub fn new(arr: Arr, query: String, cx: &mut Context<Self>) -> Self {
        let words = words(arr.app);
        let field = cx.new(|cx| {
            TextField::new("", cx)
                .placeholder(match arr.app {
                    AppType::Lidarr => "Search artists and albums".to_owned(),
                    _ => format!("Search new {}", words.many),
                })
                .keyboard(Keyboard::Search)
                .value(query.clone())
                .bare()
                .autofocus()
        });
        let refs = cx.new(|cx| Refs::new(&arr, cx));
        let watch = vec![
            cx.subscribe(&field, |this: &mut Self, _, event, cx| match event {
                FieldEvent::Submit => this.search(Duration::ZERO, cx),
                FieldEvent::Changed => this.search(Duration::from_millis(450), cx),
            }),
        ];
        let mut this = Self {
            arr,
            field,
            term: String::new(),
            hits: None,
            refs,
            waiting: None,
            list: Sections::default(),
            _watch: watch,
        };
        if !query.is_empty() {
            this.search(Duration::ZERO, cx);
        }
        this
    }

    /// Asks once the typing pauses. The server passes each question on to a public database.
    fn search(&mut self, after: Duration, cx: &mut Context<Self>) {
        self.waiting = Some(cx.spawn(async move |this, cx| {
            if !after.is_zero() {
                cx.background_executor().timer(after).await;
            }
            this.update(cx, |this, cx| {
                let term = this.field.read(cx).trimmed().to_owned();
                if term == this.term {
                    return;
                }
                this.term = term.clone();
                this._watch.truncate(1);
                if term.len() < 2 {
                    this.hits = None;
                    cx.notify();
                    return;
                }
                let hits = lookup(&this.arr, &term, cx);
                this._watch.push(cx.observe(&hits, |this, hits, cx| {
                    let count = hits.read(cx).value().map_or(0, |all| all.len());
                    this.list.set(vec![Section::new("", count)]);
                    cx.notify();
                }));
                this.hits = Some(hits);
                this.list.scroll_to_top();
                cx.notify();
            })
            .ok();
        }));
    }
}

/// Asks the server for what it could add.
pub fn lookup(arr: &Arr, term: &str, cx: &mut App) -> Entity<Remote<Vec<Hit>>> {
    match arr.app {
        AppType::Lidarr => Remote::map(
            api::lidarr::lookup(arr, term),
            |list| {
                list.into_iter()
                    .filter_map(|hit| match (hit.artist, hit.album) {
                        (_, Some(album)) => Some(Hit::Album(*album)),
                        (Some(artist), None) => Some(Hit::Artist(*artist)),
                        _ => None,
                    })
                    .collect()
            },
            cx,
        ),
        AppType::Sonarr => Remote::map(
            api::sonarr::lookup(arr, term),
            |list| list.into_iter().map(Hit::Series).collect(),
            cx,
        ),
        _ => Remote::map(
            api::radarr::lookup(arr, term),
            |list| list.into_iter().map(Hit::Movie).collect(),
            cx,
        ),
    }
}

/// A line for something a search found. A tap adds it, or opens it when it is there already.
pub fn hit_row(arr: &Arr, index: usize, hit: &Hit, refs: &Entity<Refs>, cx: &App) -> AnyElement {
    let scheme = cx.scheme();
    let there = hit.id() > 0;
    let (arr, tapped, refs) = (arr.clone(), hit.clone(), refs.clone());
    let title: SharedString = name_or(&hit.title(), 0);
    Row::new(("hit", index), title.clone())
        .line(hit.line())
        .when(there, |row| {
            row.colored_line("In the library", scheme.primary)
        })
        .below(
            div()
                .body_small()
                .text_color(scheme.on_surface_variant)
                .line_clamp(2)
                .text_ellipsis()
                .child(hit.overview().trim().to_owned()),
        )
        .leading(
            Poster::new(
                None,
                hit.poster(),
                title,
                match hit {
                    Hit::Movie(_) | Hit::Series(_) => Shape::Poster,
                    _ => Shape::Square,
                },
                px(56.),
            )
            .radius(px(6.)),
        )
        .on_click(move |_, _, cx| match (&tapped, there) {
            (Hit::Album(album), true) => open_page(
                &arr,
                ArrPage::Album {
                    artist: album.artist_id,
                    album: album.id,
                },
                cx,
            ),
            (hit, true) => open_item(&arr, hit.id(), cx),
            (hit, false) => add_sheet(&arr, hit.clone(), &refs, cx),
        })
        .into_any_element()
}

impl Page for Add {}

impl Render for Add {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let words = words(self.arr.app);
        let body = match self.hits.clone() {
            None => {
                empty(Icon::Search, format!("Find {} to add", words.many), cx).into_any_element()
            }
            Some(hits) => {
                let (list, arr, refs) = (&self.list, self.arr.clone(), self.refs.clone());
                load::view(
                    &hits,
                    window,
                    cx,
                    |cx| skeleton_rows(Some((px(56.), px(84.))), cx).into_any_element(),
                    |all, _, cx| {
                        if all.is_empty() {
                            return empty(Icon::Search, "Nothing found", cx).into_any_element();
                        }
                        SectionList::new(list, move |_, row, _, cx| match all.get(row) {
                            Some(hit) => hit_row(&arr, row, hit, &refs, cx),
                            None => div().into_any_element(),
                        })
                        .into_any_element()
                    },
                )
            }
        };
        let radarr = self.arr.app == AppType::Radarr;
        let (arr, collections) = (self.arr.clone(), self.arr.clone());
        Scaffold::new("Add")
            .title_view(self.field.clone())
            .actions(radarr.then(|| {
                IconButton::new("collections", Icon::VideoLibrary, "Collections")
                    .on_click(move |_, _, cx| open_page(&collections, ArrPage::Collections, cx))
                    .into_any_element()
            }))
            .actions(radarr.then(|| {
                IconButton::new("discover", Icon::AutoAwesome, "Discover")
                    .on_click(move |_, _, cx| open_page(&arr, ArrPage::Discover, cx))
                    .into_any_element()
            }))
            .body(body)
    }
}

/// Adds a movie that is known by its number at TMDB alone.
pub fn add_by_tmdb(arr: &Arr, tmdb: i64, refs: &Entity<Refs>, cx: &mut App) {
    let client = cx.global::<Services>().client.clone();
    let found = client.load(&api::radarr::lookup_tmdb(arr, tmdb), model::Policy::Fresh);
    let (arr, refs) = (arr.clone(), refs.clone());
    crate::action::run(
        format!("lookup {tmdb}"),
        found,
        move |found, cx| match found {
            Ok(found) if found.value.id > 0 => open_item(&arr, found.value.id, cx),
            Ok(found) => add_sheet(&arr, Hit::Movie(found.value), &refs, cx),
            Err(error) => shell::toast(error.to_string(), cx),
        },
        cx,
    );
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Source {
    All,
    Trending,
    Popular,
    Recommended,
    Lists,
}

pub struct Discover {
    arr: Arr,
    movies: Entity<Remote<Vec<ImportListMovies>>>,
    refs: Entity<Refs>,
    source: Source,
    rows: Arc<Vec<usize>>,
    scroll: UniformListScrollHandle,
    _watch: Subscription,
}

impl Discover {
    pub fn new(arr: Arr, cx: &mut Context<Self>) -> Self {
        let movies = Remote::map(
            api::radarr::discover(&arr),
            |list| {
                let mut all: Vec<_> = list
                    .into_iter()
                    .filter(|movie| !movie.is_existing && !movie.is_excluded)
                    .collect();
                all.sort_by(|a, b| b.popularity.total_cmp(&a.popularity));
                all
            },
            cx,
        );
        let watch = cx.observe(&movies, |this: &mut Self, _, cx| this.arrange(cx));
        Self {
            refs: cx.new(|cx| Refs::new(&arr, cx)),
            arr,
            movies,
            source: Source::All,
            rows: Arc::default(),
            scroll: UniformListScrollHandle::new(),
            _watch: watch,
        }
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let source = self.source;
        let all = self.movies.read(cx).value().cloned().unwrap_or_default();
        self.rows = Arc::new(
            all.iter()
                .enumerate()
                .filter(|(_, movie)| match source {
                    Source::All => true,
                    Source::Trending => movie.is_trending,
                    Source::Popular => movie.is_popular,
                    Source::Recommended => movie.is_recommendation,
                    Source::Lists => !movie.lists.is_empty(),
                })
                .map(|(index, _)| index)
                .collect(),
        );
        cx.notify();
    }

    fn hide(arr: &Arr, movie: &ImportListMovies, cx: &mut App) {
        let exclusion = api::ImportListExclusion {
            tmdb_id: movie.tmdb_id,
            movie_title: movie.title.clone(),
            movie_year: movie.year,
            ..api::ImportListExclusion::default()
        };
        let write = arr
            .add(&exclusion, false)
            .invalidates(arr.path("importlist/movie"));
        let title = movie.title.clone();
        shell::confirm(
            "Hide this movie?",
            format!("{title} goes on the list of exclusions."),
            "Hide",
            move |_, cx| Action::new(write.clone()).done("Hidden").run(cx),
            cx,
        );
    }
}

impl Page for Discover {}

impl Render for Discover {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (columns, side) = columns(content_width(window), 128.);
        let (rows, scroll, arr, refs) = (
            self.rows.clone(),
            self.scroll.clone(),
            self.arr.clone(),
            self.refs.clone(),
        );
        let foot = cx.theme().foot.get();
        let remote = self.movies.clone();
        let body = load::view(
            &remote,
            window,
            cx,
            move |cx| skeleton_grid(columns, side, side * 1.5, cx).into_any_element(),
            |all, _, cx| {
                if rows.is_empty() {
                    return empty(Icon::AutoAwesome, "Nothing to discover", cx).into_any_element();
                }
                uniform_list(
                    "discover",
                    rows.len().div_ceil(columns),
                    move |range, _, cx| {
                        range
                            .map(|line_index| {
                                line()
                                    .px(px(16.))
                                    .pt(px(12.))
                                    .gap(px(12.))
                                    .children(
                                        rows.iter()
                                            .skip(line_index * columns)
                                            .take(columns)
                                            .filter_map(|row| all.get(*row))
                                            .map(|movie| {
                                                let (arr_tap, refs, tmdb) =
                                                    (arr.clone(), refs.clone(), movie.tmdb_id);
                                                let (arr_hold, held) = (arr.clone(), movie.clone());
                                                card(
                                                    &arr,
                                                    Card {
                                                        id: movie.tmdb_id,
                                                        title: name_or(&movie.title, movie.tmdb_id),
                                                        subtitle: match movie.year {
                                                            0 => SharedString::default(),
                                                            year => year.to_string().into(),
                                                        },
                                                        poster: match movie.remote_poster.is_empty()
                                                        {
                                                            true => picture(&movie.images, POSTER),
                                                            false => Some(
                                                                movie.remote_poster.clone().into(),
                                                            ),
                                                        },
                                                        shape: shape(AppType::Radarr),
                                                        width: side,
                                                    },
                                                    cx,
                                                )
                                                .on_click(move |_, _, cx| {
                                                    add_by_tmdb(&arr_tap, tmdb, &refs, cx);
                                                })
                                                .map(|this| {
                                                    crate::kit::held(this, move |_, _, cx| {
                                                        Self::hide(&arr_hold, &held, cx);
                                                    })
                                                })
                                            }),
                                    )
                                    .into_any_element()
                            })
                            .collect()
                    },
                )
                .track_scroll(&scroll)
                .size_full()
                .pb(foot + px(12.))
                .into_any_element()
            },
        );
        let sources = [
            ("All", Source::All),
            ("Trending", Source::Trending),
            ("Popular", Source::Popular),
            ("Recommended", Source::Recommended),
            ("Lists", Source::Lists),
        ];
        let now = self.source;
        let chips = line()
            .id("sources")
            .flex_none()
            .overflow_x_scroll()
            .gap(px(8.))
            .px(px(16.))
            .children(sources.into_iter().map(|(label, source)| {
                Chip::new(label, label)
                    .selected(now == source)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.source = source;
                        this.scroll
                            .scroll_to_item_strict(0, gpui::ScrollStrategy::Top);
                        this.arrange(cx);
                    }))
            }));
        let scroll = self.scroll.clone();
        let refreshing = remote.read(cx).refreshing();
        Scaffold::new("Discover")
            .below_bar(chips)
            .body(col().size_full().child(pull::refreshable(
                "discover-pull",
                refreshing,
                move || scroll.0.borrow().base_handle.offset().y >= px(0.),
                move |_, cx| load::refresh(&remote, cx),
                body,
            )))
    }
}
