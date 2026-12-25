//! What a tap on a known app does while no server is stored for it: it looks for the key in the
//! service's own page, and asks only when that finds none.

use gpui::prelude::*;
use gpui::{App, Task, div, px};
use model::AppType;

use crate::kit::{Icon, Row, Type as _, col, line, spinner};
use crate::route::Route;
use crate::theme::ActiveTheme as _;
use crate::{Services, link, shell};

/// The search for a key. Closing the dialog drops it, which stops the search.
struct Connecting {
    _task: Task<()>,
}

pub(crate) fn open(app: AppType, url: String, name: String, cx: &mut App) {
    // The engine reads the key with the session of the web view, tests it and keeps the server.
    let connected = cx.global::<Services>().client.connect_link(&url);
    let connecting = cx.new(|cx| Connecting {
        _task: cx.spawn(async move |_, cx| {
            let connected = connected.await;
            cx.update(|cx| {
                shell::close(cx);
                match connected {
                    Ok(id) => shell::open_server(id, cx),
                    Err(_) => choose(app, url, name, cx),
                }
            });
        }),
    });
    shell::dialog(
        move |_, cx| {
            // Held by the dialog alone.
            connecting.read(cx);
            line()
                .gap(px(20.))
                .p(px(24.))
                .child(spinner(px(32.), cx.scheme().primary))
                .child(
                    div()
                        .body_large()
                        .child(format!("Connecting to {}", app.name())),
                )
                .into_any_element()
        },
        cx,
    );
}

/// Offers the two ways on.
fn choose(app: AppType, url: String, name: String, cx: &mut App) {
    shell::sheet(
        move |_, cx| {
            let title = if name.is_empty() {
                app.name().to_owned()
            } else {
                name.clone()
            };
            let (form, page, name) = (url.clone(), url.clone(), title.clone());
            col()
                .pb(px(8.))
                .child(
                    div()
                        .px(px(24.))
                        .pb(px(8.))
                        .title_large()
                        .text_color(cx.scheme().on_surface)
                        .child(crate::kit::said("title", title)),
                )
                .child(
                    Row::new("connect", "Connect with an API key")
                        .icon(Icon::Dns, cx)
                        .on_click(move |_, _, cx| {
                            shell::close(cx);
                            shell::open(
                                Route::ServerEdit {
                                    id: None,
                                    app: Some(app),
                                    url: form.clone(),
                                },
                                cx,
                            );
                        }),
                )
                .child(
                    Row::new("web", "Open the web page")
                        .icon(Icon::OpenInNew, cx)
                        .on_click(move |_, _, cx| {
                            shell::close(cx);
                            link::open_web(page.clone(), name.clone(), cx);
                        }),
                )
                .into_any_element()
        },
        cx,
    );
}
