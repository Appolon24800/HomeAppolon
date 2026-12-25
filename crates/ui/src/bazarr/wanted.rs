//! What lacks subtitles, what happened, and what is blocked. Each has a half for series and one
//! for movies.

use api::Arr;
use api::bazarr::{
    self, SubtitleChoice, SubtitleEvent, SubtitleLanguage, SubtitleTask, Video, WantedSubtitle,
};
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, Window, px};
use model::ServerId;

use super::listing::{Chunk, Listing};
use super::{Page, mark, wanted_name, when};
use crate::action::{self, Action};
use crate::format;
use crate::kit::{Chip, Icon, IconButton, Row, Scaffold, line, tabs};
use crate::load::Remote;
use crate::route::Route;
use crate::shell::{self, MenuItem};
use crate::theme::{ActiveTheme as _, healthy};

const PAGE: i64 = 50;

/// Whether more follows this page. Bazarr does not number its pages.
fn more(page: usize, answer: &api::Page<impl Sized>) -> bool {
    let sent = answer.records.len() + answer.skipped;
    sent > 0 && page as i64 * PAGE + (sent as i64) < answer.total
}

fn half_tabs<T: 'static>(
    movies: bool,
    cx: &mut Context<T>,
    choose: impl Fn(&mut T, bool, &mut Context<T>) + 'static,
) -> AnyElement {
    let select = cx.listener(move |this, index: &usize, _, cx| choose(this, *index == 1, cx));
    tabs(
        "half",
        ["Series", "Movies"],
        usize::from(movies),
        select,
        cx,
    )
    .into_any_element()
}

pub(super) struct Wanted {
    arr: Arr,
    movies: bool,
    /// Series and movies. Each is made when its tab first opens.
    lists: [Option<Entity<Listing<WantedSubtitle>>>; 2],
}

impl Wanted {
    pub fn new(arr: Arr, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            arr,
            movies: false,
            lists: [None, None],
        };
        this.show(false, cx);
        this
    }

    fn show(&mut self, movies: bool, cx: &mut Context<Self>) {
        self.movies = movies;
        let [series_list, movies_list] = &mut self.lists;
        let place = if movies { movies_list } else { series_list };
        if place.is_none() {
            let (arr, rows) = (self.arr.clone(), self.arr.clone());
            let id = if movies {
                "wanted-movies"
            } else {
                "wanted-episodes"
            };
            *place = Some(Listing::new(
                id,
                move |page, cx| {
                    let start = page as i64 * PAGE;
                    let get = match movies {
                        true => bazarr::wanted_movies(&arr, start, PAGE),
                        false => bazarr::wanted_episodes(&arr, start, PAGE),
                    };
                    Remote::map(
                        get,
                        move |answer| Chunk {
                            more: more(page, &answer),
                            items: answer.records,
                        },
                        cx,
                    )
                },
                (Icon::TaskAlt, "Nothing missing"),
                move |item, _, cx| wanted_row(&rows, item, cx),
                cx,
            ));
        }
        cx.notify();
    }
}

fn video_of(series: i64, episode: i64, movie: i64) -> Video {
    match movie {
        0 => Video::Episode { series, episode },
        id => Video::Movie(id),
    }
}

fn route_of(server: &ServerId, video: Video) -> Route {
    Route::Bazarr {
        server: server.clone(),
        page: match video {
            Video::Movie(id) => Page::Movie { id },
            Video::Episode { series, episode } => Page::Episode {
                series,
                id: episode,
            },
        },
    }
}

fn wanted_row(arr: &Arr, item: &WantedSubtitle, cx: &App) -> AnyElement {
    let video = video_of(
        item.sonarr_series_id,
        item.sonarr_episode_id,
        item.radarr_id,
    );
    let (title, detail) = match video {
        Video::Movie(_) => (item.title.clone(), String::new()),
        Video::Episode { .. } => (
            item.series_title.clone(),
            format::joined([item.episode_number.clone(), item.episode_title.clone()]),
        ),
    };
    let route = route_of(&arr.id, video);
    let id = item.radarr_id.max(item.sonarr_episode_id) as usize;
    let chips = item
        .missing_subtitles
        .iter()
        .enumerate()
        .map(|(place, language)| download_chip(arr, video, place, language, cx));
    let mut row = Row::new(("wanted", id), title)
        .below(line().flex_wrap().gap(px(8.)).pt(px(4.)).children(chips))
        .on_click(move |_, _, cx| shell::open(route.clone(), cx));
    if !detail.is_empty() {
        row = row.line(detail);
    }
    row.into_any_element()
}

/// A missing language. A tap lets Bazarr find and download it.
fn download_chip(
    arr: &Arr,
    video: Video,
    place: usize,
    language: &SubtitleLanguage,
    cx: &App,
) -> Chip {
    let choice = SubtitleChoice {
        language: language.code2.clone(),
        forced: language.forced,
        hi: language.hi,
    };
    let name = wanted_name(language);
    let key = format!("wanted {video:?} {choice:?}");
    let busy = action::running(&key, cx);
    let write = bazarr::download(arr, video, &choice);
    Chip::new(("language", place), name.clone())
        .icon(if busy {
            Icon::HourglassEmpty
        } else {
            Icon::Download
        })
        .disabled(busy)
        .on_click(move |_, _, cx| {
            Action::new(write.clone())
                .key(key.clone())
                .done(format!("Searching {name}"))
                .run(cx);
        })
}

impl shell::Page for Wanted {}

impl Render for Wanted {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = self.lists.get(usize::from(self.movies)).cloned().flatten();
        Scaffold::new("Wanted")
            .below_bar(half_tabs(self.movies, cx, |this, movies, cx| {
                this.show(movies, cx);
            }))
            .actions([IconButton::new("tasks", Icon::Search, "Search all")
                .on_click(cx.listener(|this, _, _, cx| this.search_all(cx)))
                .into_any_element()])
            .body(gpui::div().size_full().children(list))
    }
}

impl Wanted {
    /// Bazarr searches everything that is missing in a task of its own.
    fn search_all(&self, cx: &mut Context<Self>) {
        let name = match self.movies {
            true => "wanted_search_missing_subtitles_movies",
            false => "wanted_search_missing_subtitles_series",
        };
        let write = bazarr::run_task(
            &self.arr,
            &SubtitleTask {
                job_id: name.to_owned(),
                name: "Search missing subtitles".to_owned(),
                ..Default::default()
            },
        );
        shell::confirm(
            "Search everything that is missing?",
            "This can use up the daily limit of the providers.",
            "Search",
            move |_, cx| Action::new(write.clone()).done("Searching").run(cx),
            cx,
        );
    }
}

/// History or blacklist.
pub(super) struct Events {
    arr: Arr,
    blacklist: bool,
    movies: bool,
    lists: [Option<Entity<Listing<SubtitleEvent>>>; 2],
}

impl Events {
    pub fn history(arr: Arr, cx: &mut Context<Self>) -> Self {
        Self::new(arr, false, cx)
    }

    pub fn blacklist(arr: Arr, cx: &mut Context<Self>) -> Self {
        Self::new(arr, true, cx)
    }

    fn new(arr: Arr, blacklist: bool, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            arr,
            blacklist,
            movies: false,
            lists: [None, None],
        };
        this.show(false, cx);
        this
    }

    fn show(&mut self, movies: bool, cx: &mut Context<Self>) {
        self.movies = movies;
        let blacklist = self.blacklist;
        let [series_list, movies_list] = &mut self.lists;
        let place = if movies { movies_list } else { series_list };
        if place.is_none() {
            let (arr, rows) = (self.arr.clone(), self.arr.clone());
            let row = move |event: &SubtitleEvent, _: &mut Window, cx: &mut App| {
                event_row(&rows, event, blacklist, movies, cx)
            };
            *place = Some(match blacklist {
                true => Listing::whole(
                    if movies {
                        "blacklist-movies"
                    } else {
                        "blacklist-episodes"
                    },
                    match movies {
                        true => bazarr::movie_blacklist(&arr),
                        false => bazarr::episode_blacklist(&arr),
                    },
                    |events| events.items,
                    (Icon::Block, "Nothing blocked"),
                    row,
                    cx,
                ),
                false => Listing::new(
                    if movies {
                        "history-movies"
                    } else {
                        "history-episodes"
                    },
                    move |page, cx| {
                        let start = page as i64 * PAGE;
                        let get = match movies {
                            true => bazarr::movie_history(&arr, start, PAGE),
                            false => bazarr::episode_history(&arr, start, PAGE),
                        };
                        Remote::map(
                            get,
                            move |answer| Chunk {
                                more: more(page, &answer),
                                items: answer.records,
                            },
                            cx,
                        )
                    },
                    (Icon::History, "Nothing happened yet"),
                    row,
                    cx,
                ),
            });
        }
        cx.notify();
    }

    fn clear(&self, cx: &mut Context<Self>) {
        let write = bazarr::unblacklist(&self.arr, self.movies, None);
        shell::confirm(
            "Clear the blacklist?",
            match self.movies {
                true => "Bazarr may download the blocked subtitles of all movies again.",
                false => "Bazarr may download the blocked subtitles of all series again.",
            },
            "Clear",
            move |_, cx| Action::new(write.clone()).done("Cleared").run(cx),
            cx,
        );
    }
}

fn action_name(action: Option<i64>) -> (&'static str, Icon) {
    match action {
        Some(0) => ("Deleted", Icon::Delete),
        Some(1) => ("Downloaded", Icon::Download),
        Some(2) => ("Downloaded by hand", Icon::Download),
        Some(3) => ("Upgraded", Icon::ArrowUpward),
        Some(4) => ("Uploaded", Icon::Upload),
        Some(5) => ("Synchronized", Icon::Sync),
        Some(6) => ("Translated", Icon::Translate),
        _ => ("Changed", Icon::History),
    }
}

fn event_row(
    arr: &Arr,
    event: &SubtitleEvent,
    blacklist: bool,
    movies: bool,
    cx: &App,
) -> AnyElement {
    let video = video_of(
        event.sonarr_series_id,
        event.sonarr_episode_id,
        event.radarr_id,
    );
    let title = match movies {
        true => event.title.clone(),
        false => format::joined([event.series_title.clone(), event.episode_number.clone()]),
    };
    let (name, icon) = match blacklist {
        true => ("", Icon::Block),
        false => action_name(event.action),
    };
    let time = match when(&event.parsed_timestamp) {
        time if time.is_empty() => event.timestamp.clone(),
        time => time,
    };
    let route = route_of(&arr.id, video);
    let id = event_id(event);
    let mut row = Row::new(("event", id), title)
        .icon(icon, cx)
        .line(format::joined([
            name.to_owned(),
            event.language.as_ref().map(wanted_name).unwrap_or_default(),
            event.provider.clone(),
            event.score.clone(),
        ]))
        .line(time)
        .on_click(move |_, _, cx| shell::open(route.clone(), cx));
    if blacklist {
        let write = bazarr::unblacklist(arr, movies, Some(event));
        row = row.trailing(
            IconButton::new("allow", Icon::Delete, "Remove from the blacklist")
                .on_click(move |_, _, cx| Action::new(write.clone()).done("Removed").run(cx)),
        );
    } else if event.blacklisted {
        row = row.trailing(mark(Icon::Block.sized(px(20.), cx.scheme().error)));
    } else if !event.subs_id.is_empty() && !event.provider.is_empty() {
        let write = bazarr::blacklist(arr, event);
        row = row.trailing(
            IconButton::new("event-more", Icon::MoreVert, "More").on_click(
                move |at: &gpui::ClickEvent, _, cx| {
                    let write = write.clone();
                    let block = MenuItem::new("Blacklist", move |_, cx| {
                        let write = write.clone();
                        shell::confirm(
                            "Blacklist this subtitle?",
                            "Bazarr deletes it and looks for another one.",
                            "Blacklist",
                            move |_, cx| Action::new(write.clone()).done("Blacklisted").run(cx),
                            cx,
                        );
                    })
                    .icon(Icon::Block)
                    .danger();
                    shell::menu(at.position(), vec![block], cx);
                },
            ),
        );
    } else if event.upgradable {
        row = row.trailing(mark(Icon::ArrowUpward.sized(px(20.), healthy())));
    }
    row.into_any_element()
}

/// Bazarr gives its events no id.
fn event_id(event: &SubtitleEvent) -> usize {
    use std::hash::{DefaultHasher, Hash as _, Hasher as _};
    let mut hasher = DefaultHasher::new();
    (
        &event.parsed_timestamp,
        event.sonarr_episode_id,
        event.radarr_id,
        &event.subs_id,
        event.action,
        &event.description,
    )
        .hash(&mut hasher);
    hasher.finish() as usize
}

impl shell::Page for Events {}

impl Render for Events {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = self.lists.get(usize::from(self.movies)).cloned().flatten();
        let clear = self.blacklist
            && list
                .as_ref()
                .is_some_and(|list| list.read(cx).items(cx).next().is_some());
        Scaffold::new(if self.blacklist {
            "Blacklist"
        } else {
            "History"
        })
        .actions(clear.then(|| {
            IconButton::new("clear", Icon::DeleteSweep, "Clear the blacklist")
                .on_click(cx.listener(|this, _, _, cx| this.clear(cx)))
                .into_any_element()
        }))
        .below_bar(half_tabs(self.movies, cx, |this, movies, cx| {
            this.show(movies, cx);
        }))
        .body(gpui::div().size_full().children(list))
    }
}
