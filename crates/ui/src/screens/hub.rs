//! The first page of a server, and the row of servers below every page of one.

use gpui::prelude::*;
use gpui::{App, ClickEvent, Context, Role, ScrollHandle, Subscription, Window, div, px};
use model::{AppType, Server, ServerId};

use crate::hub::EventHub;
use crate::kit::{
    Chip, Icon, IconButton, Scaffold, Type as _, col, content_width, empty, line, ripple,
};
use crate::route::Route;
use crate::shell::{self, Page};
use crate::theme::{ActiveTheme as _, healthy};
use crate::{arr, bazarr, prowlarr};

pub struct Hub {
    server: ServerId,
    scroll: ScrollHandle,
    _watch: Subscription,
}

impl Hub {
    pub fn new(server: ServerId, cx: &mut Context<Self>) -> Self {
        Self {
            server,
            scroll: ScrollHandle::new(),
            _watch: cx.observe(&EventHub::entity(cx), |_, _, cx| cx.notify()),
        }
    }
}

/// What a server offers, as an icon, a name and where it leads.
pub(crate) fn entries(server: &Server) -> Vec<(Icon, &'static str, Route)> {
    let id = &server.id;
    match server.app {
        AppType::Prowlarr => prowlarr::entries()
            .into_iter()
            .map(|(icon, title, page)| {
                (
                    icon,
                    title,
                    Route::Prowlarr {
                        server: id.clone(),
                        page,
                    },
                )
            })
            .collect(),
        AppType::Bazarr => bazarr::entries()
            .into_iter()
            .map(|(icon, title, page)| {
                (
                    icon,
                    title,
                    Route::Bazarr {
                        server: id.clone(),
                        page,
                    },
                )
            })
            .collect(),
        app => arr::entries(app)
            .into_iter()
            .map(|(icon, title, page)| {
                (
                    icon,
                    title,
                    Route::Arr {
                        server: id.clone(),
                        page,
                    },
                )
            })
            .collect(),
    }
}

/// Where the gear leads.
fn settings_route(server: &Server) -> Option<Route> {
    let id = server.id.clone();
    match server.app {
        AppType::Bazarr => bazarr::settings().map(|page| Route::Bazarr { server: id, page }),
        _ => Some(Route::Arr {
            server: id,
            page: arr::Page::Settings,
        }),
    }
}

impl Page for Hub {}

impl Render for Hub {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scheme = cx.scheme();
        let Some(server) = EventHub::entity(cx).read(cx).server(&self.server).cloned() else {
            return Scaffold::new("Server").body(empty(Icon::Dns, "This server was removed", cx));
        };
        let width = (content_width(window) - px(32.)).as_f32();
        // Two columns fit the narrowest phone, unless its text is large.
        let least = if cx.theme().font_scale > 1.3 { 1. } else { 2. };
        let columns = ((width + 12.) / 162.).floor().clamp(least, 6.);
        let side = px((width - 12. * (columns - 1.)) / columns);
        let cards = entries(&server).into_iter().map(|(icon, title, route)| {
            col()
                .id(title)
                .role(Role::Button)
                .aria_label(title)
                .relative()
                .flex_none()
                .justify_between()
                .w(side)
                .min_h(px(104.))
                .p(px(16.))
                .rounded(px(12.))
                .bg(scheme.container_high)
                .cursor_pointer()
                .focusable()
                .tab_stop(true)
                .on_click(move |_, _, cx| shell::open(route.clone(), cx))
                .child(icon.sized(px(24.), scheme.primary))
                .child(
                    div()
                        .title_medium()
                        .text_color(scheme.on_surface)
                        .child(title),
                )
                .child(ripple(scheme.on_surface, Some(px(12.))))
        });
        let app = server.app.name();
        Scaffold::new(server.name.clone())
            .subtitle(if server.name == app { "" } else { app })
            .body(
                div()
                    .id("hub")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(
                        line()
                            .flex_wrap()
                            .items_start()
                            .p(px(16.))
                            .gap(px(12.))
                            .children(cards),
                    ),
            )
    }
}

/// The row of servers of a page that moves with it.
pub(crate) struct ServerBar(pub ServerId);

impl Render for ServerBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        server_bar(Some(self.0.clone()), window, cx)
    }
}

/// The dashboard, the servers and the settings of the one on screen, in one row.
pub(crate) fn server_bar(
    current: Option<ServerId>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let scheme = cx.scheme();
    let hub = EventHub::entity(cx);
    let online = hub.read(cx).online();
    let servers: Vec<(Server, bool)> = {
        let hub = hub.read(cx);
        hub.servers()
            .map(|server| (server.clone(), hub.answers(&server.id)))
            .collect()
    };
    let scroll = window.use_keyed_state("servers-scroll", cx, |_, _| (ScrollHandle::new(), None));
    let (handle, shown) = scroll.read(cx).clone();
    if shown != current {
        // The chip of the server on screen is always in view.
        if let Some(place) = servers
            .iter()
            .position(|(server, _)| Some(&server.id) == current.as_ref())
        {
            handle.scroll_to_item(place);
        }
        let now = current.clone();
        scroll.update(cx, |scroll, _| scroll.1 = now);
    }
    let settings = servers
        .iter()
        .find(|(server, _)| Some(&server.id) == current.as_ref())
        .and_then(|(server, _)| settings_route(server))
        .unwrap_or(Route::Servers);
    let insets = crate::insets(window).safe_area;
    line()
        .id("server-bar")
        .role(Role::Toolbar)
        .aria_label("Servers")
        .flex_none()
        .w_full()
        .min_h(px(56.) + insets.bottom)
        .pb(insets.bottom)
        .pl(insets.left + px(8.))
        .pr(insets.right + px(8.))
        .bg(scheme.container)
        .child(
            IconButton::new("home", Icon::Home, "Dashboard")
                .on_click(|_: &ClickEvent, _, cx| shell::go_home(cx)),
        )
        .child(
            line()
                .id("chips")
                .flex_1()
                .min_w_0()
                .overflow_x_scroll()
                .track_scroll(&handle)
                .gap(px(8.))
                .px(px(4.))
                .children(servers.into_iter().map(|(server, answers)| {
                    let selected = Some(&server.id) == current.as_ref();
                    let id = server.id.clone();
                    let chip = Chip::new(
                        gpui::ElementId::Name(server.id.0.clone().into()),
                        server.name.clone(),
                    )
                    .selected(selected);
                    match answers {
                        _ if !online => {
                            chip.colored_icon(Icon::CloudOff, scheme.on_surface_variant)
                        }
                        true => chip.colored_icon(Icon::CheckCircle, healthy()),
                        false => chip.colored_icon(Icon::Warning, scheme.error),
                    }
                    .on_click(move |_, _, cx| shell::open_server(id.clone(), cx))
                })),
        )
        .child(
            IconButton::new("settings", Icon::Settings, "Settings")
                .on_click(move |_: &ClickEvent, _, cx| shell::open(settings.clone(), cx)),
        )
}
