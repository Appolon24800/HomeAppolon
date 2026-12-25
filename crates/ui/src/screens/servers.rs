//! The list of servers.

use std::collections::HashMap;

use gpui::prelude::*;
use gpui::{App, Context, Role, ScrollHandle, Subscription, Task, Window, div, px};
use model::{Error, Event, Get, Policy, Server, ServerId};

use crate::hub::EventHub;
use crate::kit::{Button, Icon, IconButton, Row, Scaffold, col, empty, form, line};
use crate::route::Route;
use crate::shell::{self, MenuItem, Page};
use crate::theme::{ActiveTheme as _, healthy};
use crate::{Services, action};

#[derive(Clone, PartialEq)]
enum Health {
    Asking,
    Fine(String),
    Bad(Error),
}

pub struct Servers {
    /// By id and revision, so an answer from before an edit counts for nothing.
    health: HashMap<(ServerId, u64), (Health, Option<Task<()>>)>,
    scroll: ScrollHandle,
    _watch: [Subscription; 2],
}

pub(crate) fn status_path(app: model::AppType) -> &'static str {
    use model::AppType::*;
    match app {
        Radarr | Sonarr => "api/v3/system/status",
        Lidarr | Prowlarr => "api/v1/system/status",
        Bazarr => "api/system/status",
    }
}

impl Servers {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let hub = EventHub::entity(cx);
        let mut this = Self {
            health: HashMap::new(),
            scroll: ScrollHandle::new(),
            _watch: [
                cx.observe(&hub, |this: &mut Self, _, cx| {
                    this.ask(false, cx);
                    cx.notify();
                }),
                cx.subscribe(&hub, |this: &mut Self, _, event, cx| {
                    if matches!(event, Event::Connectivity { online: true }) {
                        this.ask(true, cx);
                    }
                }),
            ],
        };
        this.ask(true, cx);
        this
    }

    fn ask(&mut self, again: bool, cx: &mut Context<Self>) {
        let servers: Vec<Server> = EventHub::entity(cx).read(cx).servers().cloned().collect();
        self.health.retain(|(id, revision), _| {
            servers
                .iter()
                .any(|server| server.id == *id && server.revision == *revision)
        });
        for server in servers {
            let key = (server.id.clone(), server.revision);
            if !again && self.health.contains_key(&key) {
                continue;
            }
            let client = cx.global::<Services>().client.clone();
            let get = Get::<serde_json::Value>::new(&server.id, status_path(server.app));
            let place = key.clone();
            let task = cx.spawn(async move |this, cx| {
                let answer = client.load(&get, Policy::Refresh).await;
                let health = match answer {
                    Ok(loaded) => match loaded.stale {
                        Some(error) => Health::Bad(error),
                        None => {
                            let body = &loaded.value;
                            let version = body["version"]
                                .as_str()
                                .or_else(|| body["data"]["bazarr_version"].as_str())
                                .unwrap_or_default();
                            Health::Fine(version.to_owned())
                        }
                    },
                    Err(error) => Health::Bad(error),
                };
                this.update(cx, |this, cx| {
                    this.health.insert(place, (health, None));
                    cx.notify();
                })
                .ok();
            });
            self.health.insert(key, (Health::Asking, Some(task)));
        }
        cx.notify();
    }

    fn reorder(from: usize, to: usize, cx: &mut App) {
        let client = cx.global::<Services>().client.clone();
        let mut ids: Vec<_> = client
            .servers()
            .into_iter()
            .map(|server| server.id)
            .collect();
        if from >= ids.len() || to >= ids.len() {
            return;
        }
        let id = ids.remove(from);
        ids.insert(to, id);
        action::run(
            "reorder servers",
            async move { client.reorder_servers(ids).await },
            |answer, cx| {
                if let Err(error) = answer {
                    shell::toast(error.to_string(), cx);
                }
            },
            cx,
        );
    }
}

/// Asks, then removes a server with what is stored of it.
pub(crate) fn delete(server: &Server, then: impl Fn(&mut App) + 'static, cx: &mut App) {
    let id = server.id.clone();
    let then = std::rc::Rc::new(then);
    shell::confirm(
        "Delete this server?",
        format!("{} is removed from this device only.", server.name),
        "Delete",
        move |_, cx| {
            let client = cx.global::<Services>().client.clone();
            let (id, then) = (id.clone(), then.clone());
            action::run(
                format!("delete server {}", id.0),
                async move { client.delete_server(&id).await },
                move |answer, cx| match answer {
                    Ok(()) => then(cx),
                    Err(error) => shell::toast(error.to_string(), cx),
                },
                cx,
            );
        },
        cx,
    );
}

fn add(cx: &mut App) {
    shell::open(
        Route::ServerEdit {
            id: None,
            app: None,
            url: String::new(),
        },
        cx,
    );
}

impl Page for Servers {}

impl Render for Servers {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scheme = cx.scheme();
        let hub = EventHub::entity(cx);
        let servers: Vec<Server> = hub.read(cx).servers().cloned().collect();
        let waiting = cx.global::<Services>().client.queue().len();
        let count = servers.len();
        let page = Scaffold::new("Servers")
            .action(IconButton::new("add", Icon::Add, "Add server").on_click(|_, _, cx| add(cx)))
            .action(
                IconButton::new("search", Icon::Search, "Search all servers").on_click(
                    |_, _, cx| {
                        shell::open(
                            Route::Search {
                                query: String::new(),
                            },
                            cx,
                        );
                    },
                ),
            )
            .action(
                IconButton::new("more", Icon::MoreVert, "More")
                    .badge(waiting)
                    .on_click(|event, _, cx| {
                        let go = |label: &'static str, icon: Icon, route: Route| {
                            MenuItem::new(label, move |_, cx| shell::open(route.clone(), cx))
                                .icon(icon)
                        };
                        shell::menu(
                            event.position(),
                            vec![
                                go("Pending changes", Icon::CloudUpload, Route::Pending),
                                go("Proxy", Icon::VpnLock, Route::Proxy),
                                go("Notifications", Icon::Notifications, Route::Notifications),
                            ],
                            cx,
                        );
                    }),
            );
        if servers.is_empty() {
            return page
                .body(empty(Icon::Dns, "No servers", cx).child(
                    Button::filled("add-first", "Add server").on_click(|_, _, cx| add(cx)),
                ));
        }
        let rows = servers.into_iter().enumerate().map(|(place, server)| {
            let health = self
                .health
                .get(&(server.id.clone(), server.revision))
                .map(|(health, _)| health.clone())
                .unwrap_or(Health::Asking);
            let (color, says) = match &health {
                Health::Asking => (scheme.on_surface_variant, "Checking".to_owned()),
                Health::Fine(version) => (healthy(), version.clone()),
                Health::Bad(error) => (scheme.error, error.to_string()),
            };
            let dot = div()
                .id("health")
                .role(Role::Image)
                .aria_label(says.clone())
                .flex_none()
                .mx(px(7.))
                .size(px(10.))
                .rounded_full()
                .bg(color);
            let id = server.id.clone();
            let menu = {
                let server = server.clone();
                move |event: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
                    let (edit, gone) = (server.id.clone(), server.clone());
                    shell::menu(
                        event.position(),
                        vec![
                            MenuItem::new("Edit", move |_, cx| {
                                shell::open(
                                    Route::ServerEdit {
                                        id: Some(edit.clone()),
                                        app: None,
                                        url: String::new(),
                                    },
                                    cx,
                                );
                            })
                            .icon(Icon::Edit),
                            MenuItem::new("Move up", move |_, cx| {
                                Self::reorder(place, place.saturating_sub(1), cx);
                            })
                            .icon(Icon::ArrowUpward)
                            .disabled(place == 0),
                            MenuItem::new("Move down", move |_, cx| {
                                Self::reorder(place, place + 1, cx);
                            })
                            .icon(Icon::ArrowDownward)
                            .disabled(place + 1 >= count),
                            MenuItem::new("Delete", move |_, cx| delete(&gone, |_| {}, cx))
                                .icon(Icon::Delete)
                                .danger(),
                        ],
                        cx,
                    );
                }
            };
            Row::new(("server", place), server.name.clone())
                .strong()
                .line(crate::format::joined([
                    server.app.name().to_owned(),
                    server.base_url.clone(),
                ]))
                .when_some(
                    match &health {
                        Health::Bad(error) => Some(error.to_string()),
                        _ => None,
                    },
                    |row, error| row.colored_line(error, scheme.error),
                )
                .leading(dot)
                .trailing(
                    line().child(
                        IconButton::new(
                            "more",
                            Icon::MoreVert,
                            format!("Options of {}", server.name),
                        )
                        .on_click(menu.clone()),
                    ),
                )
                .on_hold(menu)
                .on_click(move |_, _, cx| shell::open_server(id.clone(), cx))
        });
        let list = col().children(rows).into_any_element();
        page.body(form("servers", &self.scroll, [list]))
    }
}
