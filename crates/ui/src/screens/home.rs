//! The dashboard: Homer's services as one list, with the pinned ones first.

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, ObjectFit, Role, SharedString, Subscription,
    Window, div, img, px,
};
use model::{Account, Banner, Dashboard, Error, Event, Service, Settings, ThemeSource};

use crate::hub::EventHub;
use crate::kit::image::{fetch, monogram};
use crate::kit::{
    Button, FieldEvent, Icon, IconButton, Keyboard, Logo, Row, Scaffold, Section, SectionList,
    Sections, TextField, Type as _, col, empty, failed, line, pull, skeleton_rows, stale_line,
};
use crate::route::Route;
use crate::shell::{self, MenuItem, Page};
use crate::theme::ActiveTheme as _;
use crate::{Services, action, format, link};

/// A service with what a search looks through.
struct Entry {
    service: Service,
    haystack: String,
}

/// What the list shows: the lines before it, then one group after the other.
#[derive(Default)]
struct Shown {
    banner: Option<Banner>,
    offline: bool,
    groups: Vec<(SharedString, Vec<Rc<Entry>>)>,
}

pub struct Home {
    groups: Vec<(SharedString, Vec<Rc<Entry>>)>,
    loaded: bool,
    offline: bool,
    error: Option<Error>,
    refreshing: bool,
    favorites: HashSet<String>,
    shown: Rc<Shown>,
    list: Sections,
    search: Option<(Entity<TextField>, Subscription)>,
    _watch: Subscription,
}

impl Home {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let client = cx.global::<Services>().client.clone();
        let watch = cx.subscribe(
            &EventHub::entity(cx),
            |this: &mut Self, _, event, cx| match event {
                Event::Dashboard => this.read(cx),
                Event::Connectivity { online: true } if this.offline || this.error.is_some() => {
                    this.load(cx);
                }
                Event::Account => cx.notify(),
                _ => {}
            },
        );
        let mut this = Self {
            groups: Vec::new(),
            loaded: false,
            offline: false,
            error: None,
            refreshing: false,
            favorites: HashSet::new(),
            shown: Rc::default(),
            list: Sections::default(),
            search: None,
            _watch: watch,
        };
        if client.dashboard().is_some() {
            this.read(cx);
        }
        this.load(cx);
        this
    }

    /// Takes over what the engine has.
    fn read(&mut self, cx: &mut Context<Self>) {
        let client = cx.global::<Services>().client.clone();
        if let Some(board) = client.dashboard() {
            self.set_board(&board);
        }
        self.arrange(cx);
    }

    fn set_board(&mut self, board: &Arc<Dashboard>) {
        self.loaded = true;
        self.offline = board.offline;
        self.error = None;
        self.groups = board
            .groups
            .iter()
            .map(|group| {
                let services = group.services.iter().map(|service| {
                    let parts = [
                        Some(&service.name),
                        service.subtitle.as_ref(),
                        service.keywords.as_ref(),
                    ];
                    let haystack: Vec<_> = parts.into_iter().flatten().cloned().collect();
                    Rc::new(Entry {
                        service: service.clone(),
                        haystack: format::folded(&haystack.join(" ")),
                    })
                });
                (group.name.clone().into(), services.collect())
            })
            .collect();
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let client = cx.global::<Services>().client.clone();
        let this = cx.weak_entity();
        action::run(
            "dashboard",
            async move { client.refresh_dashboard().await },
            move |answer, cx| {
                this.update(cx, |this, cx| {
                    this.refreshing = false;
                    match answer {
                        Ok(board) => this.set_board(&board),
                        Err(_) if this.loaded => this.offline = true,
                        Err(error) => this.error = Some(error),
                    }
                    this.arrange(cx);
                })
                .ok();
            },
            cx,
        );
    }

    /// Filters by the search. A few dozen services take no time worth leaving this thread for.
    fn arrange(&mut self, cx: &mut Context<Self>) {
        let client = cx.global::<Services>().client.clone();
        self.favorites = client.favorites().into_iter().collect();
        let query = self
            .search
            .as_ref()
            .map(|(field, _)| format::folded(field.read(cx).text()))
            .unwrap_or_default();
        let words: Vec<&str> = query.split_whitespace().collect();
        let matches = |entry: &Rc<Entry>| words.iter().all(|word| entry.haystack.contains(word));
        let mut seen = HashSet::new();
        let pinned: Vec<_> = self
            .groups
            .iter()
            .flat_map(|(_, services)| services)
            .filter(|entry| {
                self.favorites.contains(&entry.service.id)
                    && matches(entry)
                    && seen.insert(entry.service.id.clone())
            })
            .cloned()
            .collect();
        let mut groups = Vec::with_capacity(self.groups.len() + 1);
        if !pinned.is_empty() {
            groups.push(("Favorites".into(), pinned));
        }
        groups.extend(self.groups.iter().filter_map(|(name, services)| {
            let found: Vec<_> = services
                .iter()
                .filter(|entry| matches(entry))
                .cloned()
                .collect();
            (!found.is_empty()).then(|| (name.clone(), found))
        }));
        let searching = self.search.is_some();
        let shown = Shown {
            banner: client.banner().filter(|_| !searching),
            offline: self.offline && !searching,
            groups,
        };
        let above = usize::from(shown.banner.is_some()) + usize::from(shown.offline);
        let was_at_top = (self.list.at_top())();
        let sections = std::iter::once(Section::new("", above)).chain(
            shown
                .groups
                .iter()
                .map(|(name, services)| Section::new(name.clone(), services.len())),
        );
        self.list.set(sections.collect());
        if was_at_top || searching {
            // A banner that arrives late must not hide above the first group.
            self.list.scroll_to_top();
        }
        self.shown = Rc::new(shown);
        cx.notify();
    }

    fn open_search(&mut self, cx: &mut Context<Self>) {
        let field = cx.new(|cx| {
            TextField::new("", cx)
                .placeholder("Search services")
                .keyboard(Keyboard::Search)
                .bare()
                .autofocus()
        });
        let watch = cx.subscribe(&field, |this, _, event, cx| match event {
            FieldEvent::Changed => this.arrange(cx),
            FieldEvent::Submit => {
                // The confirm key opens the only match.
                if let [(_, services)] = &this.shown.groups[..]
                    && let [entry] = &services[..]
                {
                    let service = entry.service.clone();
                    link::open_service(service.url, service.name, cx);
                }
            }
        });
        self.search = Some((field, watch));
        cx.notify();
    }

    fn menu(&mut self, event: &ClickEvent, _: &mut Window, cx: &mut Context<Self>) {
        let client = cx.global::<Services>().client.clone();
        let homer = client.settings().theme == ThemeSource::Homer;
        let mut items = vec![
            MenuItem::new("Manage servers", |_, cx| shell::open(Route::Servers, cx)),
            MenuItem::new(
                if homer {
                    "Use phone theme"
                } else {
                    "Use Homer theme"
                },
                move |_, cx| {
                    let settings = Settings {
                        theme: match homer {
                            true => ThemeSource::System,
                            false => ThemeSource::Homer,
                        },
                        ..cx.global::<Services>().client.settings()
                    };
                    super::settings::save(settings, cx);
                },
            ),
            MenuItem::new("Settings", |_, cx| shell::open(Route::Settings, cx)),
        ];
        for page in client.dashboard().iter().flat_map(|board| &board.links) {
            let (url, name) = (page.url.clone(), page.name.clone());
            items.push(MenuItem::new(page.name.clone(), move |_, cx| {
                link::open_web(url.clone(), name.clone(), cx);
            }));
        }
        shell::menu(event.position(), items, cx);
    }

    fn account(cx: &App) -> Option<Account> {
        cx.global::<Services>()
            .client
            .accounts()
            .into_iter()
            .find(|account| account.active)
    }
}

pub(crate) fn account_label(account: &Account) -> String {
    account
        .display_name
        .clone()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| account.username.clone())
}

/// The picture of an account in a circle, or its initials until there is one.
pub(crate) fn avatar(
    account: Option<&Account>,
    side: f32,
    colored_bar: bool,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let url = account.and_then(|account| account.picture.clone().map(SharedString::from));
    if let Some(picture) = fetch(None, url.as_ref(), px(side), window, cx) {
        return img(picture)
            .flex_none()
            .size(px(side))
            .rounded_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element();
    }
    let scheme = cx.scheme();
    let initials: String = account
        .map(account_label)
        .unwrap_or_default()
        .split_whitespace()
        .take(2)
        .map(monogram)
        .collect();
    let (back, text) = match colored_bar {
        true => (scheme.on_bar.opacity(0.18), scheme.on_bar),
        false => (scheme.primary, scheme.on_primary),
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(side))
        .rounded_full()
        .bg(back)
        .text_color(text)
        // The circle keeps its size, so its letters ignore the font scale.
        .text_size(px(side * 0.42))
        .line_height(px(side))
        .font_weight(gpui::FontWeight::MEDIUM)
        .map(|this| match initials.is_empty() {
            true => this.child(Icon::Person.sized(px(side * 0.55), text)),
            false => this.child(initials),
        })
        .into_any_element()
}

impl Page for Home {
    fn back(&mut self, cx: &mut Context<Self>) -> bool {
        if self.search.take().is_none() {
            return false;
        }
        self.arrange(cx);
        true
    }

    fn holds_back(&self, _: &App) -> bool {
        self.search.is_some()
    }
}

fn service_row(entry: &Entry, pinned: bool, group: usize, place: usize, cx: &App) -> AnyElement {
    let service = &entry.service;
    let opens = !service.url.trim().is_empty();
    let row = Row::new(("service", group * 10_000 + place), service.name.clone())
        .line(service.subtitle.clone().unwrap_or_default())
        .leading(Logo {
            url: service.logo.clone().map(Into::into),
            title: service.name.clone().into(),
            side: px(40.),
        });
    if !opens {
        return row.into_any_element();
    }
    let (url, name, id) = (
        service.url.clone(),
        service.name.clone(),
        service.id.clone(),
    );
    row.on_click(move |_, _, cx| link::open_service(url.clone(), name.clone(), cx))
        .trailing(
            IconButton::new(
                "pin",
                if pinned {
                    Icon::Star
                } else {
                    Icon::StarOutline
                },
                match pinned {
                    true => format!("Unpin {}", service.name),
                    false => format!("Pin {}", service.name),
                },
            )
            .selected(pinned)
            .color(match pinned {
                true => cx.scheme().primary,
                false => cx.scheme().on_surface_variant,
            })
            .on_click(move |_, _, cx| {
                let client = cx.global::<Services>().client.clone();
                let id = id.clone();
                crate::haptic(model::Haptic::Tick, cx);
                action::run(
                    format!("pin {id}"),
                    async move { client.toggle_favorite(&id).await },
                    |answer, cx| {
                        if let Err(error) = answer {
                            shell::toast(error.to_string(), cx);
                        }
                    },
                    cx,
                );
            }),
        )
        .into_any_element()
}

fn banner_view(banner: &Banner, cx: &App) -> AnyElement {
    let scheme = cx.scheme();
    div()
        .px(px(12.))
        .pt(px(10.))
        .child(
            line()
                .id("banner")
                .role(Role::Status)
                .aria_label(format::joined([
                    banner.title.clone().unwrap_or_default(),
                    banner.content.clone().unwrap_or_default(),
                ]))
                .gap(px(12.))
                .p(px(12.))
                .rounded(px(12.))
                .bg(scheme.container_high)
                .child(Icon::Info.sized(px(24.), scheme.primary))
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .when_some(banner.title.clone(), |this, title| {
                            this.child(
                                div()
                                    .title_small()
                                    .text_color(scheme.on_surface)
                                    .child(title),
                            )
                        })
                        .when_some(banner.content.clone(), |this, content| {
                            this.child(
                                div()
                                    .body_medium()
                                    .text_color(scheme.on_surface_variant)
                                    .child(content),
                            )
                        }),
                ),
        )
        .into_any_element()
}

impl Render for Home {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scheme = cx.scheme();
        let searching = self.search.is_some();
        let page = match &self.search {
            Some((field, _)) => Scaffold::new("Search").title_view(field.clone()),
            None => {
                let account = Self::account(cx);
                let colored = scheme.bar != scheme.surface;
                let avatar = avatar(account.as_ref(), 32., colored, window, cx);
                Scaffold::new(crate::APP_NAME)
                    .root()
                    .colored()
                    .action(
                        IconButton::new("search", Icon::Search, "Search")
                            .color(scheme.on_bar)
                            .on_click(cx.listener(|this, _, _, cx| this.open_search(cx))),
                    )
                    .action(
                        div()
                            .id("account")
                            .role(Role::Button)
                            .aria_label("Accounts")
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .size(px(48.))
                            .cursor_pointer()
                            .on_click(|_, _, cx| super::login::open_accounts(cx))
                            .child(avatar),
                    )
                    .action(
                        IconButton::new("more", Icon::MoreVert, "More")
                            .color(scheme.on_bar)
                            .on_click(cx.listener(Self::menu)),
                    )
            }
        };
        let body = if !self.loaded {
            match &self.error {
                Some(error) => failed(
                    error,
                    cx.listener(|this, _, _, cx| {
                        this.error = None;
                        this.load(cx);
                        cx.notify();
                    }),
                    cx,
                )
                .into_any_element(),
                None => skeleton_rows(Some((px(40.), px(40.))), cx).into_any_element(),
            }
        } else if self.shown.groups.is_empty() {
            match searching {
                true => {
                    let query = self
                        .search
                        .as_ref()
                        .map(|(field, _)| field.read(cx).trimmed().to_owned())
                        .unwrap_or_default();
                    empty(Icon::Search, "No match", cx)
                        .child(Button::tonal("servers", "Search all servers").on_click(
                            move |_, _, cx| {
                                shell::open(
                                    Route::Search {
                                        query: query.clone(),
                                    },
                                    cx,
                                );
                            },
                        ))
                        .into_any_element()
                }
                false => empty(Icon::Inbox, "No services", cx).into_any_element(),
            }
        } else {
            let (shown, favorites) = (self.shown.clone(), Rc::new(self.favorites.clone()));
            let list = SectionList::new(&self.list, move |section, row, _, cx| {
                let Some(group) = section.checked_sub(1) else {
                    return match (&shown.banner, row) {
                        (Some(banner), 0) => banner_view(banner, cx),
                        _ => stale_line("Offline", cx).into_any_element(),
                    };
                };
                match shown
                    .groups
                    .get(group)
                    .and_then(|(_, group)| group.get(row))
                {
                    Some(entry) => {
                        let pinned = favorites.contains(&entry.service.id);
                        service_row(entry, pinned, section, row, cx)
                    }
                    None => div().into_any_element(),
                }
            });
            let this = cx.weak_entity();
            pull::refreshable(
                "dashboard",
                self.refreshing,
                self.list.at_top(),
                move |_, cx| {
                    this.update(cx, |this, cx| {
                        this.refreshing = true;
                        this.load(cx);
                        cx.notify();
                    })
                    .ok();
                },
                div()
                    .size_full()
                    .flex()
                    .justify_center()
                    .child(div().size_full().max_w(px(840.)).child(list)),
            )
            .into_any_element()
        };
        page.body(body)
    }
}
