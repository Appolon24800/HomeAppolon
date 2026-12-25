//! What happened: the history and the blocklist.

use std::rc::Rc;

use api::{Arr, BlocklistItem, EventKind, HistoryItem, Paging};
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, SharedString, Subscription, Window, div, px};
use model::AppType;

use super::edit::fact;
use super::files::{format_names, language_names, quality_name, score};
use super::{item, open_item};
use crate::action::Action;
use crate::form::{sheet_title, words};
use crate::format;
use crate::kit::{
    Button, Chip, Icon, IconButton, Row, Scaffold, Section, SectionList, Sections, col, empty,
    line, pull, skeleton_rows, stale_line,
};
use crate::load::{self, Paged};
use crate::shell::{self, Page};
use crate::theme::ActiveTheme as _;

/// What an event is called, its icon, and whether it is bad.
pub fn event(kind: &EventKind) -> (String, Icon, bool) {
    use EventKind::*;
    let (name, icon, bad) = match kind {
        Grabbed | ReleaseGrabbed => ("Grabbed", Icon::Download, false),
        DownloadFolderImported
        | MovieFolderImported
        | SeriesFolderImported
        | ArtistFolderImported
        | TrackFileImported
        | DownloadImported => ("Imported", Icon::DownloadDone, false),
        DownloadFailed => ("Download failed", Icon::ErrorOutline, true),
        MovieFileDeleted | EpisodeFileDeleted | TrackFileDeleted => {
            ("File deleted", Icon::Delete, false)
        }
        MovieFileRenamed | EpisodeFileRenamed | TrackFileRenamed => {
            ("Renamed", Icon::DriveFileRenameOutline, false)
        }
        DownloadIgnored => ("Ignored", Icon::Block, false),
        AlbumImportIncomplete => ("Import incomplete", Icon::Warning, true),
        TrackFileRetagged => ("Tags written", Icon::Label, false),
        other => return (words(other.as_str()), Icon::History, false),
    };
    (name.to_owned(), icon, bad)
}

/// What an event was about, from what the server added to it.
fn subject(item: &HistoryItem) -> String {
    if let Some(series) = &item.series {
        let episode = item
            .episode
            .as_ref()
            .map(|episode| format!("{} {}", episode.code(), episode.title))
            .unwrap_or_default();
        return format::joined([series.title.clone(), episode]);
    }
    if let Some(album) = &item.album {
        let artist = item
            .artist
            .as_ref()
            .map(|artist| artist.artist_name.clone())
            .unwrap_or_default();
        return format::joined([artist, album.title.clone()]);
    }
    match &item.movie {
        Some(movie) => movie.title_and_year(),
        None => String::new(),
    }
}

/// An event. `named` leads with what it was about, for lists over the whole library.
pub fn history_row(
    arr: &Arr,
    index: usize,
    item: &HistoryItem,
    named: bool,
    cx: &App,
) -> AnyElement {
    let scheme = cx.scheme();
    let (name, icon, bad) = event(&item.event_type);
    let about = subject(item);
    let when = item::ago(&item.date);
    let quality = quality_name(item.quality.as_ref());
    let (title, lines) = match named && !about.is_empty() {
        true => (
            about,
            [
                format::joined([name, quality, when]),
                item.source_title.clone(),
            ],
        ),
        false => (
            format::joined([name, quality]),
            [when, item.source_title.clone()],
        ),
    };
    let (arr, tapped) = (arr.clone(), item.clone());
    let [first, second] = lines;
    Row::new(("history", index), title)
        .single()
        .line(first)
        .line(second)
        .leading(icon.sized(
            px(24.),
            if bad {
                scheme.error
            } else {
                scheme.on_surface_variant
            },
        ))
        .on_click(move |_, _, cx| open(&arr, tapped.clone(), cx))
        .into_any_element()
}

/// Everything the server noted about an event.
fn open(arr: &Arr, item: HistoryItem, cx: &mut App) {
    let arr = arr.clone();
    shell::sheet(
        move |_, cx| {
            let (name, ..) = event(&item.event_type);
            let data = |key: &str| item.data.get(key).cloned().unwrap_or_default();
            let number = |key: &str| data(key).parse::<i64>().ok();
            let when = item::zoned(&item.date)
                .map(|time| format!("{} {}", format::date(time.date()), format::clock(&time)))
                .unwrap_or_default();
            let facts = [
                fact("When", when, cx),
                fact("About", subject(&item), cx),
                fact("Release", item.source_title.clone(), cx),
                fact("Quality", quality_name(item.quality.as_ref()), cx),
                fact("Languages", language_names(&item.languages), cx),
                fact(
                    "Formats",
                    format::joined([
                        format_names(&item.custom_formats),
                        score(item.custom_format_score),
                    ]),
                    cx,
                ),
                fact("Indexer", data("indexer"), cx),
                fact(
                    "Client",
                    {
                        let name = data("downloadClientName");
                        if name.is_empty() {
                            data("downloadClient")
                        } else {
                            name
                        }
                    },
                    cx,
                ),
                fact("Group", data("releaseGroup"), cx),
                fact(
                    "Size",
                    number("size").map(format::bytes).unwrap_or_default(),
                    cx,
                ),
                fact("Message", data("message"), cx),
                fact("Reason", words(&data("reason")), cx),
                fact("From", data("droppedPath"), cx),
                fact("To", data("importedPath"), cx),
            ];
            let id = [item.movie_id, item.series_id, item.artist_id]
                .into_iter()
                .find(|id| *id > 0);
            let grabbed = item.event_type == EventKind::Grabbed;
            let (failed, about) = ((arr.clone(), item.clone()), arr.clone());
            col()
                .child(sheet_title(name, cx))
                .children(facts.into_iter().flatten())
                .child(
                    line()
                        .px(px(12.))
                        .pt(px(8.))
                        .justify_end()
                        .when(grabbed, |this| {
                            this.child(
                                Button::text("failed", "Mark as failed")
                                    .danger(true)
                                    .on_click(move |_, _, cx| {
                                        let (arr, item) = failed.clone();
                                        shell::confirm(
                                            "Mark as failed?",
                                            "The release is blocked, and another one is searched.",
                                            "Mark as failed",
                                            move |_, cx| {
                                                shell::close(cx);
                                                Action::new(arr.mark_failed(&item))
                                                    .done("Marked as failed")
                                                    .run(cx);
                                            },
                                            cx,
                                        );
                                    }),
                            )
                        })
                        .when_some(id, |this, id| {
                            this.child(Button::text("open", "Open").on_click(move |_, _, cx| {
                                shell::close(cx);
                                open_item(&about, id, cx);
                            }))
                        }),
                )
                .into_any_element()
        },
        cx,
    );
}

/// The kinds of events the history can be narrowed to.
fn kinds(app: AppType) -> Vec<EventKind> {
    use EventKind::*;
    match app {
        AppType::Lidarr => vec![
            Grabbed,
            TrackFileImported,
            DownloadFailed,
            TrackFileDeleted,
            TrackFileRenamed,
            TrackFileRetagged,
            DownloadIgnored,
        ],
        AppType::Sonarr => vec![
            Grabbed,
            DownloadFolderImported,
            DownloadFailed,
            EpisodeFileDeleted,
            EpisodeFileRenamed,
            DownloadIgnored,
        ],
        _ => vec![
            Grabbed,
            DownloadFolderImported,
            DownloadFailed,
            MovieFileDeleted,
            MovieFileRenamed,
            DownloadIgnored,
        ],
    }
}

/// Groups rows by day. Answers the sections and, for each, where its first row is.
fn days(times: impl Iterator<Item = Option<jiff::civil::Date>>) -> Vec<Section> {
    let mut sections: Vec<Section> = Vec::new();
    for day in times {
        let title: SharedString = day.map_or("No date".to_owned(), format::day).into();
        match sections.last_mut() {
            Some(last) if last.title == title => last.rows += 1,
            _ => sections.push(Section::new(title, 1)),
        }
    }
    sections
}

/// The place of a row in the whole list, from its section and its place there.
pub fn place(sections: &[Section], section: usize, row: usize) -> usize {
    sections
        .iter()
        .take(section)
        .map(|section| section.rows)
        .sum::<usize>()
        + row
}

pub struct History {
    arr: Arr,
    kind: Option<EventKind>,
    items: Entity<Paged<HistoryItem>>,
    rows: Rc<Vec<HistoryItem>>,
    sections: Rc<Vec<Section>>,
    list: Sections,
    _watch: Subscription,
}

impl History {
    pub fn new(arr: Arr, cx: &mut Context<Self>) -> Self {
        let items = cx.new(|cx| Paged::new(Self::ask(&arr, None), cx));
        let watch = cx.observe(&items, |this: &mut Self, items, cx| {
            let rows = items.read(cx).rows(|item| item.id, cx);
            let days = days(rows.iter().map(|item| item::day_of(&item.date, true)));
            this.rows = Rc::new(rows);
            this.sections = Rc::new(days.clone());
            this.list.set(days);
            cx.notify();
        });
        let list = Sections::default();
        let more = items.downgrade();
        list.on_scroll_near_end(move |_, cx| {
            more.update(cx, |items, cx| items.more(cx)).ok();
        });
        Self {
            arr,
            kind: None,
            items,
            rows: Rc::default(),
            sections: Rc::default(),
            list,
            _watch: watch,
        }
    }

    fn ask(
        arr: &Arr,
        kind: Option<&EventKind>,
    ) -> impl Fn(i64) -> model::Get<api::Page<HistoryItem>> + 'static {
        let (arr, number) = (arr.clone(), kind.and_then(|kind| kind.number(arr.app)));
        move |page| arr.history(&Paging::first(50).page(page).sort("date", true), number)
    }

    fn set_kind(&mut self, kind: Option<EventKind>, cx: &mut Context<Self>) {
        self.kind = kind;
        let ask = Self::ask(&self.arr, self.kind.as_ref());
        self.items.update(cx, |items, cx| items.restart(ask, cx));
        self.list.scroll_to_top();
        cx.notify();
    }
}

impl Page for History {}

impl Render for History {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let first = self.items.read(cx).first();
        let chips = line()
            .id("kinds")
            .flex_none()
            .overflow_x_scroll()
            .gap(px(8.))
            .px(px(16.))
            .children(
                kinds(self.arr.app)
                    .into_iter()
                    .enumerate()
                    .map(|(index, kind)| {
                        let on = self.kind.as_ref() == Some(&kind);
                        Chip::new(index, event(&kind).0)
                            .selected(on)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_kind((!on).then(|| kind.clone()), cx);
                            }))
                    }),
            );
        let (rows, sections, arr) = (self.rows.clone(), self.sections.clone(), self.arr.clone());
        let list = &self.list;
        let none = self.rows.is_empty();
        let body = load::view(
            &first,
            window,
            cx,
            |cx| skeleton_rows(Some((px(24.), px(24.))), cx).into_any_element(),
            |_, _, cx| {
                if none {
                    return empty(Icon::History, "Nothing yet", cx).into_any_element();
                }
                SectionList::new(list, move |section, row, _, cx| {
                    let index = place(&sections, section, row);
                    match rows.get(index) {
                        Some(item) => history_row(&arr, index, item, true, cx),
                        None => div().into_any_element(),
                    }
                })
                .into_any_element()
            },
        );
        let blocklist = self.arr.clone();
        let items = self.items.clone();
        let refreshing = first.read(cx).refreshing();
        let stale = first.read(cx).stale();
        Scaffold::new("History")
            .action(
                IconButton::new("blocklist", Icon::Block, "Blocklist").on_click(move |_, _, cx| {
                    super::open_page(&blocklist, super::Page::Blocklist, cx);
                }),
            )
            .below_bar(chips)
            .body(
                col()
                    .size_full()
                    .children(stale.map(|text| stale_line(text, cx).flex_none()))
                    .child(div().flex_1().min_h_0().child(pull::refreshable(
                        "history",
                        refreshing,
                        self.list.at_top(),
                        move |_, cx| items.update(cx, |items, cx| items.refresh(cx)),
                        body,
                    ))),
            )
    }
}

pub struct Blocklist {
    arr: Arr,
    items: Entity<Paged<BlocklistItem>>,
    rows: Rc<Vec<BlocklistItem>>,
    list: Sections,
    _watch: Subscription,
}

impl Blocklist {
    pub fn new(arr: Arr, cx: &mut Context<Self>) -> Self {
        let asked = arr.clone();
        let items = cx.new(|cx| {
            Paged::new(
                move |page| asked.blocklist(&Paging::first(50).page(page).sort("date", true)),
                cx,
            )
        });
        let watch = cx.observe(&items, |this: &mut Self, items, cx| {
            this.rows = Rc::new(items.read(cx).rows(|item| item.id, cx));
            this.list.set(vec![Section::new("", this.rows.len())]);
            cx.notify();
        });
        let list = Sections::default();
        let more = items.downgrade();
        list.on_scroll_near_end(move |_, cx| {
            more.update(cx, |items, cx| items.more(cx)).ok();
        });
        Self {
            arr,
            items,
            rows: Rc::default(),
            list,
            _watch: watch,
        }
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        let arr = self.arr.clone();
        shell::confirm(
            "Clear the blocklist?",
            "Every release on it may be grabbed again.",
            "Clear",
            move |_, cx| {
                Action::new(
                    arr.command(
                        "ClearBlocklist",
                        serde_json::Value::Null,
                        "Clear the blocklist",
                    )
                    .invalidates(arr.path("blocklist")),
                )
                .done("Clearing")
                .run(cx);
            },
            cx,
        );
    }
}

impl Page for Blocklist {}

impl Render for Blocklist {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let first = self.items.read(cx).first();
        let (rows, arr, list) = (self.rows.clone(), self.arr.clone(), &self.list);
        let none = self.rows.is_empty();
        let body = load::view(
            &first,
            window,
            cx,
            |cx| skeleton_rows(None, cx).into_any_element(),
            |_, _, cx| {
                if none {
                    return empty(Icon::Block, "Nothing is blocked", cx).into_any_element();
                }
                SectionList::new(list, move |_, row, _, _| {
                    let Some(item) = rows.get(row) else {
                        return div().into_any_element();
                    };
                    let about = item
                        .movie
                        .as_ref()
                        .map(|movie| movie.title_and_year())
                        .or(item.series.as_ref().map(|series| series.title.clone()))
                        .or(item
                            .artist
                            .as_ref()
                            .map(|artist| artist.artist_name.clone()))
                        .unwrap_or_default();
                    let (arr, id) = (arr.clone(), item.id);
                    Row::new(("blocked", row), item.source_title.clone())
                        .line(format::joined([
                            about,
                            quality_name(item.quality.as_ref()),
                            item.indexer.clone(),
                            item::ago(&item.date),
                        ]))
                        .long_line(item.message.clone())
                        .trailing(
                            IconButton::new("remove", Icon::Delete, "Remove from the blocklist")
                                .on_click(move |_, _, cx| {
                                    Action::new(arr.unblock(&[id])).done("Removed").run(cx);
                                }),
                        )
                        .into_any_element()
                })
                .into_any_element()
            },
        );
        let items = self.items.clone();
        let refreshing = first.read(cx).refreshing();
        Scaffold::new("Blocklist")
            .actions((!none).then(|| {
                IconButton::new("clear", Icon::DeleteSweep, "Clear the blocklist")
                    .on_click(cx.listener(|this, _, _, cx| this.clear(cx)))
                    .into_any_element()
            }))
            .body(pull::refreshable(
                "blocklist",
                refreshing,
                self.list.at_top(),
                move |_, cx| items.update(cx, |items, cx| items.refresh(cx)),
                body,
            ))
    }
}
