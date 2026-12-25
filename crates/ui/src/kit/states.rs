use gpui::prelude::*;
use gpui::{App, ClickEvent, Div, Pixels, Role, SharedString, Stateful, Window, div, px};
use model::Error;

use super::{Button, Icon, Type as _, col, line, said};
use crate::theme::ActiveTheme as _;

fn pane(icon: Icon, title: impl Into<SharedString>, cx: &App) -> Div {
    let scheme = cx.scheme();
    col()
        .size_full()
        .items_center()
        .justify_center()
        .p(px(32.))
        .gap(px(12.))
        .child(icon.sized(px(40.), scheme.on_surface_variant))
        .child(
            div()
                .title_medium()
                .text_center()
                .text_color(scheme.on_surface)
                .child(said("state", title)),
        )
}

/// Nothing to show.
pub fn empty(icon: Icon, title: impl Into<SharedString>, cx: &App) -> Div {
    pane(icon, title, cx)
}

/// A load that failed with nothing stored.
pub fn failed(
    error: &Error,
    on_retry: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    let icon = match error {
        Error::Offline | Error::Timeout | Error::Proxy => Icon::CloudOff,
        Error::Certificate { .. } | Error::Unauthorized | Error::SecretsLost => Icon::Lock,
        _ => Icon::ErrorOutline,
    };
    pane(icon, error.to_string(), cx).child(
        div()
            .pt(px(8.))
            .child(Button::filled("retry", "Retry").on_click(on_retry)),
    )
}

/// The uppercase name of a group, as on the dashboard.
pub fn group_header(title: impl Into<SharedString>, cx: &App) -> Stateful<Div> {
    let scheme = cx.scheme();
    let title = title.into();
    div()
        .id("group")
        .role(Role::Heading)
        .aria_label(title.clone())
        .w_full()
        .px(px(16.))
        .pt(px(12.))
        .pb(px(4.))
        .bg(scheme.surface)
        .label_large()
        .text_color(scheme.primary)
        .child(div().truncate().child(title.to_uppercase()))
}

/// Says that what is on screen is old.
pub fn stale_line(text: impl Into<SharedString>, cx: &App) -> Div {
    let color = cx.scheme().on_surface_variant;
    line()
        .w_full()
        .justify_center()
        .gap(px(8.))
        .px(px(16.))
        .py(px(8.))
        .label_medium()
        .text_color(color)
        .child(Icon::CloudOff.sized(px(16.), color))
        .child(div().min_w_0().child(said("stale", text)))
}

/// Rows in place of a list that loads. They do not move: a pulse costs a frame on each refresh of
/// the display and delays what it waits for.
pub fn skeleton_rows(picture: Option<(Pixels, Pixels)>, cx: &App) -> Stateful<Div> {
    let color = cx.scheme().container_high;
    let bar = |width: f32, height: f32| {
        div()
            .h(px(height))
            .w(gpui::relative(width))
            .rounded(px(4.))
            .bg(color)
    };
    col()
        .id("loading")
        .role(Role::ProgressIndicator)
        .aria_label("Loading")
        .size_full()
        .overflow_hidden()
        .children((0..14).map(|index| {
            line()
                .flex_none()
                .gap(px(16.))
                .px(px(16.))
                .py(px(12.))
                .when_some(picture, |this, (width, height)| {
                    this.child(
                        div()
                            .flex_none()
                            .w(width)
                            .h(height)
                            .rounded(px(6.))
                            .bg(color),
                    )
                })
                .child(
                    col()
                        .flex_1()
                        .gap(px(8.))
                        .child(bar([0.62, 0.45, 0.7, 0.53][index % 4], 14.))
                        .child(bar([0.34, 0.28, 0.4][index % 3], 10.)),
                )
        }))
}

/// Posters in place of a grid that loads.
pub fn skeleton_grid(columns: usize, width: Pixels, height: Pixels, cx: &App) -> Stateful<Div> {
    let color = cx.scheme().container_high;
    col()
        .id("loading")
        .role(Role::ProgressIndicator)
        .aria_label("Loading")
        .size_full()
        .overflow_hidden()
        .p(px(16.))
        .gap(px(12.))
        .children((0..6).map(|_| {
            line()
                .flex_none()
                .gap(px(12.))
                .children((0..columns).map(|_| {
                    div()
                        .flex_none()
                        .w(width)
                        .h(height)
                        .rounded(px(12.))
                        .bg(color)
                }))
        }))
}
