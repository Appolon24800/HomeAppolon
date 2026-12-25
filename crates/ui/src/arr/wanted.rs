//! What is monitored and missing, or not as good as the profile asks for.

use std::collections::HashSet;
use std::rc::Rc;

use api::{Album, Arr, Episode, Movie, Paging};
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, SharedString, Subscription, Window, div, px};
use model::{AppType, Write};
use serde_json::json;

use super::item::{self, POSTER, name_or, picture, shape};
use super::{Page as ArrPage, Target, open_item, open_page};
use crate::action::Action;
use crate::format;
use crate::kit::{
    Button, Checkbox, Icon, IconButton, Poster, Row, Scaffold, Section, SectionList, Sections, col,
    empty, line, pull, skeleton_rows, stale_line, tabs,
};
use crate::load::{self, Paged};
use crate::shell::{self, Page};
use crate::theme::ActiveTheme as _;

/// A missing movie, episode or album.
#[derive(Clone)]
struct Lack {
    id: i64,
    /// The movie, series or artist it belongs to.
    parent: i64,
    title: SharedString,
    line: String,
    poster: Option<SharedString>,
    target: Target,
}

impl From<&Movie> for Lack {
    fn from(movie: &Movie) -> Self {
        let day = [
            &movie.digital_release,
            &movie.physical_release,
            &movie.in_cinemas,
        ]
        .into_iter()
        .find_map(|when| item::day_of(when, false));
        Self {
            id: movie.id,
            parent: movie.id,
            title: name_or(&movie.title_and_year(), movie.id),
            line: format::joined([
                crate::form::words(movie.status.as_str()),
                day.map(format::date).unwrap_or_default(),
            ]),
            poster: picture(&movie.images, POSTER),
            target: Target::Movie(movie.id),
        }
    }
}

impl From<&Episode> for Lack {
    fn from(episode: &Episode) -> Self {
        let series = episode.series.as_ref();
        Self {
            id: episode.id,
            parent: episode.series_id,
            title: series.map_or_else(
                || name_or("", episode.id),
                |series| name_or(&series.title, series.id),
            ),
            line: format::joined([
                format!("{} {}", episode.code(), episode.title),
                item::zoned(&episode.air_date_utc)
                    .map(|time| format::day(time.date()))
                    .unwrap_or_default(),
            ]),
            poster: series.and_then(|series| picture(&series.images, POSTER)),
            target: Target::Episode(episode.id),
        }
    }
}

impl From<&Album> for Lack {
    fn from(album: &Album) -> Self {
        let artist = album
            .artist
            .as_ref()
            .map(|artist| artist.artist_name.clone())
            .unwrap_or_default();
        Self {
            id: album.id,
            parent: album.artist_id,
            title: name_or(&album.title, album.id),
            line: format::joined([
                artist,
                item::day_of(&album.release_date, false)
                    .map(format::date)
                    .unwrap_or_default(),
            ]),
            poster: picture(&album.images, POSTER),
            target: Target::Album(album.artist_id, album.id),
        }
    }
}

enum Pages {
    Movies(Entity<Paged<Movie>>),
    Episodes(Entity<Paged<Episode>>),
    Albums(Entity<Paged<Album>>),
}

impl Pages {
    fn new(arr: &Arr, cutoff: bool, cx: &mut App) -> Self {
        let arr = arr.clone();
        let paging = |page: i64, sort: &str| Paging::first(50).page(page).sort(sort, true);
        match arr.app {
            AppType::Lidarr => Self::Albums(cx.new(|cx| {
                Paged::new(
                    move |page| {
                        let paging = paging(page, "releaseDate");
                        match cutoff {
                            true => api::lidarr::cutoff_unmet(&arr, &paging),
                            false => api::lidarr::missing(&arr, &paging),
                        }
                    },
                    cx,
                )
            })),
            AppType::Sonarr => Self::Episodes(cx.new(|cx| {
                Paged::new(
                    move |page| {
                        let paging = paging(page, "airDateUtc");
                        match cutoff {
                            true => api::sonarr::cutoff_unmet(&arr, &paging),
                            false => api::sonarr::missing(&arr, &paging),
                        }
                    },
                    cx,
                )
            })),
            _ => Self::Movies(cx.new(|cx| {
                Paged::new(
                    move |page| {
                        let paging = Paging::first(50).page(page).sort("title", false);
                        match cutoff {
                            true => api::radarr::cutoff_unmet(&arr, &paging),
                            false => api::radarr::missing(&arr, &paging),
                        }
                    },
                    cx,
                )
            })),
        }
    }

    fn rows(&self, cx: &App) -> Vec<Lack> {
        match self {
            Self::Movies(pages) => pages
                .read(cx)
                .rows(|movie| movie.id, cx)
                .iter()
                .map(Lack::from)
                .collect(),
            Self::Episodes(pages) => pages
                .read(cx)
                .rows(|episode| episode.id, cx)
                .iter()
                .map(Lack::from)
                .collect(),
            Self::Albums(pages) => pages
                .read(cx)
                .rows(|album| album.id, cx)
                .iter()
                .map(Lack::from)
                .collect(),
        }
    }

    fn total(&self, cx: &App) -> i64 {
        match self {
            Self::Movies(pages) => pages.read(cx).total(cx),
            Self::Episodes(pages) => pages.read(cx).total(cx),
            Self::Albums(pages) => pages.read(cx).total(cx),
        }
    }

    fn observe(&self, cx: &mut Context<Wanted>) -> Subscription {
        match self {
            Self::Movies(pages) => cx.observe(pages, |this, _, cx| this.arrange(cx)),
            Self::Episodes(pages) => cx.observe(pages, |this, _, cx| this.arrange(cx)),
            Self::Albums(pages) => cx.observe(pages, |this, _, cx| this.arrange(cx)),
        }
    }

    fn more(&self, cx: &mut App) {
        match self {
            Self::Movies(pages) => pages.update(cx, |pages, cx| pages.more(cx)),
            Self::Episodes(pages) => pages.update(cx, |pages, cx| pages.more(cx)),
            Self::Albums(pages) => pages.update(cx, |pages, cx| pages.more(cx)),
        }
    }

    fn refresh(&self, cx: &mut App) {
        match self {
            Self::Movies(pages) => pages.update(cx, |pages, cx| pages.refresh(cx)),
            Self::Episodes(pages) => pages.update(cx, |pages, cx| pages.refresh(cx)),
            Self::Albums(pages) => pages.update(cx, |pages, cx| pages.refresh(cx)),
        }
    }

    fn view(
        &self,
        window: &mut Window,
        cx: &mut App,
        content: impl FnOnce(&mut App) -> AnyElement,
    ) -> (AnyElement, bool, Option<String>) {
        let loading = |cx: &App| skeleton_rows(Some((px(40.), px(60.))), cx).into_any_element();
        macro_rules! show {
            ($pages:expr) => {{
                let first = $pages.read(cx).first();
                let view = load::view(&first, window, cx, loading, |_, _, cx| content(cx));
                let first = first.read(cx);
                (view, first.refreshing(), first.stale())
            }};
        }
        match self {
            Self::Movies(pages) => show!(pages),
            Self::Episodes(pages) => show!(pages),
            Self::Albums(pages) => show!(pages),
        }
    }
}

pub struct Wanted {
    arr: Arr,
    cutoff: bool,
    pages: Rc<Pages>,
    rows: Rc<Vec<Lack>>,
    picked: Option<HashSet<i64>>,
    list: Sections,
    _watch: Subscription,
}

impl Wanted {
    pub fn new(arr: Arr, cx: &mut Context<Self>) -> Self {
        let pages = Rc::new(Pages::new(&arr, false, cx));
        let watch = pages.observe(cx);
        let list = Sections::default();
        let page = cx.weak_entity();
        list.on_scroll_near_end(move |_, cx| {
            let pages = page.read_with(cx, |this: &Self, _| this.pages.clone());
            if let Ok(pages) = pages {
                pages.more(cx);
            }
        });
        Self {
            arr,
            cutoff: false,
            pages,
            rows: Rc::default(),
            picked: None,
            list,
            _watch: watch,
        }
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        self.rows = Rc::new(self.pages.rows(cx));
        self.list.set(vec![Section::new("", self.rows.len())]);
        cx.notify();
    }

    fn show(&mut self, cutoff: bool, cx: &mut Context<Self>) {
        if self.cutoff == cutoff {
            return;
        }
        self.cutoff = cutoff;
        self.picked = None;
        self.pages = Rc::new(Pages::new(&self.arr, cutoff, cx));
        self._watch = self.pages.observe(cx);
        self.list.scroll_to_top();
        self.arrange(cx);
    }

    fn search(arr: &Arr, ids: &[i64], cx: &mut App) {
        let write = match arr.app {
            AppType::Lidarr => api::lidarr::search_albums(arr, ids),
            AppType::Sonarr => api::sonarr::search_episodes(arr, ids),
            _ => api::radarr::search(arr, ids),
        };
        Action::new(write).done("Search started").run(cx);
    }

    fn search_all(&mut self, cx: &mut Context<Self>) {
        let write = match (self.arr.app, self.cutoff) {
            (AppType::Lidarr, false) => api::lidarr::search_missing(&self.arr),
            (AppType::Lidarr, true) => api::lidarr::search_cutoff_unmet(&self.arr),
            (AppType::Sonarr, false) => api::sonarr::search_missing(&self.arr),
            (AppType::Sonarr, true) => api::sonarr::search_cutoff_unmet(&self.arr),
            (_, false) => api::radarr::search_missing(&self.arr),
            (_, true) => api::radarr::search_cutoff_unmet(&self.arr),
        };
        let words = item::words(self.arr.app);
        let count = self.pages.total(cx).max(0) as usize;
        let what = format::count(count, words.part, words.parts);
        shell::confirm(
            format!("Search for {what}?"),
            "This asks every indexer once for each.",
            "Search",
            move |_, cx| Action::new(write.clone()).done("Search started").run(cx),
            cx,
        );
    }

    /// Stops monitoring what was picked.
    fn give_up(arr: &Arr, ids: &[i64]) -> Option<Write> {
        match arr.app {
            AppType::Lidarr => Some(api::lidarr::monitor_albums(arr, ids, false)),
            AppType::Sonarr => Some(api::sonarr::monitor_episodes(arr, ids, false)),
            _ => item::bulk_edit(arr, ids, &json!({ "monitored": false })),
        }
    }

    fn row(&self, lack: &Lack, cx: &mut Context<Self>) -> AnyElement {
        let (id, parent) = (lack.id, lack.parent);
        let picked = self.picked.as_ref().map(|picked| picked.contains(&id));
        let (search, choose) = (self.arr.clone(), self.arr.clone());
        let (target, title) = (
            lack.target,
            format::joined([lack.title.to_string(), lack.line.clone()]),
        );
        Row::new(("lack", id as usize), lack.title.clone())
            .single()
            .line(lack.line.clone())
            .leading(match picked {
                Some(on) => div()
                    .m(px(-12.))
                    .mr(px(-4.))
                    .child(Checkbox::new("check", on, "Select"))
                    .into_any_element(),
                None => Poster::new(
                    Some(self.arr.id.clone()),
                    lack.poster.clone(),
                    lack.title.clone(),
                    shape(self.arr.app),
                    px(40.),
                )
                .radius(px(4.))
                .into_any_element(),
            })
            .selected(picked == Some(true))
            .when(picked.is_none(), |row| {
                row.trailing(
                    line()
                        .child(
                            IconButton::new("search", Icon::Search, "Search")
                                .on_click(move |_, _, cx| Self::search(&search, &[id], cx)),
                        )
                        .child(
                            IconButton::new("choose", Icon::ManageSearch, "Choose a release")
                                .on_click(move |_, _, cx| {
                                    open_page(
                                        &choose,
                                        ArrPage::Releases {
                                            target,
                                            title: title.clone(),
                                        },
                                        cx,
                                    );
                                }),
                        ),
                )
            })
            .on_hold(cx.listener(move |this, _, _, cx| {
                this.picked.get_or_insert_default().insert(id);
                cx.notify();
            }))
            .on_click(cx.listener(move |this, _, _, cx| match &mut this.picked {
                Some(picked) => {
                    if !picked.remove(&id) {
                        picked.insert(id);
                    }
                    cx.notify();
                }
                None => match target {
                    Target::Album(artist, album) => {
                        open_page(&this.arr, ArrPage::Album { artist, album }, cx);
                    }
                    _ => open_item(&this.arr, parent, cx),
                },
            }))
            .into_any_element()
    }
}

impl Page for Wanted {
    fn back(&mut self, cx: &mut Context<Self>) -> bool {
        cx.notify();
        self.picked.take().is_some()
    }

    fn holds_back(&self, _: &App) -> bool {
        self.picked.is_some()
    }
}

impl Render for Wanted {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scheme = cx.scheme();
        let total = self.pages.total(cx);
        let (rows, list, none) = (self.rows.clone(), &self.list, self.rows.is_empty());
        let (page, cutoff) = (cx.entity(), self.cutoff);
        let (body, refreshing, stale) = self.pages.clone().view(window, cx, |cx| {
            if none {
                let text = if cutoff {
                    "Everything is good enough"
                } else {
                    "Nothing is missing"
                };
                return empty(Icon::CheckCircle, text, cx).into_any_element();
            }
            SectionList::new(list, move |_, row, _, cx| match rows.get(row) {
                Some(lack) => page.update(cx, |this, cx| this.row(lack, cx)),
                None => div().into_any_element(),
            })
            .into_any_element()
        });
        let pages = self.pages.clone();
        let picking = self.picked.as_ref().map(|picked| {
            let mut ids: Vec<_> = picked.iter().copied().collect();
            ids.sort_unstable();
            ids
        });
        let scaffold = match picking {
            Some(ids) => {
                let empty = ids.is_empty();
                let (searched, dropped) = (
                    (self.arr.clone(), ids.clone()),
                    (self.arr.clone(), ids.clone()),
                );
                let done = cx.weak_entity();
                Scaffold::new(format!("{} selected", ids.len()))
                    .closes()
                    .action(
                        IconButton::new("all", Icon::SelectAll, "Select all").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.picked = Some(this.rows.iter().map(|lack| lack.id).collect());
                                cx.notify();
                            }),
                        ),
                    )
                    .bottom(
                        line()
                            .flex_none()
                            .w_full()
                            .min_h(px(64.))
                            .px(px(16.))
                            .gap(px(8.))
                            .justify_end()
                            .bg(scheme.container)
                            .child(
                                Button::text("drop", "Stop monitoring")
                                    .disabled(empty)
                                    .on_click(move |_, _, cx| {
                                        let Some(write) = Self::give_up(&dropped.0, &dropped.1)
                                        else {
                                            return;
                                        };
                                        let done = done.clone();
                                        Action::new(write)
                                            .done("No longer monitored")
                                            .then(move |_, cx| {
                                                done.update(cx, |this, cx| {
                                                    this.picked = None;
                                                    cx.notify();
                                                })
                                                .ok();
                                            })
                                            .run(cx);
                                    }),
                            )
                            .child(
                                Button::filled("search", "Search")
                                    .icon(Icon::Search)
                                    .disabled(empty)
                                    .on_click(move |_, _, cx| {
                                        Self::search(&searched.0, &searched.1, cx);
                                    }),
                            ),
                    )
            }
            None => Scaffold::new("Wanted")
                .subtitle(match total {
                    0 => String::new(),
                    total => format::grouped(total),
                })
                .action(
                    IconButton::new("search-all", Icon::Search, "Search for all")
                        .disabled(none)
                        .on_click(cx.listener(|this, _, _, cx| this.search_all(cx))),
                )
                .below_bar(tabs(
                    "wanted-tabs",
                    ["Missing", "Below the cutoff"],
                    usize::from(self.cutoff),
                    cx.listener(|this, tab: &usize, _, cx| this.show(*tab == 1, cx)),
                    cx,
                )),
        };
        scaffold.body(
            col()
                .size_full()
                .children(stale.map(|text| stale_line(text, cx).flex_none()))
                .child(div().flex_1().min_h_0().child(pull::refreshable(
                    "wanted",
                    refreshing,
                    self.list.at_top(),
                    move |_, cx| pages.refresh(cx),
                    body,
                ))),
        )
    }
}
