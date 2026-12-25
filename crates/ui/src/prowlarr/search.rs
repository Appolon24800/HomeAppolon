//! One search over the indexers, with several results to grab at once.

use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::sync::Arc;

use api::prowlarr::IndexerQuery;
use api::{Arr, DownloadProtocol, Indexer, IndexerCategory, List, Release, prowlarr};
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, Subscription, WeakEntity, Window, div, px};

use crate::action::{self, Action};
use crate::bazarr::library::sheet_frame;
use crate::bazarr::listing::{Arrange, Listing};
use crate::bazarr::{mark, pill};
use crate::kit::{
    Button, Checkbox, Chip, FieldEvent, Icon, IconButton, Keyboard, Row, Scaffold, TextField,
    Type as _, col, empty, line, linear_progress, spinner,
};
use crate::load::{self, Remote};
use crate::shell::{self, MenuItem};
use crate::theme::{ActiveTheme as _, healthy};
use crate::{Services, format};

/// What Prowlarr calls the kinds of search.
const KINDS: [(&str, &str); 5] = [
    ("search", "Everything"),
    ("movie", "Movies"),
    ("tvsearch", "TV"),
    ("music", "Music"),
    ("book", "Books"),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Sort {
    #[default]
    Seeders,
    Size,
    Age,
    Indexer,
    Title,
}

impl Sort {
    const ALL: [(Self, &'static str); 5] = [
        (Self::Seeders, "Seeders"),
        (Self::Size, "Size"),
        (Self::Age, "Age"),
        (Self::Indexer, "Indexer"),
        (Self::Title, "Title"),
    ];

    fn arrange(self) -> Arrange<Release> {
        Arc::new(move |releases| {
            let mut places: Vec<usize> = (0..releases.len()).collect();
            let at = |place: &usize| releases.get(*place);
            match self {
                // Usenet has no seeders, and its results stay in the server's order.
                Self::Seeders => {
                    places.sort_by_key(|place| Reverse(at(place).and_then(|item| item.seeders)));
                }
                Self::Size => places.sort_by_key(|place| Reverse(at(place).map(|item| item.size))),
                Self::Age => places.sort_by(|a, b| {
                    let age = |place| at(place).map_or(0., |item| item.age_minutes);
                    age(a).total_cmp(&age(b))
                }),
                Self::Indexer => {
                    places.sort_by_cached_key(|place| at(place).map(|item| item.indexer.clone()));
                }
                Self::Title => places
                    .sort_by_cached_key(|place| at(place).map(|item| item.title.to_lowercase())),
            }
            vec![(String::new(), places)]
        })
    }
}

pub(super) struct Search {
    arr: Arr,
    field: Entity<TextField>,
    query: IndexerQuery,
    indexers: Entity<Remote<List<Indexer>>>,
    categories: Entity<Remote<List<IndexerCategory>>>,
    /// `None` until the first search.
    results: Option<Entity<Listing<Release>>>,
    sort: Sort,
    /// Results by their guid, which stays the same when they are sorted again.
    selected: BTreeSet<String>,
    _watch: Vec<Subscription>,
}

impl Search {
    pub fn new(arr: Arr, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| {
            TextField::new("Search", cx)
                .placeholder("Search the indexers")
                .keyboard(Keyboard::Search)
                .bare()
                .autofocus()
        });
        let watch = cx.subscribe(&field, |this: &mut Self, _, event: &FieldEvent, cx| {
            if *event == FieldEvent::Submit {
                this.search(cx);
            }
        });
        Self {
            indexers: Remote::new(arr.list::<Indexer>(), cx),
            categories: Remote::new(prowlarr::categories(&arr), cx),
            arr,
            field,
            query: IndexerQuery {
                kind: "search".to_owned(),
                limit: Some(100),
                ..IndexerQuery::default()
            },
            results: None,
            sort: Sort::default(),
            selected: BTreeSet::new(),
            _watch: vec![watch],
        }
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        self.query.text = self.field.read(cx).trimmed().to_owned();
        self.selected.clear();
        let row = row(cx.weak_entity(), self.arr.clone());
        let list = Listing::whole(
            "releases",
            prowlarr::search(&self.arr, &self.query),
            |all: List<Release>| all.items,
            (Icon::Search, "Nothing found"),
            row,
            cx,
        );
        let sort = self.sort.arrange();
        list.update(cx, |list, cx| list.arrange(sort, cx));
        self._watch.truncate(1);
        self._watch.push(cx.observe(&list, |_, _, cx| cx.notify()));
        self.results = Some(list);
        cx.notify();
    }

    fn change(&mut self, change: impl FnOnce(&mut IndexerQuery), cx: &mut Context<Self>) {
        change(&mut self.query);
        // Another question makes the results on screen wrong.
        if self.results.is_some() {
            self.search(cx);
        }
        cx.notify();
    }

    fn redraw(&self, cx: &mut Context<Self>) {
        if let Some(results) = &self.results {
            results.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    }

    fn toggle(&mut self, guid: &str, cx: &mut Context<Self>) {
        if !self.selected.remove(guid) {
            self.selected.insert(guid.to_owned());
        }
        self.redraw(cx);
    }

    fn grab_selected(&mut self, cx: &mut Context<Self>) {
        let Some(results) = &self.results else { return };
        let releases: Vec<Release> = results
            .read(cx)
            .items(cx)
            .filter(|release| self.selected.contains(&release.guid))
            .cloned()
            .collect();
        let done = format!(
            "Sent {}",
            format::count(releases.len(), "release", "releases")
        );
        Action::new(prowlarr::grab_all(&self.arr, &releases))
            .done(done)
            .run(cx);
        self.selected.clear();
        self.redraw(cx);
    }

    fn open_sort(&self, at: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let items = Sort::ALL
            .into_iter()
            .map(|(sort, name)| {
                let this = this.clone();
                MenuItem::new(name, move |_, cx| {
                    this.update(cx, |this, cx| {
                        this.sort = sort;
                        if let Some(results) = &this.results {
                            results.update(cx, |list, cx| list.arrange(sort.arrange(), cx));
                        }
                    })
                    .ok();
                })
                .checked(sort == self.sort)
            })
            .collect();
        shell::menu(at, items, cx);
    }

    fn open_filters(&self, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let (indexers, categories) = (self.indexers.clone(), self.categories.clone());
        shell::sheet(
            move |window, cx| {
                let Some(page) = this.upgrade() else {
                    return gpui::Empty.into_any_element();
                };
                let waiting = |cx: &App| {
                    div()
                        .p(px(16.))
                        .child(linear_progress(None, cx))
                        .into_any_element()
                };
                let chosen = page.read(cx).query.clone();
                let in_query = chosen.indexers.clone();
                let of = page.clone();
                let names = load::view(&indexers, window, cx, waiting, move |indexers, _, _| {
                    let chips = indexers
                        .iter()
                        .filter(|indexer| indexer.enable)
                        .map(|indexer| {
                            let (id, page) = (indexer.id, of.clone());
                            let on = in_query.contains(&id);
                            Chip::new(("indexer", id as usize), indexer.name.clone())
                                .selected(on)
                                .on_click(move |_, _, cx| {
                                    page.update(cx, |page, cx| {
                                        page.change(|query| flip(&mut query.indexers, id), cx);
                                    });
                                })
                        });
                    line()
                        .flex_wrap()
                        .gap(px(8.))
                        .children(chips)
                        .into_any_element()
                });
                let of = page.clone();
                let groups = load::view(&categories, window, cx, waiting, move |all, _, cx| {
                    let color = cx.scheme().on_surface_variant;
                    let groups = all.iter().map(|group| {
                        let parts = std::iter::once(group).chain(&group.sub_categories);
                        let chips = parts.map(|category| {
                            let (id, page) = (category.id, of.clone());
                            let on = chosen.categories.contains(&id);
                            // "Movies/HD" stands below "Movies" already.
                            let name = match category.name.split_once('/') {
                                Some((_, part)) => part.to_owned(),
                                None => format!("All {}", category.name),
                            };
                            Chip::new(("category", id as usize), name)
                                .selected(on)
                                .on_click(move |_, _, cx| {
                                    page.update(cx, |page, cx| {
                                        page.change(|query| flip(&mut query.categories, id), cx);
                                    });
                                })
                        });
                        col()
                            .child(
                                div()
                                    .pt(px(8.))
                                    .title_small()
                                    .text_color(color)
                                    .child(group.name.clone()),
                            )
                            .child(line().flex_wrap().gap(px(8.)).children(chips))
                    });
                    col().children(groups).into_any_element()
                });
                let color = cx.scheme().primary;
                let title = |text: &'static str| {
                    div()
                        .pt(px(8.))
                        .title_medium()
                        .text_color(color)
                        .child(text)
                };
                let clear = page.clone();
                let none = {
                    let query = &page.read(cx).query;
                    query.indexers.is_empty() && query.categories.is_empty()
                };
                let body = col()
                    .id("filters")
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(16.))
                    .child(title("Indexers"))
                    .child(names)
                    .child(title("Categories"))
                    .child(groups)
                    .child(line().justify_end().child(
                        Button::text("clear", "Search all").disabled(none).on_click(
                            move |_, _, cx| {
                                clear.update(cx, |page, cx| {
                                    page.change(
                                        |query| {
                                            query.indexers.clear();
                                            query.categories.clear();
                                        },
                                        cx,
                                    );
                                });
                            },
                        ),
                    ));
                sheet_frame("Search in", body, cx)
            },
            cx,
        );
    }
}

fn flip(ids: &mut Vec<i64>, id: i64) {
    match ids.iter().position(|have| *have == id) {
        Some(place) => {
            ids.remove(place);
        }
        None => ids.push(id),
    }
}

fn age(release: &Release) -> String {
    match release.age_minutes {
        minutes if minutes < 0. => String::new(),
        minutes if minutes >= 2. * 1440. => format!("{} d", (minutes / 1440.) as i64),
        minutes => format::duration((minutes * 60.) as i64),
    }
}

fn row(
    page: WeakEntity<Search>,
    arr: Arr,
) -> impl Fn(&Release, &mut Window, &mut App) -> AnyElement {
    move |release, _, cx| {
        let Some(search) = page.upgrade() else {
            return gpui::Empty.into_any_element();
        };
        let (selecting, selected) = {
            let search = search.read(cx);
            (
                !search.selected.is_empty(),
                search.selected.contains(&release.guid),
            )
        };
        let scheme = cx.scheme();
        let torrent = release.protocol == DownloadProtocol::Torrent;
        let peers = match (torrent, release.seeders) {
            (true, Some(seeders)) => {
                let color = match seeders {
                    0 => scheme.error,
                    1..=4 => scheme.tertiary,
                    _ => healthy(),
                };
                Some(
                    div()
                        .label_large()
                        .text_color(color)
                        .child(format::grouped(seeders)),
                )
            }
            _ => None,
        };
        let key = format!("grab {}", release.guid);
        let busy = action::running(&key, cx);
        let (guid, hold, click) = (release.guid.clone(), page.clone(), page.clone());
        let trailing = if selecting {
            let (check, guid) = (page.clone(), guid.clone());
            Checkbox::new("select", selected, release.title.clone())
                .on_change(move |_, _, cx| {
                    check.update(cx, |page, cx| page.toggle(&guid, cx)).ok();
                })
                .into_any_element()
        } else if busy {
            line()
                .size(px(48.))
                .justify_center()
                .child(spinner(px(24.), scheme.primary))
                .into_any_element()
        } else {
            let write = prowlarr::grab(&arr, release);
            line()
                .children(peers)
                .child(
                    IconButton::new("grab", Icon::Download, "Grab").on_click(move |_, _, cx| {
                        Action::new(write.clone())
                            .key(key.clone())
                            .done("Sent to the download client")
                            .run(cx);
                    }),
                )
                .into_any_element()
        };
        let shown = release.clone();
        let kind = match torrent {
            true => pill(
                "Torrent",
                scheme.tertiary_container,
                scheme.on_tertiary_container,
            ),
            false => pill(
                "Usenet",
                scheme.secondary_container,
                scheme.on_secondary_container,
            ),
        };
        Row::new(
            gpui::ElementId::Name(release.guid.clone().into()),
            release.title.clone(),
        )
        .line(format::joined([
            release.indexer.clone(),
            format::bytes(release.size),
            age(release),
        ]))
        .below(line().pt(px(4.)).child(kind))
        .trailing(match selecting {
            true => mark(trailing).into_any_element(),
            false => trailing,
        })
        .selected(selected)
        .on_hold({
            let guid = guid.clone();
            move |_, _, cx| {
                hold.update(cx, |page, cx| page.toggle(&guid, cx)).ok();
            }
        })
        .on_click(move |_, _, cx| match selecting {
            true => {
                click.update(cx, |page, cx| page.toggle(&guid, cx)).ok();
            }
            false => open_release(&shown, cx),
        })
        .into_any_element()
    }
}

/// Everything about a result, and its links.
fn open_release(release: &Release, cx: &mut App) {
    let release = release.clone();
    shell::sheet(
        move |_, cx| {
            let facts = [
                ("Indexer", release.indexer.clone()),
                ("Size", format::bytes(release.size)),
                ("Age", age(&release)),
                (
                    "Peers",
                    match (release.seeders, release.leechers) {
                        (Some(seeders), leechers) => format!(
                            "{} seeders, {} leechers",
                            format::grouped(seeders),
                            format::grouped(leechers.unwrap_or(0))
                        ),
                        _ => String::new(),
                    },
                ),
            ];
            let rows = facts
                .into_iter()
                .filter(|(_, value)| !value.is_empty())
                .map(|(name, value)| Row::new(name, name).line(value));
            let mut links = Vec::new();
            if release.info_url.starts_with("http") {
                let url = release.info_url.clone();
                links.push(
                    Row::new("info", "Open the page")
                        .icon(Icon::OpenInNew, cx)
                        .on_click(move |_, _, cx| {
                            cx.global::<Services>().platform.open_external(&url);
                        }),
                );
            }
            // A download link can hold the key of an indexer, so the phone keeps it private.
            for (id, name, link) in [
                ("magnet", "Copy the magnet link", &release.magnet_url),
                ("download", "Copy the download link", &release.download_url),
            ] {
                if !link.is_empty() {
                    let link = link.clone();
                    links.push(Row::new(id, name).icon(Icon::ContentCopy, cx).on_click(
                        move |_, _, cx| {
                            cx.global::<Services>().platform.copy(&link, true);
                            shell::close(cx);
                            shell::toast("Copied", cx);
                        },
                    ));
                }
            }
            let body = col()
                .id("release")
                .min_h_0()
                .overflow_y_scroll()
                .child(
                    div()
                        .px(px(16.))
                        .pb(px(8.))
                        .body_medium()
                        .text_color(cx.scheme().on_surface_variant)
                        .child(release.title.clone()),
                )
                .children(rows)
                .children(links);
            sheet_frame("Release", body, cx)
        },
        cx,
    );
}

impl shell::Page for Search {
    fn back(&mut self, cx: &mut Context<Self>) -> bool {
        let any = !self.selected.is_empty();
        self.selected.clear();
        self.redraw(cx);
        any
    }

    fn holds_back(&self, _: &App) -> bool {
        !self.selected.is_empty()
    }
}

impl Render for Search {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = match self.selected.len() {
            0 => Scaffold::new("Search")
                .title_view(self.field.clone())
                .action(
                    IconButton::new("filter", Icon::FilterList, "Indexers and categories")
                        .selected(
                            !self.query.indexers.is_empty() || !self.query.categories.is_empty(),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.open_filters(cx))),
                )
                .action(
                    IconButton::new("sort", Icon::Sort, "Sort").on_click(cx.listener(
                        |this, event: &gpui::ClickEvent, _, cx| {
                            this.open_sort(event.position(), cx)
                        },
                    )),
                ),
            count => Scaffold::new(format!("{count} selected")).closes().action(
                IconButton::new("grab-all", Icon::Download, "Grab")
                    .on_click(cx.listener(|this, _, _, cx| this.grab_selected(cx))),
            ),
        };
        let kinds = line()
            .id("kinds")
            .flex_none()
            .overflow_x_scroll()
            .gap(px(8.))
            .px(px(16.))
            .children(KINDS.into_iter().map(|(kind, name)| {
                Chip::new(kind, name)
                    .selected(self.query.kind == kind)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change(|query| query.kind = kind.to_owned(), cx);
                    }))
            }));
        let body = match &self.results {
            Some(results) => results.clone().into_any_element(),
            None => empty(Icon::ManageSearch, "Search for a release", cx).into_any_element(),
        };
        page.below_bar(kinds).body(body)
    }
}
