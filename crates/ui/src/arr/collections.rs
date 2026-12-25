//! Radarr's collections: the films of a series, and which are missing.

use api::{Arr, Collection};
use gpui::prelude::*;
use gpui::{Context, Entity, ScrollHandle, Subscription, Window, div, px};

use super::add::add_by_tmdb;
use super::edit::{form_sheet, send_form};
use super::item::{self, POSTER, Refs, name_or, picture, words};
use super::library::{Card, card, columns};
use super::{Page as ArrPage, open_page};
use crate::action::Action;
use crate::form::{Form, Spec};
use crate::format;
use crate::kit::{
    Chip, FieldEvent, Foot, Icon, IconButton, Keyboard, Poster, Row, Scaffold, Section,
    SectionList, Sections, Shape, TextField, Type as _, col, content_width, empty, line, pull,
    skeleton_rows, stale_line,
};
use crate::load::{self, Remote};
use crate::shell::Page;
use crate::theme::ActiveTheme as _;

fn all(arr: &Arr, cx: &mut gpui::App) -> Entity<Remote<Vec<Collection>>> {
    Remote::map(
        api::radarr::collections(arr),
        |list| {
            let mut all = list.items;
            all.sort_by_key(|collection| format::folded(&collection.title));
            all
        },
        cx,
    )
}

pub struct Collections {
    arr: Arr,
    remote: Entity<Remote<Vec<Collection>>>,
    only_missing: bool,
    search: Option<(Entity<TextField>, Subscription)>,
    rows: Vec<usize>,
    list: Sections,
    _watch: Subscription,
}

impl Collections {
    pub fn new(arr: Arr, cx: &mut Context<Self>) -> Self {
        let remote = all(&arr, cx);
        let watch = cx.observe(&remote, |this: &mut Self, _, cx| this.arrange(cx));
        Self {
            arr,
            remote,
            only_missing: false,
            search: None,
            rows: Vec::new(),
            list: Sections::default(),
            _watch: watch,
        }
    }

    /// A few hundred collections at most.
    fn arrange(&mut self, cx: &mut Context<Self>) {
        let query = self
            .search
            .as_ref()
            .map(|(field, _)| format::folded(field.read(cx).text()))
            .unwrap_or_default();
        self.rows = self
            .remote
            .read(cx)
            .value()
            .into_iter()
            .flat_map(|all| all.iter().enumerate())
            .filter(|(_, collection)| {
                (!self.only_missing || collection.missing_movies > 0)
                    && format::folded(&collection.title).contains(query.trim())
            })
            .map(|(index, _)| index)
            .collect();
        self.list.set(vec![Section::new("", self.rows.len())]);
        cx.notify();
    }

    fn open_search(&mut self, cx: &mut Context<Self>) {
        let field = cx.new(|cx| {
            TextField::new("", cx)
                .placeholder("Search collections")
                .keyboard(Keyboard::Search)
                .bare()
                .autofocus()
        });
        let watch = cx.subscribe(&field, |this, _, event, cx| {
            if *event == FieldEvent::Changed {
                this.list.scroll_to_top();
                this.arrange(cx);
            }
        });
        self.search = Some((field, watch));
        cx.notify();
    }
}

/// Changes one setting of a collection.
fn set_monitored(arr: &Arr, collection: &Collection, on: bool, cx: &mut gpui::App) {
    let edit = api::CollectionUpdate {
        collection_ids: vec![collection.id],
        monitored: Some(on),
        ..api::CollectionUpdate::default()
    };
    Action::new(api::radarr::edit_collections(arr, &edit)).run(cx);
}

fn monitor_button(arr: &Arr, collection: &Collection) -> IconButton {
    let (on, arr, collection) = (collection.monitored, arr.clone(), collection.clone());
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
    .on_click(move |_, _, cx| set_monitored(&arr, &collection, !on, cx))
}

impl Page for Collections {
    fn back(&mut self, cx: &mut Context<Self>) -> bool {
        let open = self.search.take().is_some();
        if open {
            self.arrange(cx);
        }
        open
    }

    fn holds_back(&self, _: &gpui::App) -> bool {
        self.search.is_some()
    }
}

impl Render for Collections {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (rows, arr, list) = (self.rows.clone(), self.arr.clone(), &self.list);
        let remote = self.remote.clone();
        let body = load::view(
            &remote,
            window,
            cx,
            |cx| skeleton_rows(Some((px(44.), px(66.))), cx).into_any_element(),
            |all, _, cx| {
                if rows.is_empty() {
                    return empty(Icon::VideoLibrary, "No collections", cx).into_any_element();
                }
                SectionList::new(list, move |_, row, _, cx| {
                    let Some(collection) = rows.get(row).and_then(|place| all.get(*place)) else {
                        return div().into_any_element();
                    };
                    let (opened, id) = (arr.clone(), collection.id);
                    let total = collection.movies.len();
                    Row::new(("collection", id as usize), name_or(&collection.title, id))
                        .line(format::count(total, "movie", "movies"))
                        .when(collection.missing_movies > 0, |row| {
                            row.colored_line(
                                format!("{} missing", collection.missing_movies),
                                cx.scheme().error,
                            )
                        })
                        .leading(
                            Poster::new(
                                Some(arr.id.clone()),
                                picture(&collection.images, POSTER),
                                collection.title.clone(),
                                Shape::Poster,
                                px(44.),
                            )
                            .radius(px(6.)),
                        )
                        .trailing(monitor_button(&arr, collection))
                        .on_click(move |_, _, cx| {
                            open_page(&opened, ArrPage::Collection(id), cx);
                        })
                        .into_any_element()
                })
                .into_any_element()
            },
        );
        let page = match &self.search {
            Some((field, _)) => Scaffold::new("Search").title_view(field.clone()),
            None => {
                let arr = self.arr.clone();
                Scaffold::new("Collections")
                    .action(
                        IconButton::new("search", Icon::Search, "Search")
                            .on_click(cx.listener(|this, _, _, cx| this.open_search(cx))),
                    )
                    .action(
                        IconButton::new("update", Icon::Sync, "Update all").on_click(
                            move |_, _, cx| {
                                Action::new(api::radarr::refresh_collections(&arr))
                                    .done("Update started")
                                    .run(cx);
                            },
                        ),
                    )
                    .below_bar(
                        line().px(px(16.)).child(
                            Chip::new("missing", "With missing movies")
                                .selected(self.only_missing)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.only_missing = !this.only_missing;
                                    this.arrange(cx);
                                })),
                        ),
                    )
            }
        };
        let refreshing = remote.read(cx).refreshing();
        let stale = remote.read(cx).stale();
        page.body(
            col()
                .size_full()
                .children(stale.map(|text| stale_line(text, cx).flex_none()))
                .child(div().flex_1().min_h_0().child(pull::refreshable(
                    "collections",
                    refreshing,
                    self.list.at_top(),
                    move |_, cx| load::refresh(&remote, cx),
                    body,
                ))),
        )
    }
}

pub struct CollectionPage {
    arr: Arr,
    id: i64,
    remote: Entity<Remote<Vec<Collection>>>,
    /// Ids in the library by TMDB's number.
    library: Entity<Remote<std::collections::HashMap<i64, i64>>>,
    refs: Entity<Refs>,
    scroll: ScrollHandle,
    _watch: Vec<Subscription>,
}

impl CollectionPage {
    pub fn new(arr: Arr, id: i64, cx: &mut Context<Self>) -> Self {
        let remote = all(&arr, cx);
        let library = Remote::map(
            api::radarr::movies(&arr),
            |list| list.iter().map(|movie| (movie.tmdb_id, movie.id)).collect(),
            cx,
        );
        let watch = vec![
            cx.observe(&remote, |_, _, cx| cx.notify()),
            cx.observe(&library, |_, _, cx| cx.notify()),
        ];
        Self {
            refs: cx.new(|cx| Refs::new(&arr, cx)),
            arr,
            id,
            remote,
            library,
            scroll: ScrollHandle::new(),
            _watch: watch,
        }
    }

    fn edit(&mut self, collection: &Collection, cx: &mut Context<Self>) {
        let refs = self.refs.read(cx);
        let specs = vec![
            Spec::toggle("/monitored", "Monitored"),
            Spec::toggle("/searchOnAdd", "Search when a movie is added"),
            Spec::choice(
                "/qualityProfileId",
                "Quality profile",
                refs.profile_choices(cx),
            ),
            Spec::choice(
                "/minimumAvailability",
                "Minimum availability",
                item::availability(),
            ),
            Spec::choice("/rootFolderPath", "Root folder", refs.root_choices(cx)),
            Spec::tags("/tags"),
        ];
        let arr = self.arr.clone();
        let form = cx.new(|cx| Form::new(&arr, collection, specs, cx));
        form_sheet(
            "Edit",
            "Save",
            form,
            "collection",
            move |form, cx| {
                if let Some(collection) = form.read(cx).record::<Collection>() {
                    let write = api::radarr::save_collection(&arr, &collection);
                    send_form(form, write, "collection", "Saved", |_, _| {}, cx);
                }
            },
            cx,
        );
    }
}

impl Page for CollectionPage {}

impl Render for CollectionPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let id = self.id;
        let collection = self
            .remote
            .read(cx)
            .value()
            .and_then(|all| all.iter().find(|collection| collection.id == id))
            .cloned();
        let (columns, side) = columns(content_width(window), 128.);
        let remote = self.remote.clone();
        let library = self.library.read(cx).value().cloned().unwrap_or_default();
        let (arr, refs, scroll) = (self.arr.clone(), self.refs.clone(), self.scroll.clone());
        let shown = collection.clone();
        let body = load::view(
            &remote,
            window,
            cx,
            |cx| skeleton_rows(None, cx).into_any_element(),
            |_, _, cx| {
                let Some(collection) = shown else {
                    return empty(Icon::VideoLibrary, "This collection is gone", cx)
                        .into_any_element();
                };
                let scheme = cx.scheme();
                let mut movies = collection.movies.clone();
                movies.sort_by_key(|movie| if movie.year > 0 { movie.year } else { i64::MAX });
                let cards = movies.into_iter().map(|movie| {
                    let there = library.get(&movie.tmdb_id).copied();
                    let (arr_tap, refs, tmdb) = (arr.clone(), refs.clone(), movie.tmdb_id);
                    card(
                        &arr,
                        Card {
                            id: movie.tmdb_id,
                            title: name_or(&movie.title, movie.tmdb_id),
                            subtitle: match movie.year {
                                0 => String::new(),
                                year => year.to_string(),
                            }
                            .into(),
                            poster: picture(&movie.images, POSTER),
                            shape: Shape::Poster,
                            width: side,
                        },
                        cx,
                    )
                    .when(there.is_none(), |this| {
                        this.opacity(0.55).child(
                            div()
                                .absolute()
                                .top(px(6.))
                                .right(px(6.))
                                .rounded_full()
                                .p(px(4.))
                                .bg(scheme.primary)
                                .child(Icon::Add.sized(px(18.), scheme.on_primary)),
                        )
                    })
                    .on_click(move |_, _, cx| match there {
                        Some(id) => super::open_item(&arr_tap, id, cx),
                        None => add_by_tmdb(&arr_tap, tmdb, &refs, cx),
                    })
                });
                div()
                    .id("collection")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .when(!collection.overview.is_empty(), |this| {
                        this.child(
                            div()
                                .px(px(16.))
                                .py(px(8.))
                                .body_medium()
                                .text_color(scheme.on_surface)
                                .child(crate::kit::said("overview", collection.overview.clone())),
                        )
                    })
                    .child(
                        line()
                            .flex_wrap()
                            .items_start()
                            .gap(px(12.))
                            .p(px(16.))
                            .w(side * columns as f32 + px(12. * (columns as f32 - 1.) + 33.))
                            .children(cards),
                    )
                    .child(Foot)
                    .into_any_element()
            },
        );
        let edited = collection.clone();
        Scaffold::new(
            collection
                .as_ref()
                .map(|collection| collection.title.clone())
                .unwrap_or_else(|| words(self.arr.app).title.to_owned()),
        )
        .actions(
            collection
                .as_ref()
                .map(|collection| monitor_button(&self.arr, collection).into_any_element()),
        )
        .actions(edited.map(|collection| {
            IconButton::new("edit", Icon::Edit, "Edit")
                .on_click(cx.listener(move |this, _, _, cx| this.edit(&collection, cx)))
                .into_any_element()
        }))
        .body(body)
    }
}
