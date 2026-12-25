//! The library: a grid of posters or a list, with filters, sorting and changes to several at once.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use api::{Arr, Paging};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, Role, SharedString, Subscription, Task,
    UniformListScrollHandle, Window, div, linear_color_stop, linear_gradient, px, uniform_list,
};
use serde::{Deserialize, Serialize};

use super::edit;
use super::item::{self, Item, Refs, shape, words};
use crate::action::Action;
use crate::form::{pick, sheet_title};
use crate::kit::{
    Button, Checkbox, Chip, FieldEvent, Icon, IconButton, Keyboard, Poster, Row, Scaffold, Shape,
    TextField, Type as _, col, content_width, empty, line, pull, ripple, skeleton_grid,
    skeleton_rows, stale_line,
};
use crate::load::{self, Remote};
use crate::shell::{self, MenuItem, Page};
use crate::theme::ActiveTheme as _;
use crate::{Services, format, hub, prefs};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Sort {
    #[default]
    Title,
    Year,
    Added,
    Size,
    Next,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filter {
    pub monitored: Option<bool>,
    pub missing: bool,
    pub profiles: BTreeSet<i64>,
    pub genres: BTreeSet<String>,
    pub from: Option<i64>,
    pub to: Option<i64>,
    pub folders: BTreeSet<String>,
    pub tags: BTreeSet<i64>,
}

impl Filter {
    fn takes(&self, item: &Item) -> bool {
        self.monitored.is_none_or(|on| item.monitored == on)
            && (!self.missing || item.missing)
            && (self.profiles.is_empty() || self.profiles.contains(&item.profile))
            && (self.genres.is_empty()
                || item.genres.iter().any(|genre| self.genres.contains(genre)))
            && self.from.is_none_or(|from| item.year >= from)
            && self.to.is_none_or(|to| item.year > 0 && item.year <= to)
            && (self.folders.is_empty() || self.folders.contains(&item.folder))
            && (self.tags.is_empty() || item.tags.iter().any(|tag| self.tags.contains(tag)))
    }
}

/// How the user likes one library, kept for the next start.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Look {
    list: bool,
    sort: Sort,
    descending: bool,
    filter: Filter,
    saved: Vec<(String, Filter)>,
}

/// Which rows to show, in which order. Runs off GPUI's thread.
fn arrange(items: &[Item], look: &Look, query: &str) -> Vec<u32> {
    let query: Vec<&str> = query.split_whitespace().collect();
    let mut rows: Vec<u32> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| {
            look.filter.takes(item) && query.iter().all(|word| item.haystack.contains(word))
        })
        .map(|(index, _)| index as u32)
        .collect();
    let at = |index: &u32| &items[*index as usize];
    // The items come by title, and a stable sort keeps that among equals.
    match look.sort {
        Sort::Title => {}
        Sort::Year => rows.sort_by_key(|row| at(row).year),
        Sort::Added => rows.sort_by_key(|row| at(row).added),
        Sort::Size => rows.sort_by_key(|row| at(row).size),
        Sort::Next => rows.sort_by_key(|row| at(row).next.unwrap_or(i64::MAX)),
    }
    if look.descending {
        rows.reverse();
    }
    rows
}

pub struct Library {
    arr: Arr,
    items: Entity<Remote<Vec<Item>>>,
    refs: Entity<Refs>,
    queued: Entity<Remote<HashSet<i64>>>,
    look: Look,
    rows: Arc<Vec<u32>>,
    /// The items the rows count in. A newer answer comes with rows of its own.
    shown: Option<Arc<Vec<Item>>>,
    arranging: Option<Task<()>>,
    /// What was picked, while picking.
    picked: Option<HashSet<i64>>,
    search: Option<(Entity<TextField>, Subscription)>,
    scroll: UniformListScrollHandle,
    _watch: Vec<Subscription>,
}

impl Library {
    pub fn new(arr: Arr, cx: &mut Context<Self>) -> Self {
        let items = item::library(&arr, cx);
        let refs = cx.new(|cx| Refs::new(&arr, cx));
        let queued = Remote::map(
            arr.queue(&Paging::first(1000)),
            |page| {
                page.records
                    .iter()
                    .flat_map(|item| [item.movie_id, item.series_id, item.artist_id])
                    .filter(|id| *id > 0)
                    .collect()
            },
            cx,
        );
        let watch = vec![
            cx.observe(&items, |this: &mut Self, items, cx| {
                let now = items.read(cx).value().cloned();
                let same = match (&now, &this.shown) {
                    (Some(now), Some(shown)) => Arc::ptr_eq(now, shown),
                    (None, _) => true,
                    _ => false,
                };
                if !same {
                    this.arrange(cx);
                }
                cx.notify();
            }),
            cx.observe(&refs, |_, _, cx| cx.notify()),
            cx.observe(&queued, |_, _, cx| cx.notify()),
        ];
        let look = prefs::get(&Self::key(&arr), cx);
        Self {
            arr,
            items,
            refs,
            queued,
            look,
            rows: Arc::default(),
            shown: None,
            arranging: None,
            picked: None,
            search: None,
            scroll: UniformListScrollHandle::new(),
            _watch: watch,
        }
    }

    fn key(arr: &Arr) -> String {
        format!("library/{}", arr.id.0)
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let Some(items) = self.items.read(cx).value().cloned() else {
            return;
        };
        let query = self
            .search
            .as_ref()
            .map(|(field, _)| format::folded(field.read(cx).text()))
            .unwrap_or_default();
        let (look, input) = (self.look.clone(), items.clone());
        let client = cx.global::<Services>().client.clone();
        let rows = load::offload(&client, move || arrange(&input, &look, &query));
        self.arranging = Some(cx.spawn(async move |this, cx| {
            let Ok(rows) = rows.await else { return };
            this.update(cx, |this, cx| {
                this.rows = Arc::new(rows);
                this.shown = Some(items);
                cx.notify();
            })
            .ok();
        }));
    }

    /// Changes how the library is shown, and keeps it.
    fn set_look(&mut self, change: impl FnOnce(&mut Look), cx: &mut Context<Self>) {
        let before = self.look.clone();
        change(&mut self.look);
        if before == self.look {
            return;
        }
        prefs::set(&Self::key(&self.arr), &self.look, cx);
        if before.filter != self.look.filter
            || before.sort != self.look.sort
            || before.descending != self.look.descending
        {
            self.scroll
                .scroll_to_item_strict(0, gpui::ScrollStrategy::Top);
            self.arrange(cx);
        }
        cx.notify();
    }

    fn open_search(&mut self, cx: &mut Context<Self>) {
        let field = cx.new(|cx| {
            TextField::new("", cx)
                .placeholder(format!("Search {}", words(self.arr.app).many))
                .keyboard(Keyboard::Search)
                .bare()
                .autofocus()
        });
        let watch = cx.subscribe(&field, |this, _, event, cx| {
            if *event == FieldEvent::Changed {
                this.scroll
                    .scroll_to_item_strict(0, gpui::ScrollStrategy::Top);
                this.arrange(cx);
            }
        });
        self.search = Some((field, watch));
        cx.notify();
    }

    fn tap(&mut self, id: i64, cx: &mut Context<Self>) {
        match &mut self.picked {
            Some(picked) => {
                if !picked.remove(&id) {
                    picked.insert(id);
                }
                cx.notify();
            }
            None => super::open_item(&self.arr, id, cx),
        }
    }

    fn hold(&mut self, id: i64, cx: &mut Context<Self>) {
        self.picked.get_or_insert_default().insert(id);
        cx.notify();
    }

    fn picked_ids(&self) -> Vec<i64> {
        let mut ids: Vec<_> = self.picked.iter().flatten().copied().collect();
        ids.sort_unstable();
        ids
    }

    /// How far down the list is.
    #[cfg(test)]
    pub(crate) fn depth(&self) -> gpui::Pixels {
        -self.scroll.0.borrow().base_handle.offset().y
    }

    /// What was picked, each with whether it is monitored.
    fn picked_states(&self) -> Vec<(i64, bool)> {
        let items = self.shown.iter().flat_map(|items| items.iter());
        items
            .filter(|item| {
                self.picked
                    .as_ref()
                    .is_some_and(|all| all.contains(&item.id))
            })
            .map(|item| (item.id, item.monitored))
            .collect()
    }

    fn sort_menu(&mut self, event: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let now = self.look.sort;
        let sort = |label: &'static str, sort: Sort| {
            let this = this.clone();
            MenuItem::new(label, move |_, cx| {
                this.update(cx, |this, cx| {
                    this.set_look(
                        |look| {
                            // The same one again turns it around. New ones start the way that
                            // is asked for most: newest and largest first.
                            look.descending = match look.sort == sort {
                                true => !look.descending,
                                false => matches!(sort, Sort::Year | Sort::Added | Sort::Size),
                            };
                            look.sort = sort;
                        },
                        cx,
                    );
                })
                .ok();
            })
            .checked(now == sort)
        };
        let mut items = vec![sort("Title", Sort::Title)];
        if self.arr.app != model::AppType::Lidarr {
            items.push(sort("Year", Sort::Year));
        }
        items.push(sort("Date added", Sort::Added));
        items.push(sort("Size on disk", Sort::Size));
        if self.arr.app != model::AppType::Radarr {
            items.push(sort("Next release", Sort::Next));
        }
        shell::menu(event.position(), items, cx);
    }

    fn more_menu(&mut self, event: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let arr = self.arr.clone();
        let list = self.look.list;
        let mut items = vec![
            MenuItem::new(if list { "Show posters" } else { "Show a list" }, {
                let this = this.clone();
                move |_, cx| {
                    this.update(cx, |this, cx| this.set_look(|look| look.list = !list, cx))
                        .ok();
                }
            })
            .icon(if list { Icon::GridView } else { Icon::ViewList }),
            MenuItem::new("Select", {
                let this = this.clone();
                move |_, cx| {
                    this.update(cx, |this, cx| {
                        this.picked = Some(HashSet::new());
                        cx.notify();
                    })
                    .ok();
                }
            })
            .icon(Icon::CheckBox),
            MenuItem::new("Update all", {
                let arr = arr.clone();
                move |_, cx| {
                    Action::new(item::refresh(&arr, None))
                        .done("Update started")
                        .run(cx);
                }
            })
            .icon(Icon::Refresh),
        ];
        if self.look.filter != Filter::default() {
            items.push(
                MenuItem::new("Save this filter", {
                    let this = this.clone();
                    move |_, cx| {
                        this.update(cx, |this, cx| this.save_filter(cx)).ok();
                    }
                })
                .icon(Icon::BookmarkBorder),
            );
        }
        for (name, _) in &self.look.saved {
            let (this, name) = (this.clone(), name.clone());
            items.push(
                MenuItem::new(format!("Forget \"{name}\""), move |_, cx| {
                    this.update(cx, |this, cx| {
                        this.set_look(|look| look.saved.retain(|(saved, _)| *saved != name), cx);
                    })
                    .ok();
                })
                .icon(Icon::Delete),
            );
        }
        shell::menu(event.position(), items, cx);
    }

    fn save_filter(&mut self, cx: &mut Context<Self>) {
        let field = cx.new(|cx| TextField::new("Name", cx).autofocus());
        let this = cx.weak_entity();
        shell::dialog(
            move |_, cx| {
                let (typed, this) = (field.clone(), this.clone());
                shell::dialog_frame(
                    "Save filter",
                    field.clone(),
                    [
                        Button::text("cancel", "Cancel").on_click(|_, _, cx| shell::close(cx)),
                        Button::text("save", "Save").on_click(move |_, _, cx| {
                            let name = typed.read(cx).trimmed().to_owned();
                            if name.is_empty() {
                                return typed
                                    .update(cx, |field, cx| field.set_error(Some("Needed"), cx));
                            }
                            shell::close(cx);
                            this.update(cx, |this, cx| {
                                this.set_look(
                                    |look| {
                                        look.saved.retain(|(saved, _)| *saved != name);
                                        look.saved.push((name, look.filter.clone()));
                                    },
                                    cx,
                                );
                            })
                            .ok();
                        }),
                    ],
                    cx,
                )
            },
            cx,
        );
    }

    fn toggle_all(&mut self, cx: &mut Context<Self>) {
        let Some(items) = &self.shown else { return };
        let all: HashSet<i64> = self
            .rows
            .iter()
            .filter_map(|row| items.get(*row as usize))
            .map(|item| item.id)
            .collect();
        if let Some(picked) = &mut self.picked {
            *picked = if *picked == all { HashSet::new() } else { all };
        }
        cx.notify();
    }

    fn picking_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let scheme = cx.scheme();
        let none = self.picked.as_ref().is_none_or(HashSet::is_empty);
        let (arr, ids) = (self.arr.clone(), self.picked_ids());
        let button = |id: &'static str, icon: Icon, label: &'static str| {
            IconButton::new(id, icon, label).disabled(none)
        };
        let (refreshed, deleted) = ((arr.clone(), ids.clone()), (arr.clone(), ids.clone()));
        let refs = self.refs.clone();
        let this = cx.weak_entity();
        line()
            .flex_none()
            .w_full()
            .h(px(56.))
            .px(px(8.))
            .bg(scheme.container)
            .justify_between()
            .child(
                IconButton::new("all", Icon::SelectAll, "Select all")
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_all(cx))),
            )
            .child(
                line()
                    .child(
                        button("refresh", Icon::Refresh, "Update").on_click(move |_, _, cx| {
                            Action::new(item::refresh(&refreshed.0, Some(&refreshed.1)))
                                .done("Update started")
                                .run(cx);
                        }),
                    )
                    .child(button("edit", Icon::Edit, "Edit").on_click(cx.listener(
                        move |this, _, _, cx| {
                            edit::edit_many(&arr, this.picked_states(), &refs, cx);
                        },
                    )))
                    .child(
                        button("delete", Icon::Delete, "Delete").on_click(move |_, _, cx| {
                            let this = this.clone();
                            edit::delete_dialog(
                                &deleted.0,
                                deleted.1.clone(),
                                None,
                                move |cx| {
                                    this.update(cx, |this, cx| {
                                        this.picked = None;
                                        cx.notify();
                                    })
                                    .ok();
                                },
                                cx,
                            );
                        }),
                    ),
            )
            .into_any_element()
    }

    fn chips(&self, cx: &mut Context<Self>) -> AnyElement {
        let filter = &self.look.filter;
        let mut chips: Vec<AnyElement> = self
            .look
            .saved
            .iter()
            .enumerate()
            .map(|(index, (name, saved))| {
                let on = saved == filter;
                let saved = saved.clone();
                Chip::new(("saved", index), name.clone())
                    .icon(Icon::Bookmark)
                    .selected(on)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let next = if on { Filter::default() } else { saved.clone() };
                        this.set_look(|look| look.filter = next, cx);
                    }))
                    .into_any_element()
            })
            .collect();
        chips.push(
            Chip::new(
                "monitored",
                match filter.monitored {
                    Some(false) => "Unmonitored",
                    _ => "Monitored",
                },
            )
            .selected(filter.monitored.is_some())
            .on_click(cx.listener(|this, _, _, cx| {
                this.set_look(
                    |look| {
                        look.filter.monitored = match look.filter.monitored {
                            None => Some(true),
                            Some(true) => Some(false),
                            Some(false) => None,
                        };
                    },
                    cx,
                );
            }))
            .into_any_element(),
        );
        chips.push(
            Chip::new("missing", "Missing")
                .selected(filter.missing)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_look(|look| look.filter.missing = !look.filter.missing, cx);
                }))
                .into_any_element(),
        );
        let year = match (filter.from, filter.to) {
            (None, None) => "Year".to_owned(),
            (Some(from), Some(to)) if from == to => from.to_string(),
            (Some(from), Some(to)) => format!("{from} to {to}"),
            (Some(from), None) => format!("From {from}"),
            (None, Some(to)) => format!("Until {to}"),
        };
        let some = |label: &'static str, count: usize| match count {
            0 => label.to_owned(),
            count => format!("{label} · {count}"),
        };
        let mut sheets = vec![
            (
                "quality",
                some("Quality", filter.profiles.len()),
                !filter.profiles.is_empty(),
                Group::Profiles,
            ),
            (
                "genre",
                some("Genre", filter.genres.len()),
                !filter.genres.is_empty(),
                Group::Genres,
            ),
            (
                "folder",
                some("Folder", filter.folders.len()),
                !filter.folders.is_empty(),
                Group::Folders,
            ),
            (
                "tags",
                some("Tags", filter.tags.len()),
                !filter.tags.is_empty(),
                Group::Tags,
            ),
        ];
        if self.arr.app != model::AppType::Lidarr {
            let on = filter.from.is_some() || filter.to.is_some();
            sheets.insert(2, ("year", year, on, Group::Years));
        }
        chips.extend(sheets.into_iter().map(|(id, label, on, group)| {
            Chip::new(id, label)
                .selected(on)
                .trailing(Icon::ArrowDropDown)
                .on_click(cx.listener(move |this, _, _, cx| this.pick_filter(group, cx)))
                .into_any_element()
        }));
        if *filter != Filter::default() {
            chips.insert(
                0,
                IconButton::new("clear", Icon::Close, "Clear filters")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_look(|look| look.filter = Filter::default(), cx);
                    }))
                    .into_any_element(),
            );
        }
        line()
            .id("filters")
            .flex_none()
            .w_full()
            .overflow_x_scroll()
            .gap(px(8.))
            .px(px(16.))
            .children(chips)
            .into_any_element()
    }

    fn pick_filter(&mut self, group: Group, cx: &mut Context<Self>) {
        let this = cx.entity();
        shell::sheet(
            move |_, cx| this.update(cx, |this, cx| this.filter_sheet(group, cx)),
            cx,
        );
    }

    fn filter_sheet(&mut self, group: Group, cx: &mut Context<Self>) -> AnyElement {
        let items = self.items.read(cx).value().cloned().unwrap_or_default();
        let filter = &self.look.filter;
        let choice = |label: String,
                      on: bool,
                      change: Box<dyn Fn(&mut Filter)>,
                      index: usize,
                      cx: &mut Context<Self>| {
            Row::new(("filter", index), label.clone())
                .leading(div().m(px(-12.)).child(Checkbox::new("check", on, label)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_look(|look| change(&mut look.filter), cx);
                }))
                .into_any_element()
        };
        fn toggle<T: Ord + Clone>(set: &mut BTreeSet<T>, value: &T) {
            if !set.remove(value) {
                set.insert(value.clone());
            }
        }
        let (title, rows): (_, Vec<AnyElement>) = match group {
            Group::Profiles => {
                let used: BTreeSet<_> = items.iter().map(|item| item.profile).collect();
                let on = filter.profiles.clone();
                let names: Vec<_> = used
                    .iter()
                    .map(|id| (*id, self.refs.read(cx).profile_name(*id, cx)))
                    .collect();
                let rows = names.into_iter().enumerate().map(|(index, (id, name))| {
                    let name = if name.is_empty() {
                        format!("Profile {id}")
                    } else {
                        name
                    };
                    let change = move |filter: &mut Filter| toggle(&mut filter.profiles, &id);
                    choice(name, on.contains(&id), Box::new(change), index, cx)
                });
                ("Quality profile", rows.collect())
            }
            Group::Genres | Group::Folders => {
                let genres = matches!(group, Group::Genres);
                let used: BTreeSet<&String> = match genres {
                    true => items.iter().flat_map(|item| &item.genres).collect(),
                    false => items.iter().map(|item| &item.folder).collect(),
                };
                let on = if genres {
                    filter.genres.clone()
                } else {
                    filter.folders.clone()
                };
                let rows = used
                    .into_iter()
                    .filter(|name| !name.is_empty())
                    .enumerate()
                    .map(|(index, name)| {
                        let value = name.clone();
                        let change = move |filter: &mut Filter| match genres {
                            true => toggle(&mut filter.genres, &value),
                            false => toggle(&mut filter.folders, &value),
                        };
                        choice(name.clone(), on.contains(name), Box::new(change), index, cx)
                    });
                (if genres { "Genre" } else { "Folder" }, rows.collect())
            }
            Group::Tags => {
                let used: BTreeSet<_> = items.iter().flat_map(|item| item.tags.clone()).collect();
                let on = filter.tags.clone();
                let names: Vec<_> = used
                    .iter()
                    .map(|id| (*id, self.refs.read(cx).tag_names(&[*id], cx).join("")))
                    .collect();
                let rows = names.into_iter().enumerate().map(|(index, (id, name))| {
                    let name = if name.is_empty() {
                        format!("Tag {id}")
                    } else {
                        name
                    };
                    let change = move |filter: &mut Filter| toggle(&mut filter.tags, &id);
                    choice(name, on.contains(&id), Box::new(change), index, cx)
                });
                ("Tags", rows.collect())
            }
            Group::Years => {
                let mut years: Vec<_> = items
                    .iter()
                    .map(|item| item.year)
                    .filter(|year| *year > 0)
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect();
                years.reverse();
                let bound =
                    |label: &'static str, now: Option<i64>, from: bool, cx: &mut Context<Self>| {
                        let mut choices =
                            vec![crate::form::Choice::new(serde_json::Value::Null, "Any")];
                        choices.extend(
                            years
                                .iter()
                                .map(|year| crate::form::Choice::new(*year, year.to_string())),
                        );
                        let this = cx.weak_entity();
                        Row::new(label, label)
                            .line(now.map_or("Any".to_owned(), |year| year.to_string()))
                            .on_click(move |_, _, cx| {
                                let this = this.clone();
                                pick(
                                    label,
                                    choices.clone(),
                                    now.into(),
                                    move |year, cx| {
                                        this.update(cx, |this, cx| {
                                            this.set_look(
                                                |look| {
                                                    let year = year.as_i64();
                                                    match from {
                                                        true => look.filter.from = year,
                                                        false => look.filter.to = year,
                                                    }
                                                },
                                                cx,
                                            );
                                        })
                                        .ok();
                                    },
                                    cx,
                                );
                            })
                            .into_any_element()
                    };
                let (from, to) = (filter.from, filter.to);
                (
                    "Year",
                    vec![bound("From", from, true, cx), bound("Until", to, false, cx)],
                )
            }
        };
        let none = rows.is_empty();
        col()
            .child(sheet_title(title, cx))
            .children(rows)
            .when(none, |this| {
                this.child(div().h(px(160.)).child(empty(
                    Icon::FilterList,
                    "Nothing to choose",
                    cx,
                )))
            })
            .into_any_element()
    }
}

#[derive(Clone, Copy)]
enum Group {
    Profiles,
    Genres,
    Years,
    Folders,
    Tags,
}

/// How a grid of pictures fills a width: how many in a row, and how wide each is.
pub(super) fn columns(width: gpui::Pixels, wanted: f32) -> (usize, gpui::Pixels) {
    let room = width.as_f32() - 32.;
    let count = ((room + 12.) / (wanted + 12.)).floor().max(2.);
    (count as usize, px((room - 12. * (count - 1.)) / count))
}

fn badge(text: &'static str, back: gpui::Hsla, front: gpui::Hsla) -> impl IntoElement {
    div()
        .px(px(6.))
        .py(px(1.))
        .rounded(px(6.))
        .bg(back)
        .text_color(front)
        .label_small()
        .child(text)
}

/// The mark on the corner of something that can be picked.
fn tick(on: bool, cx: &App) -> impl IntoElement + use<> {
    let scheme = cx.scheme();
    div()
        .absolute()
        .top(px(6.))
        .left(px(6.))
        .flex()
        .items_center()
        .justify_center()
        .size(px(28.))
        .rounded_full()
        .bg(match on {
            true => scheme.primary,
            false => scheme.container_highest.opacity(0.85),
        })
        .when(on, |this| {
            this.child(Icon::Check.sized(px(18.), scheme.on_primary))
        })
}

/// A picture with its title over the lower edge.
pub(super) struct Card {
    pub id: i64,
    pub title: SharedString,
    pub subtitle: SharedString,
    pub poster: Option<SharedString>,
    pub shape: Shape,
    pub width: gpui::Pixels,
}

pub(super) fn card(arr: &Arr, card: Card, cx: &App) -> gpui::Stateful<gpui::Div> {
    let scheme = cx.scheme();
    let light = gpui::rgb(0xf2f2f2);
    let height = match card.shape {
        Shape::Poster => card.width * 1.5,
        _ => card.width,
    };
    let has_picture = card.poster.is_some();
    div()
        .id(("card", card.id as usize))
        .role(Role::Button)
        .aria_label(match card.subtitle.is_empty() {
            true => card.title.clone(),
            false => format!("{}, {}", card.title, card.subtitle).into(),
        })
        .relative()
        .flex_none()
        .w(card.width)
        .h(height)
        .rounded(px(12.))
        .cursor_pointer()
        .focusable()
        .tab_stop(true)
        .child(Poster::new(
            Some(arr.id.clone()),
            card.poster,
            card.title.clone(),
            card.shape,
            card.width,
        ))
        .child(
            col()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .justify_end()
                .min_h(px(72.))
                .p(px(8.))
                .rounded_b(px(12.))
                .when(has_picture, |this| {
                    this.bg(linear_gradient(
                        180.,
                        linear_color_stop(gpui::black().opacity(0.), 0.),
                        linear_color_stop(gpui::black().opacity(0.8), 1.),
                    ))
                    .text_color(light)
                })
                .when(!has_picture, |this| {
                    this.text_color(scheme.on_primary_container)
                })
                .child(
                    div()
                        .body_medium()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .line_clamp(2)
                        .text_ellipsis()
                        .child(card.title),
                )
                .when(!card.subtitle.is_empty(), |this| {
                    this.child(
                        div()
                            .label_small()
                            .truncate()
                            .opacity(0.85)
                            .child(card.subtitle),
                    )
                }),
        )
        .child(ripple(light.into(), Some(px(12.))))
}

fn subtitle(item: &Item) -> String {
    let year = if item.year > 0 {
        item.year.to_string()
    } else {
        String::new()
    };
    let parts = match item.total > 1 {
        true => format!("{} / {}", item.have, item.total),
        false => String::new(),
    };
    format::joined([year, parts])
}

impl Page for Library {
    fn back(&mut self, cx: &mut Context<Self>) -> bool {
        if self.picked.take().is_some() {
            cx.notify();
            return true;
        }
        if self.search.take().is_some() {
            self.arrange(cx);
            cx.notify();
            return true;
        }
        false
    }

    fn holds_back(&self, _: &App) -> bool {
        self.picked.is_some() || self.search.is_some()
    }
}

impl Render for Library {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let words = words(self.arr.app);
        let shape = shape(self.arr.app);
        let width = content_width(window);
        let (columns, side) = columns(width, 128.);
        let height = if shape == Shape::Poster {
            side * 1.5
        } else {
            side
        };
        let list = self.look.list;
        let remote = self.items.clone();
        let count = self.rows.len();
        let foot = cx.theme().foot.get();
        let stale = remote.read(cx).stale();
        let page = if let Some(picked) = &self.picked {
            Scaffold::new(match picked.len() {
                0 => "Select".to_owned(),
                count => format!("{count} selected"),
            })
            .closes()
            .bottom(self.picking_bar(cx))
        } else if let Some((field, _)) = &self.search {
            Scaffold::new("Search").title_view(field.clone())
        } else {
            Scaffold::new(words.title)
                .subtitle(match self.shown {
                    Some(_) => format::grouped(count as i64),
                    None => String::new(),
                })
                .action(
                    IconButton::new("search", Icon::Search, "Search")
                        .on_click(cx.listener(|this, _, _, cx| this.open_search(cx))),
                )
                .action(
                    IconButton::new("sort", Icon::Sort, "Sort")
                        .on_click(cx.listener(Self::sort_menu)),
                )
                .action(
                    IconButton::new("add", Icon::Add, "Add").on_click(cx.listener(
                        |this, _, _, cx| super::open_page(&this.arr, super::Page::add(), cx),
                    )),
                )
                .action(
                    IconButton::new("more", Icon::MoreVert, "More")
                        .on_click(cx.listener(Self::more_menu)),
                )
                .below_bar(self.chips(cx))
        };
        let loading = move |cx: &App| match list {
            true => skeleton_rows(Some((px(44.), px(66.))), cx).into_any_element(),
            false => skeleton_grid(columns, side, height, cx).into_any_element(),
        };
        let body = match (load::shown(&remote, cx, loading), self.shown.clone()) {
            (Err(instead), _) => instead,
            // The first order is on its way.
            (Ok(_), None) => div().into_any_element(),
            (Ok(items), _) if items.is_empty() => {
                let arr = self.arr.clone();
                empty(Icon::VideoLibrary, format!("No {}", words.many), cx)
                    .child(
                        Button::filled("first", format!("Add {}", words.one)).on_click(
                            move |_, _, cx| super::open_page(&arr, super::Page::add(), cx),
                        ),
                    )
                    .into_any_element()
            }
            _ if self.rows.is_empty() => empty(Icon::FilterList, "No match", cx).into_any_element(),
            (Ok(_), Some(shown)) => {
                let rows = self.rows.clone();
                let queued = self.queued.read(cx).value().cloned().unwrap_or_default();
                let waiting = hub::waiting(&self.arr.id, item::kind(self.arr.app), cx);
                let badges = move |id: i64| Badges {
                    queued: queued.contains(&id),
                    waiting: waiting.contains(&id),
                };
                let (arr, picked, refs) = (
                    self.arr.clone(),
                    self.picked.clone().map(Arc::new),
                    self.refs.clone(),
                );
                let page = cx.entity();
                let scroll = self.scroll.clone();
                match list {
                    true => uniform_list("library", count, move |range, _, cx| {
                        range
                            .filter_map(|place| shown.get(*rows.get(place)? as usize))
                            .map(|item| {
                                table_row(
                                    &arr,
                                    item,
                                    &refs.read(cx).profile_name(item.profile, cx),
                                    badges(item.id),
                                    picked.as_ref().map(|picked| picked.contains(&item.id)),
                                    &page,
                                    cx,
                                )
                            })
                            .collect()
                    })
                    .track_scroll(&scroll)
                    .size_full()
                    .pb(foot)
                    .into_any_element(),
                    false => {
                        uniform_list("library", count.div_ceil(columns), move |range, _, cx| {
                            range
                                .map(|line_index| {
                                    let start = line_index * columns;
                                    line()
                                        .px(px(16.))
                                        .pt(px(12.))
                                        .gap(px(12.))
                                        .children(
                                            rows.iter()
                                                .skip(start)
                                                .take(columns)
                                                .filter_map(|row| shown.get(*row as usize))
                                                .map(|item| {
                                                    grid_card(
                                                        &arr,
                                                        item,
                                                        shape,
                                                        side,
                                                        badges(item.id),
                                                        picked
                                                            .as_ref()
                                                            .map(|ids| ids.contains(&item.id)),
                                                        &page,
                                                        cx,
                                                    )
                                                }),
                                        )
                                        .into_any_element()
                                })
                                .collect()
                        })
                        .track_scroll(&scroll)
                        .size_full()
                        .pb(foot + px(12.))
                        .into_any_element()
                    }
                }
            }
        };
        let (scroll, refreshed) = (self.scroll.clone(), remote.clone());
        let refreshing = remote.read(cx).refreshing();
        page.body(
            col()
                .size_full()
                .children(stale.map(|text| stale_line(text, cx).flex_none()))
                .child(div().flex_1().min_h_0().w_full().child(pull::refreshable(
                    "library-pull",
                    refreshing,
                    move || scroll.0.borrow().base_handle.offset().y >= px(0.),
                    move |_, cx| load::refresh(&refreshed, cx),
                    body,
                ))),
        )
    }
}

/// What goes on with an item: a download of it, or a change that was not sent yet.
#[derive(Clone, Copy)]
struct Badges {
    queued: bool,
    waiting: bool,
}

impl Badges {
    fn view(self, cx: &App) -> Vec<AnyElement> {
        let scheme = cx.scheme();
        let mut badges = Vec::new();
        if self.queued {
            badges.push(
                badge(
                    "Queued",
                    scheme.tertiary_container,
                    scheme.on_tertiary_container,
                )
                .into_any_element(),
            );
        }
        if self.waiting {
            badges.push(
                line()
                    .id("waiting")
                    .role(Role::Image)
                    .aria_label(item::WAITING)
                    .p(px(3.))
                    .rounded_full()
                    .bg(scheme.secondary_container)
                    .child(Icon::CloudUpload.sized(px(16.), scheme.on_secondary_container))
                    .into_any_element(),
            );
        }
        badges
    }
}

#[allow(clippy::too_many_arguments)]
fn grid_card(
    arr: &Arr,
    item: &Item,
    shape: Shape,
    side: gpui::Pixels,
    badges: Badges,
    picked: Option<bool>,
    page: &Entity<Library>,
    cx: &App,
) -> AnyElement {
    let scheme = cx.scheme();
    let id = item.id;
    let (tapped, held) = (page.clone(), page.clone());
    card(
        arr,
        Card {
            id,
            title: item.title.clone(),
            subtitle: subtitle(item).into(),
            poster: item.poster.clone(),
            shape,
            width: side,
        },
        cx,
    )
    .when(!item.monitored, |this| this.opacity(0.6))
    .when_some(picked, |this, on| this.aria_selected(on))
    .on_click(move |_, _, cx| tapped.update(cx, |page, cx| page.tap(id, cx)))
    .map(|this| {
        crate::kit::held(this, move |_, _, cx| {
            held.update(cx, |page, cx| page.hold(id, cx));
        })
    })
    .child(
        col()
            .absolute()
            .top(px(6.))
            .right(px(6.))
            .items_end()
            .gap(px(4.))
            .when(item.missing, |this| {
                this.child(badge(
                    "Missing",
                    scheme.error_container,
                    scheme.on_error_container,
                ))
            })
            .children(badges.view(cx)),
    )
    .when_some(picked, |this, on| {
        this.child(tick(on, cx)).when(on, |this| {
            this.child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(12.))
                    .border_2()
                    .border_color(scheme.primary),
            )
        })
    })
    .into_any_element()
}

fn table_row(
    arr: &Arr,
    item: &Item,
    profile: &str,
    badges: Badges,
    picked: Option<bool>,
    page: &Entity<Library>,
    cx: &App,
) -> AnyElement {
    let scheme = cx.scheme();
    let id = item.id;
    let (tapped, held) = (page.clone(), page.clone());
    let title = match item.year {
        0 => item.title.clone(),
        year => format!("{} ({year})", item.title).into(),
    };
    let size = if item.size > 0 {
        format::bytes(item.size)
    } else {
        String::new()
    };
    let parts = match item.total > 1 {
        true => format!("{} / {}", item.have, item.total),
        false => String::new(),
    };
    let details = format::joined([profile.to_owned(), parts, size]);
    Row::new(("item", id as usize), title)
        .single()
        // Every row has two lines, or the list could not count on equal heights.
        .line(if details.is_empty() {
            "\u{a0}".to_owned()
        } else {
            details
        })
        .leading(
            div()
                .relative()
                .child(Poster::new(
                    Some(arr.id.clone()),
                    item.poster.clone(),
                    item.title.clone(),
                    shape(arr.app),
                    px(44.),
                ))
                .when_some(picked, |this, on| this.child(tick(on, cx))),
        )
        .trailing(
            line()
                .gap(px(6.))
                .pr(px(8.))
                .when(item.missing, |this| {
                    this.child(badge(
                        "Missing",
                        scheme.error_container,
                        scheme.on_error_container,
                    ))
                })
                .children(badges.view(cx))
                .child(
                    div()
                        .id("monitored")
                        .role(Role::Image)
                        .aria_label(if item.monitored {
                            "Monitored"
                        } else {
                            "Not monitored"
                        })
                        .child(match item.monitored {
                            true => Icon::Bookmark.sized(px(24.), scheme.primary),
                            false => Icon::BookmarkBorder.sized(px(24.), scheme.outline),
                        }),
                ),
        )
        .selected(picked == Some(true))
        .on_click(move |_, _, cx| tapped.update(cx, |page, cx| page.tap(id, cx)))
        .on_hold(move |_, _, cx| held.update(cx, |page, cx| page.hold(id, cx)))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: i64, year: i64, monitored: bool, genre: &str) -> Item {
        Item {
            id,
            year,
            monitored,
            genres: vec![genre.to_owned()],
            haystack: format!("title {id}"),
            ..Item::default()
        }
    }

    #[test]
    fn filters_and_sorting_work_together() {
        let items = [
            item(1, 1999, true, "Drama"),
            item(2, 0, true, "Drama"),
            item(3, 2021, false, "Drama"),
            item(4, 2010, true, "Comedy"),
        ];
        let look = |filter: Filter, sort, descending| Look {
            filter,
            sort,
            descending,
            ..Look::default()
        };
        let drama = Filter {
            genres: BTreeSet::from(["Drama".to_owned()]),
            ..Filter::default()
        };
        assert_eq!(
            arrange(&items, &look(drama.clone(), Sort::Year, true), ""),
            [2, 0, 1]
        );
        let years = Filter {
            to: Some(2015),
            ..Filter::default()
        };
        // A movie without a year is in no range that ends.
        assert_eq!(
            arrange(&items, &look(years, Sort::Title, false), ""),
            [0, 3]
        );
        assert_eq!(
            arrange(&items, &look(drama, Sort::Title, false), "title 3"),
            [2]
        );
    }

    #[test]
    fn five_thousand_titles_are_quick() {
        let items: Vec<_> = (0..5000)
            .map(|id| item(id, 1950 + id % 75, id % 3 > 0, "Drama"))
            .collect();
        let look = Look {
            sort: Sort::Year,
            ..Look::default()
        };
        let start = std::time::Instant::now();
        assert_eq!(arrange(&items, &look, "title").len(), 5000);
        assert!(start.elapsed().as_millis() < 200, "{:?}", start.elapsed());
    }

    #[test]
    fn a_grid_fills_its_width() {
        let (count, side) = columns(px(412.), 128.);
        assert_eq!(count, 2);
        assert_eq!(side, px((412. - 32. - 12.) / 2.));
        assert_eq!(columns(px(320.), 128.).0, 2);
        assert!(columns(px(1280.), 128.).0 >= 8);
    }
}
