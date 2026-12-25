//! One movie, series, artist or album.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use api::{
    Album, Arr, Artist, Credit, CreditKind, Episode, ExtraFile, HistoryItem, Movie, Series, Track,
};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, Pixels, ScrollHandle, SharedString, Subscription,
    Window, div, linear_color_stop, linear_gradient, px,
};
use model::Write;
use serde_json::json;

use super::files::{self, File};
use super::item::{self, POSTER, Refs, WIDE, picture};
use super::{Page as ArrPage, Target, activity, edit, open_page};
use crate::action::Action;
use crate::kit::{
    Button, Chip, Foot, Icon, IconButton, Poster, Row, Scaffold, Section, SectionList, Sections,
    Shape, Switch, Type as _, col, content_width, group_header, line, linear_progress, pull,
    ripple, said, skeleton_rows, stale_line,
};
use crate::load::{self, Remote};
use crate::shell::{self, MenuItem, Page};
use crate::theme::ActiveTheme as _;
use crate::{Services, format, hub};

/// From this width the page shows two columns.
const WIDE_PAGE: f32 = 840.;

struct Hero {
    title: SharedString,
    lines: Vec<String>,
    poster: Option<SharedString>,
    backdrop: Option<SharedString>,
    shape: Shape,
}

fn hero(arr: &Arr, hero: Hero, width: Pixels, cx: &App) -> AnyElement {
    let light: gpui::Hsla = gpui::rgb(0xf2f2f2).into();
    // Room for large text.
    let scale = cx.theme().font_scale.max(1.);
    let height = px(220. + 120. * (scale - 1.));
    let has_backdrop = hero.backdrop.is_some();
    let scheme = cx.scheme();
    let text = if has_backdrop {
        light
    } else {
        scheme.on_surface
    };
    div()
        .relative()
        .flex_none()
        .w(width)
        .h(height)
        .overflow_hidden()
        .bg(scheme.container_high)
        .when(has_backdrop, |this| {
            this.child(
                Poster::new(Some(arr.id.clone()), hero.backdrop, "", Shape::Wide, width)
                    .height(height)
                    .radius(px(0.)),
            )
            .child(div().absolute().inset_0().bg(linear_gradient(
                180.,
                linear_color_stop(gpui::black().opacity(0.1), 0.),
                linear_color_stop(gpui::black().opacity(0.8), 1.),
            )))
        })
        .child(
            line()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .items_end()
                .gap(px(16.))
                .p(px(16.))
                .child(
                    Poster::new(
                        Some(arr.id.clone()),
                        hero.poster,
                        hero.title.clone(),
                        hero.shape,
                        px(match hero.shape {
                            Shape::Poster => 92.,
                            _ => 120.,
                        }),
                    )
                    .radius(px(10.)),
                )
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .text_color(text)
                        .child(
                            div()
                                .headline_small()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .line_clamp(if scale > 1.3 { 2 } else { 3 })
                                .text_ellipsis()
                                .child(hero.title),
                        )
                        .children(hero.lines.into_iter().filter(|line| !line.is_empty()).map(
                            |line| {
                                let line = SharedString::from(line);
                                div()
                                    .body_medium()
                                    .opacity(0.85)
                                    .line_clamp(2)
                                    .child(said(line.clone(), line))
                            },
                        )),
                ),
        )
        .into_any_element()
}

fn chips(id: &'static str, names: impl IntoIterator<Item = String>) -> Option<AnyElement> {
    let names: Vec<_> = names.into_iter().filter(|name| !name.is_empty()).collect();
    (!names.is_empty()).then(|| {
        line()
            .id(id)
            .w_full()
            .overflow_x_scroll()
            .gap(px(8.))
            .px(px(16.))
            .children(
                names
                    .into_iter()
                    .enumerate()
                    .map(|(index, name)| Chip::new(index, name)),
            )
            .into_any_element()
    })
}

fn small(text: String, cx: &App) -> Option<AnyElement> {
    (!text.is_empty()).then(|| {
        div()
            .px(px(16.))
            .py(px(2.))
            .body_small()
            .text_color(cx.scheme().on_surface_variant)
            .child(said(SharedString::from(text.clone()), text))
            .into_any_element()
    })
}

/// Says that a change to what the page shows was not sent yet, so nobody makes it twice.
fn waiting_line(arr: &Arr, kind: &str, id: i64, cx: &App) -> Option<AnyElement> {
    let scheme = cx.scheme();
    hub::waiting(&arr.id, kind, cx).contains(&id).then(|| {
        line()
            .id("waiting")
            .role(gpui::Role::Status)
            .aria_label(item::WAITING)
            .relative()
            .flex_none()
            .w_full()
            .min_h(px(48.))
            .gap(px(12.))
            .px(px(16.))
            .bg(scheme.secondary_container)
            .text_color(scheme.on_secondary_container)
            .cursor_pointer()
            .on_click(|_, _, cx| shell::open(crate::route::Route::Pending, cx))
            .child(Icon::CloudUpload.sized(px(20.), scheme.on_secondary_container))
            .child(div().body_medium().child(item::WAITING))
            .child(ripple(scheme.on_secondary_container, None))
            .into_any_element()
    })
}

/// A long text that opens with a tap.
fn overview(
    text: &str,
    open: bool,
    toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Option<AnyElement> {
    (!text.trim().is_empty()).then(|| {
        div()
            .id("overview")
            .role(gpui::Role::Button)
            .aria_label(text.trim().to_owned())
            .px(px(16.))
            .py(px(8.))
            .body_medium()
            .text_color(cx.scheme().on_surface)
            .cursor_pointer()
            .on_click(toggle)
            .child(
                div()
                    .when(!open, |this| this.line_clamp(4).text_ellipsis())
                    .child(text.trim().to_owned()),
            )
            .into_any_element()
    })
}

/// The two ways to search, below the title.
fn actions(
    search: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    manual: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    line()
        .gap(px(8.))
        .px(px(16.))
        .py(px(4.))
        .child(
            div().flex_1().child(
                Button::filled("search", "Search")
                    .icon(Icon::Search)
                    .wide()
                    .on_click(search),
            ),
        )
        .child(
            div().flex_1().child(
                Button::tonal("manual", "Choose")
                    .icon(Icon::ManageSearch)
                    .wide()
                    .on_click(manual),
            ),
        )
        .into_any_element()
}

fn monitored_row(
    on: bool,
    set: impl Fn(&bool, &mut Window, &mut App) + Clone + 'static,
) -> AnyElement {
    let tapped = set.clone();
    Row::new("monitored", "Monitored")
        .trailing(Switch::new("switch", on, "Monitored").on_change(set))
        .on_click(move |_, window, cx| tapped(&!on, window, cx))
        .into_any_element()
}

/// Sends a small change and shows it at once. When it fails, the server's answer comes back.
fn set_monitored(arr: &Arr, id: i64, on: bool, cx: &mut App) {
    if let Some(write) = item::bulk_edit(arr, &[id], &json!({ "monitored": on })) {
        Action::new(write).run(cx);
    }
}

fn command_menu(
    arr: &Arr,
    id: i64,
    title: SharedString,
    refs: Entity<Refs>,
    record: serde_json::Value,
) -> Vec<MenuItem> {
    let run = |write: Write<api::Command>, done: &'static str| {
        move |_: &mut Window, cx: &mut App| Action::new(write.clone()).done(done).run(cx)
    };
    let open = |page: ArrPage| {
        let arr = arr.clone();
        move |_: &mut Window, cx: &mut App| open_page(&arr, page.clone(), cx)
    };
    let mut items = vec![
        MenuItem::new("Edit", {
            let arr = arr.clone();
            move |_, cx| edit::edit_one(&arr, &record, &refs, cx)
        })
        .icon(Icon::Edit),
        MenuItem::new(
            "Update",
            run(item::refresh(arr, Some(&[id])), "Update started"),
        )
        .icon(Icon::Refresh),
        MenuItem::new("Look for files", run(item::rescan(arr, id), "Scan started"))
            .icon(Icon::FolderOpen),
        MenuItem::new(
            "Rename files",
            open(ArrPage::Rename {
                item: id,
                part: None,
                tags: false,
            }),
        )
        .icon(Icon::DriveFileRenameOutline),
    ];
    if arr.app == model::AppType::Lidarr {
        items.push(
            MenuItem::new(
                "Write tags",
                open(ArrPage::Rename {
                    item: id,
                    part: None,
                    tags: true,
                }),
            )
            .icon(Icon::Label),
        );
    }
    items.push(
        MenuItem::new(
            "Import files",
            open(ArrPage::Import {
                folder: String::new(),
                download: String::new(),
                item: Some(id),
                season: None,
            }),
        )
        .icon(Icon::Input),
    );
    items.push(
        MenuItem::new("Delete", {
            let arr = arr.clone();
            move |_, cx| {
                edit::delete_dialog(&arr, vec![id], Some(title.clone()), shell::pop, cx);
            }
        })
        .icon(Icon::Delete)
        .danger(),
    );
    items
}

fn rating(value: &Option<api::RatingChild>, name: &str, out_of: f64) -> String {
    match value {
        Some(rating) if rating.value > 0. => match out_of {
            10. => format!("{name} {:.1}", rating.value),
            _ => format!("{name} {:.0} %", rating.value),
        },
        _ => String::new(),
    }
}

/// The page around a detail: a bar with the menu, pull to refresh, the line for old content.
fn frame(
    title: SharedString,
    menu: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
    body: AnyElement,
) -> Scaffold {
    Scaffold::new(title)
        .actions(menu.map(|menu| {
            IconButton::new("more", Icon::MoreVert, "More")
                .on_click(move |event, window, cx| menu(event, window, cx))
                .into_any_element()
        }))
        .body(body)
}

// ---------------------------------------------------------------------------------------------

pub struct MoviePage {
    arr: Arr,
    id: i64,
    movie: Entity<Remote<Movie>>,
    files: Entity<Remote<Vec<File>>>,
    extras: Entity<Remote<Vec<ExtraFile>>>,
    credits: Entity<Remote<Vec<Credit>>>,
    history: Entity<Remote<Vec<HistoryItem>>>,
    refs: Entity<Refs>,
    open: bool,
    scroll: ScrollHandle,
    second: ScrollHandle,
    _watch: Vec<Subscription>,
}

impl MoviePage {
    pub fn new(arr: Arr, id: i64, cx: &mut Context<Self>) -> Self {
        let movie = Remote::new(api::radarr::movie(&arr, id), cx);
        let files = Remote::map(
            api::radarr::files(&arr, id),
            |list| list.into_iter().map(File::from).collect(),
            cx,
        );
        let extras = Remote::map(api::radarr::extra_files(&arr, id), |list| list.items, cx);
        let credits = Remote::map(
            api::radarr::credits(&arr, id),
            |list| {
                let mut all = list.items;
                all.sort_by_key(|credit| credit.order);
                all
            },
            cx,
        );
        let history = Remote::map(arr.history_of(id), |list| list.items, cx);
        let refs = cx.new(|cx| Refs::new(&arr, cx));
        let watch = vec![
            cx.observe(&movie, |_, _, cx| cx.notify()),
            cx.observe(&files, |_, _, cx| cx.notify()),
            cx.observe(&extras, |_, _, cx| cx.notify()),
            cx.observe(&credits, |_, _, cx| cx.notify()),
            cx.observe(&history, |_, _, cx| cx.notify()),
            cx.observe(&refs, |_, _, cx| cx.notify()),
        ];
        Self {
            arr,
            id,
            movie,
            files,
            extras,
            credits,
            history,
            refs,
            open: false,
            scroll: ScrollHandle::new(),
            second: ScrollHandle::new(),
            _watch: watch,
        }
    }

    fn people(&self, title: &'static str, kind: CreditKind, cx: &App) -> Vec<AnyElement> {
        let scheme = cx.scheme();
        let people: Vec<_> = self
            .credits
            .read(cx)
            .value()
            .into_iter()
            .flat_map(|credits| credits.iter())
            .filter(|credit| credit.kind == kind)
            .take(30)
            .map(|credit| {
                col()
                    .flex_none()
                    .w(px(88.))
                    .items_center()
                    .child(Poster::new(
                        Some(self.arr.id.clone()),
                        picture(&credit.images, &[api::CoverType::Headshot]),
                        credit.person_name.clone(),
                        Shape::Round,
                        px(72.),
                    ))
                    .child(
                        div()
                            .w_full()
                            .pt(px(4.))
                            .label_medium()
                            .text_center()
                            .truncate()
                            .text_color(scheme.on_surface)
                            .child(credit.person_name.clone()),
                    )
                    .child(
                        div()
                            .w_full()
                            .label_small()
                            .text_center()
                            .truncate()
                            .text_color(scheme.on_surface_variant)
                            .child(match credit.character.is_empty() {
                                true => credit.job.clone(),
                                false => credit.character.clone(),
                            }),
                    )
            })
            .collect();
        if people.is_empty() {
            return Vec::new();
        }
        vec![
            group_header(title, cx).into_any_element(),
            line()
                .id(title)
                .w_full()
                .items_start()
                .overflow_x_scroll()
                .gap(px(8.))
                .px(px(16.))
                .py(px(8.))
                .children(people)
                .into_any_element(),
        ]
    }

    fn about(&self, movie: &Movie, width: Pixels, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let ratings = movie.ratings.clone().unwrap_or_default();
        let runtime = match movie.runtime {
            0 => String::new(),
            minutes => format::duration(minutes * 60),
        };
        let year = if movie.year > 0 {
            movie.year.to_string()
        } else {
            String::new()
        };
        let mut parts = vec![hero(
            &self.arr,
            Hero {
                title: item::name_or(&movie.title, movie.id),
                lines: vec![
                    format::joined([year, runtime, movie.certification.clone()]),
                    movie
                        .collection
                        .as_ref()
                        .map(|collection| collection.title.clone())
                        .unwrap_or_default(),
                ],
                poster: picture(&movie.images, POSTER),
                backdrop: picture(&movie.images, WIDE),
                shape: Shape::Poster,
            },
            width,
            cx,
        )];
        let (arr, id) = (self.arr.clone(), self.id);
        let (manual, title) = (self.arr.clone(), movie.title_and_year());
        parts.push(
            div()
                .pt(px(8.))
                .child(actions(
                    move |_, _, cx| {
                        Action::new(api::radarr::search(&arr, &[id]))
                            .done("Search started")
                            .run(cx);
                    },
                    move |_, _, cx| {
                        open_page(
                            &manual,
                            ArrPage::Releases {
                                target: Target::Movie(id),
                                title: title.clone(),
                            },
                            cx,
                        );
                    },
                ))
                .into_any_element(),
        );
        let toggled = self.arr.clone();
        let movie_remote = self.movie.clone();
        parts.push(monitored_row(movie.monitored, move |on, _, cx| {
            movie_remote.update(cx, |movie, cx| {
                movie.edit(|movie| movie.monitored = *on, cx)
            });
            set_monitored(&toggled, id, *on, cx);
        }));
        parts.extend(chips(
            "facts",
            [
                rating(&ratings.imdb, "IMDb", 10.),
                rating(&ratings.tmdb, "TMDB", 100.),
                rating(&ratings.rotten_tomatoes, "RT", 100.),
                rating(&ratings.metacritic, "MC", 100.),
                self.refs
                    .read(cx)
                    .profile_name(movie.quality_profile_id, cx),
                movie.studio.clone(),
            ],
        ));
        parts.extend(overview(
            &movie.overview,
            self.open,
            cx.listener(|this, _, _, cx| {
                this.open = !this.open;
                cx.notify();
            }),
            cx,
        ));
        parts.extend(chips("genres", movie.genres.clone()));
        let day = |label: &str, when: &api::When| {
            item::day_of(when, false)
                .map(|day| format!("{label} {}", format::date(day)))
                .unwrap_or_default()
        };
        parts.extend(small(
            format::joined([
                day("Cinemas", &movie.in_cinemas),
                day("Digital", &movie.digital_release),
                day("Physical", &movie.physical_release),
            ]),
            cx,
        ));
        parts.extend(small(movie.path.clone(), cx));
        parts.extend(small(
            self.refs.read(cx).tag_names(&movie.tags, cx).join(", "),
            cx,
        ));
        parts.extend(self.people("Cast", CreditKind::Cast, cx));
        parts.extend(self.people("Crew", CreditKind::Crew, cx));
        parts
    }

    fn data(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut parts = vec![group_header("Files", cx).into_any_element()];
        match self.files.read(cx).value().cloned() {
            Some(all) if !all.is_empty() => parts.extend(
                all.iter()
                    .enumerate()
                    .map(|(index, file)| files::row(&self.arr, index, file, cx)),
            ),
            Some(_) => parts.push(files::none("No file", cx)),
            None => parts.push(files::none(section_state(&self.files, cx), cx)),
        }
        if let Some(extras) = self
            .extras
            .read(cx)
            .value()
            .filter(|extras| !extras.is_empty())
        {
            parts.push(group_header("Other files", cx).into_any_element());
            parts.extend(extras.iter().enumerate().map(|(index, file)| {
                Row::new(("extra", index), file.relative_path.clone())
                    .line(crate::form::words(file.kind.as_str()))
                    .into_any_element()
            }));
        }
        parts.push(group_header("History", cx).into_any_element());
        parts.extend(history_rows(&self.arr, &self.history, cx));
        parts
    }
}

fn section_state<T: Send + Sync + 'static>(remote: &Entity<Remote<T>>, cx: &App) -> String {
    match remote.read(cx).error() {
        Some(error) => error.to_string(),
        None => "Loading".to_owned(),
    }
}

fn history_rows(
    arr: &Arr,
    history: &Entity<Remote<Vec<HistoryItem>>>,
    cx: &App,
) -> Vec<AnyElement> {
    match history.read(cx).value() {
        Some(all) if !all.is_empty() => all
            .iter()
            .take(50)
            .enumerate()
            .map(|(index, item)| activity::history_row(arr, index, item, false, cx))
            .collect(),
        Some(_) => vec![files::none("Nothing yet", cx)],
        None => vec![files::none(section_state(history, cx), cx)],
    }
}

fn record<T: serde::Serialize>(value: Option<&Arc<T>>) -> serde_json::Value {
    value
        .and_then(|value| serde_json::to_value(&**value).ok())
        .unwrap_or_default()
}

impl Page for MoviePage {}

impl Render for MoviePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let remote = self.movie.clone();
        let title = remote
            .read(cx)
            .value()
            .map(|movie| item::name_or(&movie.title, movie.id))
            .unwrap_or_default();
        let width = content_width(window);
        let wide = width >= px(WIDE_PAGE);
        let loading = |cx: &App| skeleton_rows(Some((px(92.), px(138.))), cx).into_any_element();
        let body = match load::shown(&remote, cx, loading) {
            Err(instead) => instead,
            Ok(movie) => {
                let half = if wide { width / 2. } else { width };
                let about = self.about(&movie, half, cx);
                let data = self.data(cx);
                let column = |id: &'static str, scroll: &ScrollHandle, parts: Vec<AnyElement>| {
                    div()
                        .id(id)
                        .h_full()
                        .w(half)
                        .flex_none()
                        .overflow_y_scroll()
                        .track_scroll(scroll)
                        .child(col().w_full().children(parts).child(Foot))
                };
                match wide {
                    true => line()
                        .size_full()
                        .items_start()
                        .child(column("about", &self.scroll, about))
                        .child(column("data", &self.second, data))
                        .into_any_element(),
                    false => column(
                        "about",
                        &self.scroll,
                        about.into_iter().chain(data).collect(),
                    )
                    .into_any_element(),
                }
            }
        };
        let stale = remote.read(cx).stale();
        let refreshing = remote.read(cx).refreshing();
        let scroll = self.scroll.clone();
        let (files, history, extras) = (
            self.files.clone(),
            self.history.clone(),
            self.extras.clone(),
        );
        let body = col()
            .size_full()
            .children(waiting_line(&self.arr, "movie", self.id, cx))
            .children(stale.map(|text| stale_line(text, cx).flex_none()))
            .child(div().flex_1().min_h_0().child(pull::refreshable(
                "movie",
                refreshing,
                move || scroll.offset().y >= px(0.),
                move |_, cx| {
                    load::refresh(&remote, cx);
                    load::refresh(&files, cx);
                    load::refresh(&extras, cx);
                    load::refresh(&history, cx);
                },
                body,
            )));
        let loaded = self.movie.read(cx).value().is_some();
        let (arr, id, refs, movie, name) = (
            self.arr.clone(),
            self.id,
            self.refs.clone(),
            self.movie.clone(),
            title.clone(),
        );
        frame(
            title,
            loaded.then(|| {
                Box::new(move |event: &ClickEvent, _: &mut Window, cx: &mut App| {
                    let record = record(movie.read(cx).value());
                    let mut items = command_menu(&arr, id, name.clone(), refs.clone(), record);
                    items.insert(4, links_menu(&movie, cx));
                    shell::menu(event.position(), items, cx);
                }) as Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>
            }),
            body.into_any_element(),
        )
    }
}

fn links_menu(movie: &Entity<Remote<Movie>>, cx: &App) -> MenuItem {
    let url = movie
        .read(cx)
        .value()
        .map(|movie| match (movie.imdb_id.is_empty(), movie.tmdb_id) {
            (false, _) => format!("https://www.imdb.com/title/{}", movie.imdb_id),
            (true, id) => format!("https://www.themoviedb.org/movie/{id}"),
        });
    MenuItem::new("Open on the web", move |_, cx| {
        if let Some(url) = &url {
            cx.global::<Services>().platform.open_external(url);
        }
    })
    .icon(Icon::OpenInNew)
}

// ---------------------------------------------------------------------------------------------

struct SeasonRows {
    number: i64,
    episodes: Vec<Episode>,
}

pub struct SeriesPage {
    arr: Arr,
    id: i64,
    series: Entity<Remote<Series>>,
    /// Newest season first, newest episode first, as on the web page.
    seasons: Entity<Remote<Vec<SeasonRows>>>,
    history: Entity<Remote<Vec<HistoryItem>>>,
    refs: Entity<Refs>,
    unfolded: Option<HashSet<i64>>,
    open: bool,
    show_history: bool,
    list: Sections,
    _watch: Vec<Subscription>,
}

fn by_season(list: api::List<Episode>) -> Vec<SeasonRows> {
    let mut seasons: BTreeMap<i64, Vec<Episode>> = BTreeMap::new();
    for episode in list {
        seasons
            .entry(episode.season_number.unwrap_or(0))
            .or_default()
            .push(episode);
    }
    let mut seasons: Vec<_> = seasons
        .into_iter()
        .map(|(number, mut episodes)| {
            episodes.sort_by_key(|episode| std::cmp::Reverse(episode.episode_number));
            SeasonRows { number, episodes }
        })
        .collect();
    // Specials, season 0, end up last.
    seasons.sort_by_key(|season| std::cmp::Reverse(season.number));
    seasons
}

impl SeriesPage {
    pub fn new(arr: Arr, id: i64, cx: &mut Context<Self>) -> Self {
        let series = Remote::new(api::sonarr::series(&arr, id), cx);
        let seasons = Remote::map(api::sonarr::episodes(&arr, id), by_season, cx);
        let history = Remote::map(arr.history_of(id), |list| list.items, cx);
        let refs = cx.new(|cx| Refs::new(&arr, cx));
        let watch = vec![
            cx.observe(&series, |this: &mut Self, _, cx| this.arrange(cx)),
            cx.observe(&seasons, |this: &mut Self, _, cx| this.arrange(cx)),
            cx.observe(&history, |this: &mut Self, _, cx| this.arrange(cx)),
            cx.observe(&refs, |_, _, cx| cx.notify()),
        ];
        Self {
            arr,
            id,
            series,
            seasons,
            history,
            refs,
            unfolded: None,
            open: false,
            show_history: false,
            list: Sections::default(),
            _watch: watch,
        }
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let seasons = self.seasons.read(cx).value().cloned();
        if self.unfolded.is_none()
            && let Some(newest) = seasons.as_ref().and_then(|seasons| seasons.first())
        {
            self.unfolded = Some(HashSet::from([newest.number]));
        }
        let mut sections = vec![Section::new("", 1)];
        for season in seasons.iter().flat_map(|seasons| seasons.iter()) {
            let open = self
                .unfolded
                .as_ref()
                .is_some_and(|unfolded| unfolded.contains(&season.number));
            sections.push(Section::new(
                season_name(season.number),
                if open { season.episodes.len() } else { 0 },
            ));
        }
        let history = self
            .history
            .read(cx)
            .value()
            .map_or(1, |all| all.len().clamp(1, 50));
        sections.push(Section::new(
            "History",
            if self.show_history { history } else { 0 },
        ));
        self.list.set(sections);
        cx.notify();
    }

    fn about(&self, series: &Series, width: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let statistics = series.statistics.clone().unwrap_or_default();
        let year = if series.year > 0 {
            series.year.to_string()
        } else {
            String::new()
        };
        let next = item::zoned(&series.next_airing)
            .map(|time| {
                format!(
                    "Next: {} {}",
                    format::day(time.date()),
                    format::clock(&time)
                )
            })
            .unwrap_or_default();
        let hero = hero(
            &self.arr,
            Hero {
                title: item::name_or(&series.title, series.id),
                lines: vec![
                    format::joined([
                        year,
                        series.network.clone(),
                        crate::form::words(series.status.as_str()),
                    ]),
                    next,
                ],
                poster: picture(&series.images, POSTER),
                backdrop: picture(&series.images, WIDE),
                shape: Shape::Poster,
            },
            width,
            cx,
        );
        let (arr, id) = (self.arr.clone(), self.id);
        let remote = self.series.clone();
        let refs = self.refs.read(cx);
        let share = match statistics.episode_count {
            0 => 0.,
            total => statistics.episode_file_count as f32 / total as f32,
        };
        let search = self.arr.clone();
        // A whole series is searched for better files.
        let label = match statistics.episode_file_count < statistics.episode_count {
            true => "Search missing",
            false => "Search",
        };
        let facts = chips(
            "facts",
            [
                refs.profile_name(series.quality_profile_id, cx),
                crate::form::words(series.series_type.as_str()),
                series.certification.clone(),
                match statistics.size_on_disk {
                    0 => String::new(),
                    size => format::bytes(size),
                },
            ],
        );
        let path = format::joined([
            series.path.clone(),
            refs.tag_names(&series.tags, cx).join(", "),
        ]);
        col()
            .w_full()
            .child(hero)
            .child(
                col()
                    .px(px(16.))
                    .pt(px(12.))
                    .gap(px(4.))
                    .child(linear_progress(Some(share), cx))
                    .child(
                        div()
                            .label_medium()
                            .text_color(cx.scheme().on_surface_variant)
                            .child(format!(
                                "{} of {} episodes",
                                statistics.episode_file_count, statistics.episode_count
                            )),
                    ),
            )
            .child(
                div().px(px(16.)).pt(px(4.)).child(
                    Button::filled("search", label)
                        .icon(Icon::Search)
                        .wide()
                        .on_click(move |_, _, cx| {
                            Action::new(api::sonarr::search_series(&search, id))
                                .done("Search started")
                                .run(cx);
                        }),
                ),
            )
            .child(monitored_row(series.monitored, move |on, _, cx| {
                remote.update(cx, |series, cx| {
                    series.edit(|series| series.monitored = *on, cx)
                });
                set_monitored(&arr, id, *on, cx);
            }))
            .children(facts)
            .children(overview(
                &series.overview,
                self.open,
                cx.listener(|this, _, _, cx| {
                    this.open = !this.open;
                    this.arrange(cx);
                }),
                cx,
            ))
            .children(chips("genres", series.genres.clone()))
            .children(small(path, cx))
            .into_any_element()
    }

    fn fold(&mut self, season: i64, cx: &mut Context<Self>) {
        let unfolded = self.unfolded.get_or_insert_default();
        if !unfolded.remove(&season) {
            unfolded.insert(season);
        }
        self.arrange(cx);
    }

    /// Sonarr keeps what is monitored of a season in the series itself.
    fn monitor_season(&mut self, season: i64, cx: &mut Context<Self>) {
        let mut on = false;
        self.series.update(cx, |series, cx| {
            series.edit(
                |series| {
                    for entry in &mut series.seasons {
                        if entry.season_number == Some(season) {
                            entry.monitored = !entry.monitored;
                            on = entry.monitored;
                        }
                    }
                },
                cx,
            );
        });
        // The episodes of the season follow, and the list shows that at once.
        self.seasons.update(cx, |_, cx| cx.notify());
        if let Some(series) = self.series.read(cx).value().cloned() {
            Action::new(api::sonarr::save_series(&self.arr, &series, false))
                .done(match on {
                    true => "Season monitored",
                    false => "Season not monitored",
                })
                .run(cx);
        }
    }

    fn season_header(&self, season: &SeasonRows, cx: &mut Context<Self>) -> AnyElement {
        let scheme = cx.scheme();
        let number = season.number;
        let series = self.series.read(cx).value();
        let monitored = series.is_some_and(|series| {
            series
                .seasons
                .iter()
                .any(|entry| entry.season_number == Some(number) && entry.monitored)
        });
        let have = season
            .episodes
            .iter()
            .filter(|episode| episode.has_file)
            .count();
        let now = format::now().timestamp().as_second();
        let aired = season
            .episodes
            .iter()
            .filter(|episode| {
                episode.has_file
                    || episode
                        .air_date_utc
                        .seconds()
                        .is_some_and(|time| time <= now)
            })
            .count();
        let open = self
            .unfolded
            .as_ref()
            .is_some_and(|unfolded| unfolded.contains(&number));
        let color = match have >= aired {
            true => scheme.primary,
            false => scheme.error,
        };
        let (arr, id) = (self.arr.clone(), self.id);
        let title = series
            .map(|series| series.title.clone())
            .unwrap_or_default();
        line()
            .id(("season", number as usize))
            .role(gpui::Role::Button)
            .aria_label(format!("{}, {have} of {aired}", season_name(number)))
            .aria_expanded(open)
            .relative()
            .w_full()
            .min_h(px(56.))
            .pl(px(16.))
            .pr(px(4.))
            .gap(px(8.))
            .bg(scheme.surface)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.fold(number, cx)))
            .child(
                match open {
                    true => Icon::ExpandLess,
                    false => Icon::ExpandMore,
                }
                .view(cx),
            )
            .child(
                div()
                    .title_medium()
                    .text_color(scheme.on_surface)
                    .child(season_name(number)),
            )
            .child(
                div()
                    .flex_1()
                    .label_large()
                    .text_color(color)
                    .child(format!("{have} / {aired}")),
            )
            .child(
                IconButton::new(
                    "monitor",
                    if monitored {
                        Icon::Bookmark
                    } else {
                        Icon::BookmarkBorder
                    },
                    if monitored {
                        "Stop monitoring the season"
                    } else {
                        "Monitor the season"
                    },
                )
                .selected(monitored)
                .on_click(cx.listener(move |this, _, _, cx| this.monitor_season(number, cx))),
            )
            .child(
                IconButton::new("season-more", Icon::MoreVert, "More").on_click(
                    move |event, _, cx| {
                        let (search, choose, rename, import) =
                            (arr.clone(), arr.clone(), arr.clone(), arr.clone());
                        let title = format!("{title}, {}", season_name(number));
                        shell::menu(
                            event.position(),
                            vec![
                                MenuItem::new("Search", move |_, cx| {
                                    Action::new(api::sonarr::search_season(&search, id, number))
                                        .done("Search started")
                                        .run(cx);
                                })
                                .icon(Icon::Search),
                                MenuItem::new("Choose a release", move |_, cx| {
                                    open_page(
                                        &choose,
                                        ArrPage::Releases {
                                            target: Target::Season(id, number),
                                            title: title.clone(),
                                        },
                                        cx,
                                    );
                                })
                                .icon(Icon::ManageSearch),
                                MenuItem::new("Rename files", move |_, cx| {
                                    open_page(
                                        &rename,
                                        ArrPage::Rename {
                                            item: id,
                                            part: Some(number),
                                            tags: false,
                                        },
                                        cx,
                                    );
                                })
                                .icon(Icon::DriveFileRenameOutline),
                                MenuItem::new("Import files", move |_, cx| {
                                    open_page(
                                        &import,
                                        ArrPage::Import {
                                            folder: String::new(),
                                            download: String::new(),
                                            item: Some(id),
                                            season: Some(number),
                                        },
                                        cx,
                                    );
                                })
                                .icon(Icon::Input),
                            ],
                            cx,
                        );
                    },
                ),
            )
            .child(ripple(scheme.on_surface, None))
            .into_any_element()
    }

    fn episode_row(&self, episode: &Episode, cx: &mut Context<Self>) -> AnyElement {
        let scheme = cx.scheme();
        let time = item::zoned(&episode.air_date_utc);
        let later = time
            .as_ref()
            .is_none_or(|time| time.timestamp() > format::now().timestamp());
        let (state, color) = match (&episode.episode_file, episode.has_file) {
            (Some(file), _) => (files::quality_name(file.quality.as_ref()), scheme.primary),
            (None, true) => ("On disk".to_owned(), scheme.primary),
            (None, false) if later => (
                if time.is_none() { "No date" } else { "" }.to_owned(),
                scheme.on_surface_variant,
            ),
            (None, false) => ("Missing".to_owned(), scheme.error),
        };
        let when = time
            .map(|time| match later {
                true => format!("{}, {}", format::day(time.date()), format::clock(&time)),
                false => format::day(time.date()),
            })
            .unwrap_or_default();
        let (tapped, id, on) = (episode.clone(), episode.id, episode.monitored);
        let title = match episode.title.trim().is_empty() {
            true => "TBA".to_owned(),
            false => episode.title.clone(),
        };
        Row::new(
            ("episode", id as usize),
            format!("{}. {title}", episode.episode_number),
        )
        .single()
        .line(when)
        .colored_line(
            match hub::waiting(&self.arr.id, "episode", cx).contains(&id) {
                true => item::WAITING.to_owned(),
                false => state,
            },
            color,
        )
        .trailing(
            IconButton::new(
                "monitor",
                if on {
                    Icon::Bookmark
                } else {
                    Icon::BookmarkBorder
                },
                if on { "Stop monitoring" } else { "Monitor" },
            )
            .selected(on)
            .on_click(cx.listener(move |this, _, _, cx| {
                Action::new(api::sonarr::monitor_episodes(&this.arr, &[id], !on)).run(cx);
            })),
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            let title = this
                .series
                .read(cx)
                .value()
                .map(|series| series.title.clone())
                .unwrap_or_default();
            episode_sheet(&this.arr, tapped.clone(), title, &this.history, cx);
        }))
        .into_any_element()
    }
}

pub fn season_name(number: i64) -> String {
    match number {
        0 => "Specials".to_owned(),
        number => format!("Season {number}"),
    }
}

/// An episode: what it is about, its file, its history, and searching for it.
pub fn episode_sheet(
    arr: &Arr,
    episode: Episode,
    series: String,
    history: &Entity<Remote<Vec<HistoryItem>>>,
    cx: &mut App,
) {
    let (arr, history) = (arr.clone(), history.clone());
    shell::sheet(
        move |_, cx| {
            let id = episode.id;
            let title = format!("{series} {}", episode.code());
            let when = item::zoned(&episode.air_date_utc)
                .map(|time| format!("{} {}", format::date(time.date()), format::clock(&time)))
                .unwrap_or_default();
            let (search, manual) = (arr.clone(), arr.clone());
            let name = title.clone();
            let mine: Vec<_> = history
                .read(cx)
                .value()
                .into_iter()
                .flat_map(|all| all.iter())
                .filter(|item| item.episode_id == Some(id))
                .take(20)
                .cloned()
                .collect();
            col()
                .child(crate::form::sheet_title(
                    match episode.title.trim().is_empty() {
                        true => "TBA".to_owned(),
                        false => episode.title.clone(),
                    },
                    cx,
                ))
                .children(small(format::joined([title, when]), cx))
                .when(!episode.overview.is_empty(), |this| {
                    this.child(
                        div()
                            .px(px(16.))
                            .py(px(8.))
                            .body_medium()
                            .child(said("overview", episode.overview.clone())),
                    )
                })
                .child(actions(
                    move |_, _, cx| {
                        Action::new(api::sonarr::search_episodes(&search, &[id]))
                            .done("Search started")
                            .run(cx);
                    },
                    move |_, _, cx| {
                        shell::close(cx);
                        open_page(
                            &manual,
                            ArrPage::Releases {
                                target: Target::Episode(id),
                                title: name.clone(),
                            },
                            cx,
                        );
                    },
                ))
                .when_some(episode.episode_file.clone(), |this, file| {
                    this.child(files::row(&arr, 0, &File::from(*file), cx))
                })
                .when(!mine.is_empty(), |this| {
                    this.child(group_header("History", cx)).children(
                        mine.iter().enumerate().map(|(index, item)| {
                            activity::history_row(&arr, index, item, false, cx)
                        }),
                    )
                })
                .into_any_element()
        },
        cx,
    );
}

fn fold_header(
    title: &'static str,
    open: bool,
    toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let scheme = cx.scheme();
    line()
        .id(title)
        .role(gpui::Role::Button)
        .aria_label(title)
        .aria_expanded(open)
        .relative()
        .w_full()
        .min_h(px(56.))
        .px(px(16.))
        .gap(px(8.))
        .bg(scheme.surface)
        .cursor_pointer()
        .on_click(toggle)
        .child(
            if open {
                Icon::ExpandLess
            } else {
                Icon::ExpandMore
            }
            .view(cx),
        )
        .child(
            div()
                .title_medium()
                .text_color(scheme.on_surface)
                .child(title),
        )
        .child(ripple(scheme.on_surface, None))
        .into_any_element()
}

impl Page for SeriesPage {}

impl Render for SeriesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let remote = self.series.clone();
        let title = remote
            .read(cx)
            .value()
            .map(|series| item::name_or(&series.title, series.id))
            .unwrap_or_default();
        let width = content_width(window);
        let page = cx.entity();
        let list = {
            let (rows, headers) = (page.clone(), page.clone());
            SectionList::new(&self.list, move |section, row, _, cx| {
                rows.update(cx, |this, cx| {
                    if section == 0 {
                        return match this.series.read(cx).value().cloned() {
                            Some(series) => this.about(&series, width, cx),
                            None => div().into_any_element(),
                        };
                    }
                    let seasons = this.seasons.read(cx).value().cloned().unwrap_or_default();
                    match seasons.get(section - 1) {
                        Some(season) => match season.episodes.get(row) {
                            Some(episode) => this.episode_row(episode, cx),
                            None => div().into_any_element(),
                        },
                        None => match this.history.read(cx).value().and_then(|all| all.get(row)) {
                            Some(item) => activity::history_row(&this.arr, row, item, true, cx),
                            None => match this.history.read(cx).value() {
                                Some(_) => files::none("Nothing yet", cx),
                                None => files::none(section_state(&this.history, cx), cx),
                            },
                        },
                    }
                })
            })
            .header(move |section, _, cx| {
                headers.update(cx, |this, cx| {
                    let seasons = this.seasons.read(cx).value().cloned().unwrap_or_default();
                    match section.checked_sub(1).and_then(|place| seasons.get(place)) {
                        Some(season) => this.season_header(season, cx),
                        None => fold_header(
                            "History",
                            this.show_history,
                            cx.listener(|this, _, _, cx| {
                                this.show_history = !this.show_history;
                                this.arrange(cx);
                            }),
                            cx,
                        ),
                    }
                })
            })
        };
        let body = load::view(
            &remote,
            window,
            cx,
            |cx| skeleton_rows(Some((px(92.), px(138.))), cx).into_any_element(),
            |_, _, _| list.into_any_element(),
        );
        let stale = remote.read(cx).stale();
        let refreshing = remote.read(cx).refreshing();
        let (seasons, history) = (self.seasons.clone(), self.history.clone());
        let body = col()
            .size_full()
            .children(waiting_line(&self.arr, "series", self.id, cx))
            .children(stale.map(|text| stale_line(text, cx).flex_none()))
            .child(div().flex_1().min_h_0().child(pull::refreshable(
                "series",
                refreshing,
                self.list.at_top(),
                move |_, cx| {
                    load::refresh(&remote, cx);
                    load::refresh(&seasons, cx);
                    load::refresh(&history, cx);
                },
                body,
            )));
        let loaded = self.series.read(cx).value().is_some();
        let (arr, id, refs, series, name) = (
            self.arr.clone(),
            self.id,
            self.refs.clone(),
            self.series.clone(),
            title.clone(),
        );
        frame(
            title,
            loaded.then(|| {
                Box::new(move |event: &ClickEvent, _: &mut Window, cx: &mut App| {
                    let record = record(series.read(cx).value());
                    let items = command_menu(&arr, id, name.clone(), refs.clone(), record);
                    shell::menu(event.position(), items, cx);
                }) as Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>
            }),
            body.into_any_element(),
        )
    }
}

// ---------------------------------------------------------------------------------------------

pub struct ArtistPage {
    arr: Arr,
    id: i64,
    artist: Entity<Remote<Artist>>,
    /// Albums by kind, newest first.
    albums: Entity<Remote<Vec<(String, Vec<Album>)>>>,
    history: Entity<Remote<Vec<HistoryItem>>>,
    refs: Entity<Refs>,
    open: bool,
    show_history: bool,
    list: Sections,
    _watch: Vec<Subscription>,
}

fn by_kind(list: api::List<Album>) -> Vec<(String, Vec<Album>)> {
    const ORDER: [&str; 5] = ["Album", "EP", "Single", "Broadcast", "Other"];
    let mut kinds: BTreeMap<(usize, String), Vec<Album>> = BTreeMap::new();
    for album in list {
        let kind = match album.album_type.trim() {
            "" => "Other".to_owned(),
            kind => kind.to_owned(),
        };
        let place = ORDER
            .iter()
            .position(|name| *name == kind)
            .unwrap_or(ORDER.len());
        kinds.entry((place, kind)).or_default().push(album);
    }
    kinds
        .into_iter()
        .map(|((_, kind), mut albums)| {
            albums.sort_by_key(|album| std::cmp::Reverse(album.release_date.seconds()));
            let name = match kind.as_str() {
                "Album" => "Albums".to_owned(),
                "EP" => "EPs".to_owned(),
                "Single" => "Singles".to_owned(),
                _ => kind,
            };
            (name, albums)
        })
        .collect()
}

impl ArtistPage {
    pub fn new(arr: Arr, id: i64, cx: &mut Context<Self>) -> Self {
        let artist = Remote::new(api::lidarr::artist(&arr, id), cx);
        let albums = Remote::map(api::lidarr::albums(&arr, id), by_kind, cx);
        let history = Remote::map(arr.history_of(id), |list| list.items, cx);
        let refs = cx.new(|cx| Refs::new(&arr, cx));
        let watch = vec![
            cx.observe(&artist, |this: &mut Self, _, cx| this.arrange(cx)),
            cx.observe(&albums, |this: &mut Self, _, cx| this.arrange(cx)),
            cx.observe(&history, |this: &mut Self, _, cx| this.arrange(cx)),
            cx.observe(&refs, |_, _, cx| cx.notify()),
        ];
        Self {
            arr,
            id,
            artist,
            albums,
            history,
            refs,
            open: false,
            show_history: false,
            list: Sections::default(),
            _watch: watch,
        }
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let albums = self.albums.read(cx).value().cloned().unwrap_or_default();
        let mut sections = vec![Section::new("", 1)];
        sections.extend(
            albums
                .iter()
                .map(|(kind, albums)| Section::new(kind.clone(), albums.len())),
        );
        let history = self
            .history
            .read(cx)
            .value()
            .map_or(1, |all| all.len().clamp(1, 50));
        sections.push(Section::new(
            "History",
            if self.show_history { history } else { 0 },
        ));
        self.list.set(sections);
        cx.notify();
    }

    fn about(&self, artist: &Artist, width: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let statistics = artist.statistics.clone().unwrap_or_default();
        let hero = hero(
            &self.arr,
            Hero {
                title: item::name_or(&artist.artist_name, artist.id),
                lines: vec![
                    artist.disambiguation.clone(),
                    format::joined([
                        format::count(statistics.album_count.max(0) as usize, "album", "albums"),
                        format!(
                            "{} of {} tracks",
                            statistics.track_file_count, statistics.track_count
                        ),
                    ]),
                ],
                poster: picture(&artist.images, POSTER),
                backdrop: picture(&artist.images, WIDE),
                shape: Shape::Square,
            },
            width,
            cx,
        );
        let (search, id, remote, toggled) = (
            self.arr.clone(),
            self.id,
            self.artist.clone(),
            self.arr.clone(),
        );
        let (manual, name) = (self.arr.clone(), artist.artist_name.clone());
        let refs = self.refs.read(cx);
        let facts = chips(
            "facts",
            [
                refs.profile_name(artist.quality_profile_id, cx),
                artist.artist_type.clone(),
                match statistics.size_on_disk {
                    0 => String::new(),
                    size => format::bytes(size),
                },
            ],
        );
        let path = format::joined([
            artist.path.clone(),
            refs.tag_names(&artist.tags, cx).join(", "),
        ]);
        col()
            .w_full()
            .child(hero)
            .child(div().pt(px(8.)).child(actions(
                move |_, _, cx| {
                    Action::new(api::lidarr::search_artist(&search, id))
                        .done("Search started")
                        .run(cx);
                },
                move |_, _, cx| {
                    open_page(
                        &manual,
                        ArrPage::Releases {
                            target: Target::Artist(id),
                            title: name.clone(),
                        },
                        cx,
                    );
                },
            )))
            .child(monitored_row(artist.monitored, move |on, _, cx| {
                remote.update(cx, |artist, cx| {
                    artist.edit(|artist| artist.monitored = *on, cx)
                });
                set_monitored(&toggled, id, *on, cx);
            }))
            .children(facts)
            .children(overview(
                &artist.overview,
                self.open,
                cx.listener(|this, _, _, cx| {
                    this.open = !this.open;
                    this.arrange(cx);
                }),
                cx,
            ))
            .children(chips("genres", artist.genres.clone()))
            .children(small(path, cx))
            .into_any_element()
    }
}

/// An album in a list, with what is there of it.
pub fn album_row(arr: &Arr, album: &Album, show_artist: bool, cx: &App) -> AnyElement {
    let scheme = cx.scheme();
    let statistics = album.statistics.clone().unwrap_or_default();
    let day = item::day_of(&album.release_date, false);
    let year = day.map(format::date).unwrap_or_default();
    let (have, total) = (statistics.track_file_count, statistics.track_count);
    let artist = album
        .artist
        .as_ref()
        .filter(|_| show_artist)
        .map(|artist| artist.artist_name.clone())
        .unwrap_or_default();
    let out = day.is_some_and(|day| day <= format::now().date());
    let color = match (have >= total && total > 0, out) {
        (true, _) => scheme.primary,
        (false, true) => scheme.error,
        (false, false) => scheme.on_surface_variant,
    };
    let (id, artist_id, on) = (album.id, album.artist_id, album.monitored);
    let (opened, toggled) = (arr.clone(), arr.clone());
    Row::new(("album", id as usize), item::name_or(&album.title, id))
        .single()
        .line(format::joined([
            artist,
            year,
            album.secondary_types.join(", "),
        ]))
        .colored_line(
            match (hub::waiting(&arr.id, "album", cx).contains(&id), total) {
                (true, _) => item::WAITING.to_owned(),
                (false, 0) => String::new(),
                _ => format!("{have} / {total}"),
            },
            color,
        )
        .leading(
            Poster::new(
                Some(arr.id.clone()),
                picture(&album.images, POSTER),
                album.title.clone(),
                Shape::Square,
                px(56.),
            )
            .radius(px(6.)),
        )
        .trailing(
            IconButton::new(
                "monitor",
                if on {
                    Icon::Bookmark
                } else {
                    Icon::BookmarkBorder
                },
                if on { "Stop monitoring" } else { "Monitor" },
            )
            .selected(on)
            .on_click(move |_, _, cx| {
                Action::new(api::lidarr::monitor_albums(&toggled, &[id], !on)).run(cx);
            }),
        )
        .on_click(move |_, _, cx| {
            open_page(
                &opened,
                ArrPage::Album {
                    artist: artist_id,
                    album: id,
                },
                cx,
            );
        })
        .into_any_element()
}

impl Page for ArtistPage {}

impl Render for ArtistPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let remote = self.artist.clone();
        let title = remote
            .read(cx)
            .value()
            .map(|artist| item::name_or(&artist.artist_name, artist.id))
            .unwrap_or_default();
        let width = content_width(window);
        let page = cx.entity();
        let list = {
            let (rows, headers) = (page.clone(), page.clone());
            SectionList::new(&self.list, move |section, row, _, cx| {
                rows.update(cx, |this, cx| {
                    if section == 0 {
                        return match this.artist.read(cx).value().cloned() {
                            Some(artist) => this.about(&artist, width, cx),
                            None => div().into_any_element(),
                        };
                    }
                    let albums = this.albums.read(cx).value().cloned().unwrap_or_default();
                    match albums.get(section - 1) {
                        Some((_, albums)) => match albums.get(row) {
                            Some(album) => album_row(&this.arr, album, false, cx),
                            None => div().into_any_element(),
                        },
                        None => match this.history.read(cx).value().and_then(|all| all.get(row)) {
                            Some(item) => activity::history_row(&this.arr, row, item, true, cx),
                            None => match this.history.read(cx).value() {
                                Some(_) => files::none("Nothing yet", cx),
                                None => files::none(section_state(&this.history, cx), cx),
                            },
                        },
                    }
                })
            })
            .header(move |section, _, cx| {
                headers.update(cx, |this, cx| {
                    let albums = this.albums.read(cx).value().cloned().unwrap_or_default();
                    match section.checked_sub(1).and_then(|place| albums.get(place)) {
                        Some((kind, _)) => group_header(kind.clone(), cx).into_any_element(),
                        None => fold_header(
                            "History",
                            this.show_history,
                            cx.listener(|this, _, _, cx| {
                                this.show_history = !this.show_history;
                                this.arrange(cx);
                            }),
                            cx,
                        ),
                    }
                })
            })
        };
        let body = load::view(
            &remote,
            window,
            cx,
            |cx| skeleton_rows(Some((px(120.), px(120.))), cx).into_any_element(),
            |_, _, _| list.into_any_element(),
        );
        let stale = remote.read(cx).stale();
        let refreshing = remote.read(cx).refreshing();
        let (albums, history) = (self.albums.clone(), self.history.clone());
        let body = col()
            .size_full()
            .children(waiting_line(&self.arr, "artist", self.id, cx))
            .children(stale.map(|text| stale_line(text, cx).flex_none()))
            .child(div().flex_1().min_h_0().child(pull::refreshable(
                "artist",
                refreshing,
                self.list.at_top(),
                move |_, cx| {
                    load::refresh(&remote, cx);
                    load::refresh(&albums, cx);
                    load::refresh(&history, cx);
                },
                body,
            )));
        let loaded = self.artist.read(cx).value().is_some();
        let (arr, id, refs, artist, name) = (
            self.arr.clone(),
            self.id,
            self.refs.clone(),
            self.artist.clone(),
            title.clone(),
        );
        frame(
            title,
            loaded.then(|| {
                Box::new(move |event: &ClickEvent, _: &mut Window, cx: &mut App| {
                    let record = record(artist.read(cx).value());
                    let items = command_menu(&arr, id, name.clone(), refs.clone(), record);
                    shell::menu(event.position(), items, cx);
                }) as Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>
            }),
            body.into_any_element(),
        )
    }
}

// ---------------------------------------------------------------------------------------------

pub struct AlbumPage {
    arr: Arr,
    artist: i64,
    id: i64,
    album: Entity<Remote<Album>>,
    tracks: Entity<Remote<Vec<Track>>>,
    files: Entity<Remote<Vec<File>>>,
    open: bool,
    list: Sections,
    _watch: Vec<Subscription>,
}

impl AlbumPage {
    pub fn new(arr: Arr, artist: i64, id: i64, cx: &mut Context<Self>) -> Self {
        let album = Remote::new(api::lidarr::album(&arr, id), cx);
        let tracks = Remote::map(
            api::lidarr::tracks(&arr, artist, id),
            |list| {
                let mut tracks = list.items;
                tracks.sort_by_key(|track| (track.medium_number, track.absolute_track_number));
                tracks
            },
            cx,
        );
        let files = Remote::map(
            api::lidarr::files(&arr, artist, Some(id)),
            |list| list.into_iter().map(File::from).collect(),
            cx,
        );
        let watch = vec![
            cx.observe(&album, |this: &mut Self, _, cx| this.arrange(cx)),
            cx.observe(&tracks, |this: &mut Self, _, cx| this.arrange(cx)),
            cx.observe(&files, |this: &mut Self, _, cx| this.arrange(cx)),
        ];
        Self {
            arr,
            artist,
            id,
            album,
            tracks,
            files,
            open: false,
            list: Sections::default(),
            _watch: watch,
        }
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let tracks = self
            .tracks
            .read(cx)
            .value()
            .map_or(0, |tracks| tracks.len());
        self.list.set(vec![
            Section::new("", 1),
            Section::new(if tracks > 0 { "Tracks" } else { "" }, tracks),
        ]);
        cx.notify();
    }

    fn about(&self, album: &Album, width: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let artist = album
            .artist
            .as_ref()
            .map(|artist| artist.artist_name.clone())
            .unwrap_or_default();
        let day = item::day_of(&album.release_date, false)
            .map(format::date)
            .unwrap_or_default();
        let hero = hero(
            &self.arr,
            Hero {
                title: item::name_or(&album.title, album.id),
                lines: vec![
                    artist.clone(),
                    format::joined([
                        day,
                        album.album_type.clone(),
                        match album.duration {
                            0 => String::new(),
                            millis => format::duration(millis / 1000),
                        },
                    ]),
                ],
                poster: picture(&album.images, POSTER),
                backdrop: album
                    .artist
                    .as_ref()
                    .and_then(|artist| picture(&artist.images, WIDE)),
                shape: Shape::Square,
            },
            width,
            cx,
        );
        let (search, manual, toggled) = (self.arr.clone(), self.arr.clone(), self.arr.clone());
        let (id, artist_id) = (self.id, self.artist);
        let title = format!("{artist}, {}", album.title);
        let remote = self.album.clone();
        col()
            .w_full()
            .child(hero)
            .child(div().pt(px(8.)).child(actions(
                move |_, _, cx| {
                    Action::new(api::lidarr::search_albums(&search, &[id]))
                        .done("Search started")
                        .run(cx);
                },
                move |_, _, cx| {
                    open_page(
                        &manual,
                        ArrPage::Releases {
                            target: Target::Album(artist_id, id),
                            title: title.clone(),
                        },
                        cx,
                    );
                },
            )))
            .child(monitored_row(album.monitored, move |on, _, cx| {
                remote.update(cx, |album, cx| {
                    album.edit(|album| album.monitored = *on, cx)
                });
                Action::new(api::lidarr::monitor_albums(&toggled, &[id], *on)).run(cx);
            }))
            .children(overview(
                &album.overview,
                self.open,
                cx.listener(|this, _, _, cx| {
                    this.open = !this.open;
                    this.arrange(cx);
                }),
                cx,
            ))
            .children(chips("genres", album.genres.clone()))
            .into_any_element()
    }

    fn track_row(&self, index: usize, track: &Track, cx: &App) -> AnyElement {
        let scheme = cx.scheme();
        let file = self
            .files
            .read(cx)
            .value()
            .and_then(|files| files.iter().find(|file| file.id == track.track_file_id))
            .cloned();
        let seconds = track.duration / 1000;
        let length = match seconds {
            0 => String::new(),
            _ => format!("{}:{:02}", seconds / 60, seconds % 60),
        };
        let number = match track.track_number.is_empty() {
            true => track.absolute_track_number.to_string(),
            false => track.track_number.clone(),
        };
        let row = Row::new(
            ("track", index),
            format!("{number}. {}", item::name_or(&track.title, track.id)),
        )
        .single()
        .colored_line(
            format::joined([
                length,
                match (&file, track.has_file) {
                    (Some(file), _) => files::quality_name(file.quality.as_ref()),
                    (None, true) => "On disk".to_owned(),
                    (None, false) => "Missing".to_owned(),
                },
            ]),
            match track.has_file {
                true => scheme.on_surface_variant,
                false => scheme.error,
            },
        );
        match file {
            Some(file) => {
                let arr = self.arr.clone();
                row.on_click(move |_, _, cx| files::open(&arr, file.clone(), cx))
            }
            None => row,
        }
        .into_any_element()
    }
}

impl Page for AlbumPage {}

impl Render for AlbumPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let remote = self.album.clone();
        let album = remote.read(cx).value().cloned();
        let title = album
            .as_ref()
            .map(|album| item::name_or(&album.title, album.id))
            .unwrap_or_default();
        let width = content_width(window);
        let page = cx.entity();
        let list = SectionList::new(&self.list, move |section, row, _, cx| {
            page.update(cx, |this, cx| match section {
                0 => match this.album.read(cx).value().cloned() {
                    Some(album) => this.about(&album, width, cx),
                    None => div().into_any_element(),
                },
                _ => match this
                    .tracks
                    .read(cx)
                    .value()
                    .and_then(|tracks| tracks.get(row))
                    .cloned()
                {
                    Some(track) => this.track_row(row, &track, cx),
                    None => div().into_any_element(),
                },
            })
        });
        let body = load::view(
            &remote,
            window,
            cx,
            |cx| skeleton_rows(Some((px(120.), px(120.))), cx).into_any_element(),
            |_, _, _| list.into_any_element(),
        );
        let refreshing = remote.read(cx).refreshing();
        let stale = remote.read(cx).stale();
        let (tracks, files) = (self.tracks.clone(), self.files.clone());
        let body = col()
            .size_full()
            .children(waiting_line(&self.arr, "album", self.id, cx))
            .children(stale.map(|text| stale_line(text, cx).flex_none()))
            .child(div().flex_1().min_h_0().child(pull::refreshable(
                "album",
                refreshing,
                self.list.at_top(),
                move |_, cx| {
                    load::refresh(&remote, cx);
                    load::refresh(&tracks, cx);
                    load::refresh(&files, cx);
                },
                body,
            )));
        let (arr, artist, id, name) = (self.arr.clone(), self.artist, self.id, title.clone());
        frame(
            title,
            album.map(|album| {
                Box::new(move |event: &ClickEvent, _: &mut Window, cx: &mut App| {
                    let open = |tags: bool| {
                        let arr = arr.clone();
                        move |_: &mut Window, cx: &mut App| {
                            open_page(
                                &arr,
                                ArrPage::Rename {
                                    item: artist,
                                    part: Some(id),
                                    tags,
                                },
                                cx,
                            );
                        }
                    };
                    let (deleted, arr, name) = (album.clone(), arr.clone(), name.clone());
                    shell::menu(
                        event.position(),
                        vec![
                            MenuItem::new("Rename files", open(false))
                                .icon(Icon::DriveFileRenameOutline),
                            MenuItem::new("Write tags", open(true)).icon(Icon::Label),
                            MenuItem::new("Delete", move |_, cx| {
                                let (arr, album) = (arr.clone(), deleted.clone());
                                shell::confirm(
                                    format!("Delete {name}?"),
                                    "Its files stay.",
                                    "Delete",
                                    move |_, cx| {
                                        Action::new(api::lidarr::delete_album(
                                            &arr, &album, false, false,
                                        ))
                                        .done("Deleted")
                                        .then(|_, cx| shell::pop(cx))
                                        .run(cx);
                                    },
                                    cx,
                                );
                            })
                            .icon(Icon::Delete)
                            .danger(),
                        ],
                        cx,
                    );
                }) as Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>
            }),
            body.into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specials_come_last() {
        let list: api::List<Episode> = serde_json::from_value(json!([
            { "id": 1, "seasonNumber": 0, "episodeNumber": 1 },
            { "id": 2, "seasonNumber": 1, "episodeNumber": 1 },
            { "id": 3, "seasonNumber": 2, "episodeNumber": 1 },
            { "id": 4, "seasonNumber": 2, "episodeNumber": 2 }
        ]))
        .unwrap_or_default();
        let seasons = by_season(list);
        let numbers: Vec<_> = seasons.iter().map(|season| season.number).collect();
        assert_eq!(numbers, [2, 1, 0]);
        assert_eq!(seasons[0].episodes[0].id, 4);
    }
}
