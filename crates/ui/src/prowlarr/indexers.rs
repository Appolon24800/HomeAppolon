//! The indexers: which ones work, on and off, priority, tests and changes to several at once.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use api::{
    AppProfile, ApplyTags, Arr, BulkEdit, DownloadProtocol, Indexer, IndexerPrivacy, IndexerStatus,
    List, Tag, prowlarr,
};
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, Subscription, WeakEntity, Window, div, px};

use super::Page;
use crate::action::{self, Action};
use crate::bazarr::library::sheet_frame;
use crate::bazarr::listing::{Arrange, Listing};
use crate::bazarr::{mark, pill, when};
use crate::kit::{
    Button, Checkbox, Chip, FieldEvent, Icon, IconButton, Keyboard, Radio, Row, Scaffold, Switch,
    TextField, Type as _, col, line, said, spinner,
};
use crate::load::Remote;
use crate::providers::Open;
use crate::shell::{self, MenuItem};
use crate::theme::ActiveTheme as _;
use crate::{Services, format};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Sort {
    #[default]
    Name,
    Priority,
    Protocol,
}

#[derive(Clone, Default, PartialEq)]
struct Filter {
    text: String,
    protocol: Option<DownloadProtocol>,
    privacy: Option<IndexerPrivacy>,
    /// On or off.
    enabled: Option<bool>,
    sort: Sort,
}

impl Filter {
    fn active(&self) -> bool {
        self.protocol.is_some() || self.privacy.is_some() || self.enabled.is_some()
    }

    fn arrange(self) -> Arrange<Indexer> {
        let text = format::folded(self.text.trim());
        Arc::new(move |indexers| {
            let mut places: Vec<usize> = indexers
                .iter()
                .enumerate()
                .filter(|(_, indexer)| {
                    (text.is_empty() || format::folded(&indexer.name).contains(&text))
                        && self
                            .protocol
                            .as_ref()
                            .is_none_or(|protocol| indexer.protocol == *protocol)
                        && self
                            .privacy
                            .as_ref()
                            .is_none_or(|privacy| indexer.privacy == *privacy)
                        && self.enabled.is_none_or(|on| indexer.enable == on)
                })
                .map(|(place, _)| place)
                .collect();
            places.sort_by_cached_key(|place| {
                let indexer = indexers.get(*place);
                let name = indexer.map(|indexer| format::folded(&indexer.name));
                let first = match self.sort {
                    Sort::Name => 0,
                    Sort::Priority => indexer.map_or(0, |indexer| indexer.priority),
                    Sort::Protocol => indexer.map_or(0, |indexer| {
                        i64::from(indexer.protocol == DownloadProtocol::Usenet)
                    }),
                };
                (first, name)
            });
            vec![(String::new(), places)]
        })
    }
}

pub(super) struct Indexers {
    arr: Arr,
    list: Entity<Listing<Indexer>>,
    /// Why Prowlarr paused an indexer, and until when.
    paused: Entity<Remote<HashMap<i64, IndexerStatus>>>,
    profiles: Entity<Remote<List<AppProfile>>>,
    tags: Entity<Remote<List<Tag>>>,
    filter: Filter,
    search: Option<Entity<TextField>>,
    selected: BTreeSet<i64>,
    watch: Vec<Subscription>,
}

impl Indexers {
    pub fn new(arr: Arr, cx: &mut Context<Self>) -> Self {
        let paused = Remote::map(
            prowlarr::statuses(&arr),
            |all| {
                all.into_iter()
                    .map(|status| (status.indexer_id, status))
                    .collect()
            },
            cx,
        );
        let list = Listing::whole(
            "indexers",
            arr.list::<Indexer>(),
            |all| all.items,
            (Icon::RssFeed, "No indexers"),
            row(cx.weak_entity(), arr.clone()),
            cx,
        );
        list.update(cx, |list, cx| {
            list.arrange(Filter::default().arrange(), cx);
        });
        let watch = vec![
            cx.observe(&paused, |this: &mut Self, _, cx| this.redraw(cx)),
            cx.observe(&list, |_, _, cx| cx.notify()),
        ];
        Self {
            profiles: Remote::new(arr.list::<AppProfile>(), cx),
            tags: Remote::new(arr.list::<Tag>(), cx),
            arr,
            list,
            paused,
            filter: Filter::default(),
            search: None,
            selected: BTreeSet::new(),
            watch,
        }
    }

    fn redraw(&self, cx: &mut Context<Self>) {
        self.list.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    fn change(&mut self, change: impl FnOnce(&mut Filter), cx: &mut Context<Self>) {
        change(&mut self.filter);
        let arrange = self.filter.clone().arrange();
        self.list.update(cx, |list, cx| list.arrange(arrange, cx));
        cx.notify();
    }

    fn toggle(&mut self, id: i64, cx: &mut Context<Self>) {
        if !self.selected.remove(&id) {
            self.selected.insert(id);
        }
        self.redraw(cx);
    }

    fn open_search(&mut self, cx: &mut Context<Self>) {
        let field = cx.new(|cx| {
            TextField::new("Search", cx)
                .placeholder("Search")
                .keyboard(Keyboard::Search)
                .bare()
                .autofocus()
        });
        self.watch.truncate(2);
        self.watch.push(
            cx.subscribe(&field, |this: &mut Self, field, event: &FieldEvent, cx| {
                if *event == FieldEvent::Changed {
                    let text = field.read(cx).text().to_owned();
                    this.change(|filter| filter.text = text, cx);
                }
            }),
        );
        self.search = Some(field);
        cx.notify();
    }

    fn open_filters(&self, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        shell::sheet(move |_, cx| filters(&this, cx), cx);
    }

    fn test_all(&self, cx: &mut Context<Self>) {
        let paused = self.paused.clone();
        Action::new(self.arr.test_all::<Indexer>())
            .key("test-all-indexers")
            .then(move |answer, cx| {
                let failed = answer
                    .flatten()
                    .map(|results| results.iter().filter(|result| !result.is_valid).count());
                let text = match failed {
                    None => return,
                    Some(0) => "All indexers work".to_owned(),
                    Some(count) => {
                        format!("{} failed", format::count(count, "indexer", "indexers"))
                    }
                };
                shell::toast(text, cx);
                crate::load::refresh(&paused, cx);
            })
            .run(cx);
    }

    fn delete_selected(&self, cx: &mut Context<Self>) {
        let ids: Vec<i64> = self.selected.iter().copied().collect();
        let (this, arr) = (cx.weak_entity(), self.arr.clone());
        shell::confirm(
            format!(
                "Delete {}?",
                format::count(ids.len(), "indexer", "indexers")
            ),
            "Prowlarr also removes them from the connected applications.",
            "Delete",
            move |_, cx| {
                Action::new(arr.delete_all::<Indexer>(&ids))
                    .done("Deleted")
                    .run(cx);
                this.update(cx, |this, cx| {
                    this.selected.clear();
                    this.redraw(cx);
                })
                .ok();
            },
            cx,
        );
    }

    fn edit_selected(&self, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let edit = cx.new(|cx| Edit::new(self, this, cx));
        shell::sheet(move |_, _| edit.clone().into_any_element(), cx);
    }
}

/// The filters as chips.
fn filters(this: &WeakEntity<Indexers>, cx: &mut App) -> AnyElement {
    let Some(page) = this.upgrade() else {
        return gpui::Empty.into_any_element();
    };
    let filter = page.read(cx).filter.clone();
    let chip = |name: &'static str, on: bool, change: Box<dyn Fn(&mut Filter)>| {
        let page = page.clone();
        Chip::new(name, name)
            .selected(on)
            .on_click(move |_, _, cx| page.update(cx, |page, cx| page.change(&*change, cx)))
    };
    let protocol = |name, value: DownloadProtocol| {
        let on = filter.protocol.as_ref() == Some(&value);
        chip(
            name,
            on,
            Box::new(move |filter| filter.protocol = (!on).then(|| value.clone())),
        )
    };
    let privacy = |name, value: IndexerPrivacy| {
        let on = filter.privacy.as_ref() == Some(&value);
        chip(
            name,
            on,
            Box::new(move |filter| filter.privacy = (!on).then(|| value.clone())),
        )
    };
    let state = |name, value: bool| {
        let on = filter.enabled == Some(value);
        chip(
            name,
            on,
            Box::new(move |filter| filter.enabled = (!on).then_some(value)),
        )
    };
    let sort = |name, value: Sort| {
        chip(
            name,
            filter.sort == value,
            Box::new(move |filter| filter.sort = value),
        )
    };
    let color = cx.scheme().on_surface_variant;
    let group = |title: &'static str, chips: Vec<Chip>| {
        col()
            .px(px(16.))
            .pb(px(8.))
            .child(div().title_small().text_color(color).child(title))
            .child(line().flex_wrap().gap(px(8.)).children(chips))
    };
    let body = col()
        .child(group(
            "Protocol",
            vec![
                protocol("Torrent", DownloadProtocol::Torrent),
                protocol("Usenet", DownloadProtocol::Usenet),
            ],
        ))
        .child(group(
            "Access",
            vec![
                privacy("Public", IndexerPrivacy::Public),
                privacy("Semi-private", IndexerPrivacy::SemiPrivate),
                privacy("Private", IndexerPrivacy::Private),
            ],
        ))
        .child(group("State", vec![state("On", true), state("Off", false)]))
        .child(group(
            "Sort by",
            vec![
                sort("Name", Sort::Name),
                sort("Priority", Sort::Priority),
                sort("Kind", Sort::Protocol),
            ],
        ));
    sheet_frame("Filter", body, cx)
}

fn row(
    page: WeakEntity<Indexers>,
    arr: Arr,
) -> impl Fn(&Indexer, &mut Window, &mut App) -> AnyElement {
    move |indexer, _, cx| {
        let Some(view) = page.upgrade() else {
            return gpui::Empty.into_any_element();
        };
        let (selecting, selected, paused) = {
            let view = view.read(cx);
            (
                !view.selected.is_empty(),
                view.selected.contains(&indexer.id),
                view.paused
                    .read(cx)
                    .value()
                    .and_then(|paused| paused.get(&indexer.id).cloned()),
            )
        };
        let scheme = cx.scheme();
        let id = indexer.id;
        let (hold, click, check) = (page.clone(), page.clone(), page.clone());
        let trailing = if selecting {
            mark(
                Checkbox::new("select", selected, indexer.name.clone()).on_change(
                    move |_, _, cx| {
                        check.update(cx, |page, cx| page.toggle(id, cx)).ok();
                    },
                ),
            )
            .into_any_element()
        } else {
            let (arr, indexer) = (arr.clone(), indexer.clone());
            let label = format!("{} is on", indexer.name);
            Switch::new("on", indexer.enable, label)
                .disabled(action::running(&switch_key(id), cx))
                .on_change(move |on: &bool, _, cx| {
                    let mut changed = indexer.clone();
                    changed.enable = *on;
                    Action::new(arr.save(&changed, true))
                        .key(switch_key(id))
                        .run(cx);
                })
                .into_any_element()
        };
        let kind = match indexer.protocol {
            DownloadProtocol::Usenet => "Usenet",
            _ => "Torrent",
        };
        let access = match indexer.privacy {
            IndexerPrivacy::Private => "Private",
            IndexerPrivacy::SemiPrivate => "Semi-private",
            _ => "Public",
        };
        let mut row = Row::new(("indexer", id as usize), indexer.name.clone())
            .line(format::joined([
                kind.to_owned(),
                access.to_owned(),
                format!("Priority {}", indexer.priority),
            ]))
            .trailing(trailing)
            .selected(selected);
        if let Some(paused) = &paused {
            let until = when(&paused.disabled_till);
            let text = match until.is_empty() {
                true => "Fails".to_owned(),
                false => format!("Paused, next try {until}"),
            };
            row = row.colored_line(text, scheme.error);
        }
        let shown = indexer.clone();
        let of = arr.clone();
        row.on_hold(move |_, _, cx| {
            hold.update(cx, |page, cx| page.toggle(id, cx)).ok();
        })
        .on_click(move |_, _, cx| match selecting {
            true => {
                click.update(cx, |page, cx| page.toggle(id, cx)).ok();
            }
            false => open_indexer(&of, &shown, paused.clone(), cx),
        })
        .into_any_element()
    }
}

fn switch_key(id: i64) -> String {
    format!("indexer switch {id}")
}

/// What one indexer can do, its test and its page.
fn open_indexer(arr: &Arr, indexer: &Indexer, paused: Option<IndexerStatus>, cx: &mut App) {
    let (arr, indexer) = (arr.clone(), indexer.clone());
    shell::sheet(
        move |_, cx| {
            let scheme = cx.scheme();
            let key = format!("indexer test {}", indexer.id);
            let testing = action::running(&key, cx);
            let abilities = [
                ("RSS", indexer.supports_rss),
                ("Search", indexer.supports_search),
                ("Redirect", indexer.supports_redirect),
                ("Pages", indexer.supports_pagination),
            ]
            .into_iter()
            .filter(|(_, can)| *can)
            .map(|(name, _)| {
                pill(
                    name,
                    scheme.secondary_container,
                    scheme.on_secondary_container,
                )
            })
            .collect::<Vec<_>>();
            let test = arr.test(&indexer, true);
            let site = indexer
                .indexer_urls
                .iter()
                .find(|url| url.starts_with("http"))
                .cloned();
            let mut rows: Vec<AnyElement> = Vec::new();
            if !indexer.description.is_empty() {
                rows.push(
                    div()
                        .px(px(16.))
                        .pb(px(8.))
                        .body_medium()
                        .text_color(scheme.on_surface_variant)
                        .child(said("about", indexer.description.clone()))
                        .into_any_element(),
                );
            }
            if !abilities.is_empty() {
                rows.push(
                    line()
                        .flex_wrap()
                        .gap(px(8.))
                        .px(px(16.))
                        .pb(px(8.))
                        .children(abilities)
                        .into_any_element(),
                );
            }
            if let Some(paused) = &paused {
                rows.push(
                    Row::new("paused", "Paused after failures")
                        .leading(Icon::Warning.sized(px(24.), scheme.error))
                        .line(format!(
                            "Last failure {}",
                            when(&paused.most_recent_failure)
                        ))
                        .into_any_element(),
                );
            }
            let (of, id) = (arr.clone(), indexer.id);
            rows.push(
                Row::new("edit", "Edit")
                    .icon(Icon::Edit, cx)
                    .on_click(move |_, _, cx| {
                        shell::close(cx);
                        super::open(&of, Page::Indexer(Open::Existing(id)), cx);
                    })
                    .into_any_element(),
            );
            rows.push(
                Row::new("test", "Test")
                    .leading(match testing {
                        true => spinner(px(24.), scheme.primary).into_any_element(),
                        false => Icon::Science.view(cx).into_any_element(),
                    })
                    .disabled(testing)
                    .on_click(move |_, _, cx| {
                        Action::new(test.clone())
                            .key(key.clone())
                            .done("It works")
                            .run(cx);
                    })
                    .into_any_element(),
            );
            if let Some(site) = site {
                rows.push(
                    Row::new("site", "Open the site")
                        .icon(Icon::OpenInNew, cx)
                        .line(site.clone())
                        .on_click(move |_, _, cx| {
                            cx.global::<Services>().platform.open_external(&site);
                        })
                        .into_any_element(),
                );
            }
            let (delete, name) = (arr.delete(&indexer), indexer.name.clone());
            rows.push(
                Row::new("delete", "Delete")
                    .icon(Icon::Delete, cx)
                    .on_click(move |_, _, cx| {
                        shell::close(cx);
                        let delete = delete.clone();
                        shell::confirm(
                            format!("Delete {name}?"),
                            "Prowlarr also removes it from the connected applications.",
                            "Delete",
                            move |_, cx| Action::new(delete.clone()).done("Deleted").run(cx),
                            cx,
                        );
                    })
                    .into_any_element(),
            );
            let name = indexer.name.clone();
            col()
                .min_h_0()
                .pb(px(8.))
                .child(
                    div()
                        .flex_none()
                        .px(px(16.))
                        .pb(px(8.))
                        .title_large()
                        .text_color(scheme.on_surface)
                        .child(said("name", name)),
                )
                .child(
                    col()
                        .id("indexer")
                        .min_h_0()
                        .overflow_y_scroll()
                        .children(rows),
                )
                .into_any_element()
        },
        cx,
    );
}

/// The sheet that changes several indexers. What it leaves alone stays as it is.
struct Edit {
    page: WeakEntity<Indexers>,
    arr: Arr,
    ids: Vec<i64>,
    profiles: Entity<Remote<List<AppProfile>>>,
    tags: Entity<Remote<List<Tag>>>,
    enable: Option<bool>,
    profile: Option<i64>,
    priority: Entity<TextField>,
    chosen: BTreeSet<i64>,
    apply: ApplyTags,
    _watch: [Subscription; 2],
}

impl Edit {
    fn new(page: &Indexers, this: WeakEntity<Indexers>, cx: &mut Context<Self>) -> Self {
        let (profiles, tags) = (page.profiles.clone(), page.tags.clone());
        Self {
            page: this,
            arr: page.arr.clone(),
            ids: page.selected.iter().copied().collect(),
            _watch: [
                cx.observe(&profiles, |_, _, cx| cx.notify()),
                cx.observe(&tags, |_, _, cx| cx.notify()),
            ],
            profiles,
            tags,
            enable: None,
            profile: None,
            priority: cx.new(|cx| {
                TextField::new("Priority", cx)
                    .keyboard(Keyboard::Number)
                    .support("1 to 50. Empty changes nothing.")
            }),
            chosen: BTreeSet::new(),
            apply: ApplyTags::Add,
        }
    }
}

impl Edit {
    fn set(
        change: impl Fn(&mut Self) + 'static,
        cx: &Context<Self>,
    ) -> impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, _, _, cx| {
            change(this);
            cx.notify();
        })
    }

    /// The new priority, `None` to leave it, or what is wrong with it.
    fn priority(&self, cx: &App) -> Result<Option<i64>, &'static str> {
        match self.priority.read(cx).trimmed() {
            "" => Ok(None),
            text => match text.parse() {
                Ok(priority @ 1..=50) => Ok(Some(priority)),
                _ => Err("Enter a number from 1 to 50"),
            },
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let priority = match self.priority(cx) {
            Ok(priority) => priority,
            Err(problem) => {
                return self
                    .priority
                    .update(cx, |field, cx| field.set_error(Some(problem), cx));
            }
        };
        let with_tags = !self.chosen.is_empty() || self.apply == ApplyTags::Replace;
        let edit = BulkEdit {
            ids: self.ids.clone(),
            enable: self.enable,
            app_profile_id: self.profile,
            priority,
            tags: with_tags.then(|| self.chosen.iter().copied().collect()),
            apply_tags: with_tags.then(|| self.apply.clone()),
            ..BulkEdit::default()
        };
        shell::close(cx);
        Action::new(self.arr.edit_all::<Indexer>(&edit))
            .done("Saved")
            .run(cx);
        self.page
            .update(cx, |page, cx| {
                page.selected.clear();
                page.redraw(cx);
            })
            .ok();
    }
}

impl Render for Edit {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let color = cx.scheme().on_surface_variant;
        let title = |text: &'static str| {
            div()
                .px(px(16.))
                .pt(px(8.))
                .title_small()
                .text_color(color)
                .child(text)
        };
        let chips = || line().flex_wrap().gap(px(8.)).px(px(16.));
        let states =
            [("Keep", None), ("On", Some(true)), ("Off", Some(false))].map(|(name, value)| {
                Chip::new(name, name)
                    .selected(self.enable == value)
                    .on_click(Self::set(move |this| this.enable = value, cx))
            });
        let profiles = self.profiles.read(cx).value().cloned();
        let choices = std::iter::once((None, "Keep".to_owned())).chain(
            profiles
                .iter()
                .flat_map(|all| all.iter())
                .map(|profile| (Some(profile.id), profile.name.clone())),
        );
        let profiles: Vec<Row> = choices
            .map(|(id, name)| {
                Row::new(("profile", id.unwrap_or(0) as usize), name)
                    .leading(Radio(self.profile == id))
                    .on_click(Self::set(move |this| this.profile = id, cx))
            })
            .collect();
        let tags = self.tags.read(cx).value().cloned();
        let tags: Vec<Chip> = tags
            .iter()
            .flat_map(|all| all.iter())
            .map(|tag| {
                let id = tag.id;
                Chip::new(("tag", id as usize), tag.label.clone())
                    .selected(self.chosen.contains(&id))
                    .on_click(Self::set(
                        move |this| {
                            if !this.chosen.remove(&id) {
                                this.chosen.insert(id);
                            }
                        },
                        cx,
                    ))
            })
            .collect();
        let apply = [
            ("Add", ApplyTags::Add),
            ("Remove", ApplyTags::Remove),
            ("Replace", ApplyTags::Replace),
        ]
        .map(|(name, apply)| {
            Chip::new(name, name)
                .selected(self.apply == apply)
                .on_click(Self::set(move |this| this.apply = apply.clone(), cx))
        });
        let has_tags = !tags.is_empty();
        let body = col()
            .min_h_0()
            .child(
                col()
                    .id("edit")
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(title("State"))
                    .child(chips().children(states))
                    .child(title("Sync profile"))
                    .children(profiles)
                    .child(div().px(px(16.)).py(px(8.)).child(self.priority.clone()))
                    .when(has_tags, |this| {
                        this.child(title("Tags"))
                            .child(chips().children(apply))
                            .child(chips().children(tags))
                    }),
            )
            .child(
                line()
                    .flex_none()
                    .justify_end()
                    .px(px(16.))
                    .pt(px(8.))
                    .child(
                        Button::filled("save", "Save")
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    ),
            );
        let count = format::count(self.ids.len(), "indexer", "indexers");
        col()
            .min_h_0()
            .child(
                div()
                    .px(px(16.))
                    .body_medium()
                    .text_color(color)
                    .child(count),
            )
            .child(sheet_frame("Edit", body, cx))
    }
}

impl shell::Page for Indexers {
    fn back(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.selected.is_empty() {
            self.selected.clear();
            self.redraw(cx);
            return true;
        }
        if self.search.take().is_some() {
            self.change(|filter| filter.text.clear(), cx);
            return true;
        }
        false
    }

    fn holds_back(&self, _: &App) -> bool {
        !self.selected.is_empty() || self.search.is_some()
    }
}

impl Render for Indexers {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = match (self.selected.len(), &self.search) {
            (0, Some(field)) => Scaffold::new("Search").title_view(field.clone()),
            (0, None) => Scaffold::new("Indexers"),
            (count, _) => Scaffold::new(format!("{count} selected")).closes(),
        };
        let page = if self.selected.is_empty() {
            let testing = action::running("test-all-indexers", cx);
            let (this, arr) = (cx.weak_entity(), self.arr.clone());
            page.actions(self.search.is_none().then(|| {
                IconButton::new("search", Icon::Search, "Search")
                    .on_click(cx.listener(|this, _, _, cx| this.open_search(cx)))
                    .into_any_element()
            }))
            .action(
                IconButton::new("filter", Icon::FilterList, "Filter")
                    .selected(self.filter.active())
                    .on_click(cx.listener(|this, _, _, cx| this.open_filters(cx))),
            )
            .actions(self.search.is_none().then(|| {
                IconButton::new("add", Icon::Add, "Add indexer")
                    .on_click(cx.listener(|this, _, _, cx| {
                        super::open(&this.arr, Page::Indexer(Open::Choose), cx);
                    }))
                    .into_any_element()
            }))
            .action(IconButton::new("more", Icon::MoreVert, "More").on_click(
                move |event: &gpui::ClickEvent, _, cx| {
                    let (test, sync) = (this.clone(), arr.clone());
                    let items = vec![
                        MenuItem::new("Test all", move |_, cx| {
                            test.update(cx, |this, cx| this.test_all(cx)).ok();
                        })
                        .icon(Icon::Science)
                        .disabled(testing),
                        MenuItem::new("Applications", move |_, cx| {
                            super::open(&sync, Page::Sync, cx);
                        })
                        .icon(Icon::Sync),
                    ];
                    shell::menu(event.position(), items, cx);
                },
            ))
        } else {
            page.action(
                IconButton::new("all", Icon::SelectAll, "Select all").on_click(cx.listener(
                    |this, _, _, cx| {
                        let ids: BTreeSet<i64> = this
                            .list
                            .read(cx)
                            .visible()
                            .iter()
                            .map(|indexer| indexer.id)
                            .collect();
                        this.selected = ids;
                        this.redraw(cx);
                    },
                )),
            )
            .action(
                IconButton::new("edit", Icon::Edit, "Edit")
                    .on_click(cx.listener(|this, _, _, cx| this.edit_selected(cx))),
            )
            .action(
                IconButton::new("delete", Icon::Delete, "Delete")
                    .on_click(cx.listener(|this, _, _, cx| this.delete_selected(cx))),
            )
        };
        page.body(self.list.clone())
    }
}
