use std::f32::consts::TAU;
use std::sync::OnceLock;
use std::time::Instant;

use gpui::prelude::*;
use gpui::{
    App, Div, Hsla, PathBuilder, Pixels, Role, Stateful, canvas, div, point, px, relative, size,
};

use crate::theme::ActiveTheme as _;

/// Material's circle for work of unknown length.
pub fn spinner(side: Pixels, color: Hsla) -> Stateful<Div> {
    div()
        .id("spinner")
        .role(Role::ProgressIndicator)
        .aria_label("Loading")
        .flex_none()
        .size(side)
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, (), window, cx| {
                    static START: OnceLock<Instant> = OnceLock::new();
                    let time = START.get_or_init(Instant::now).elapsed().as_secs_f32();
                    let time = if cx.reduce_motion() { 0. } else { time };
                    let cycle = time / 1.333;
                    let (count, part) = (cycle.floor(), cycle.fract());
                    let ease = |x: f32| x * x * (3. - 2. * x);
                    let head = ease((part * 2.).min(1.)) * 0.75;
                    let tail = ease((part * 2. - 1.).max(0.)) * 0.75;
                    let turn = time * 0.55 + count * 0.75;
                    let stroke = (side / 10.).max(px(2.));
                    arc(
                        bounds.center(),
                        (side - stroke) / 2.,
                        stroke,
                        turn + tail,
                        head - tail + 0.04,
                        color,
                        window,
                    );
                    if !cx.reduce_motion() {
                        window.request_animation_frame();
                    }
                },
            )
            .size_full(),
        )
}

/// Paints `sweep` turns of a circle's line from `start`, in turns from three o'clock.
pub(super) fn arc(
    center: gpui::Point<Pixels>,
    radius: Pixels,
    stroke: Pixels,
    start: f32,
    sweep: f32,
    color: Hsla,
    window: &mut gpui::Window,
) {
    let on = |turn: f32| {
        let (sin, cos) = (turn * TAU).sin_cos();
        center + point(radius * cos, radius * sin)
    };
    let mut line = PathBuilder::stroke(stroke);
    line.move_to(on(start));
    // Two halves, since one arc cannot tell a full circle from none.
    let half = sweep.clamp(0.001, 0.999) / 2.;
    for step in [half, half * 2.] {
        line.arc_to(point(radius, radius), px(0.), false, true, on(start + step));
    }
    if let Ok(line) = line.build() {
        window.paint_path(line, color);
    }
}

/// A bar that fills to `share`, or runs when the length is unknown.
pub fn linear_progress(share: Option<f32>, cx: &App) -> Div {
    let scheme = cx.scheme();
    let color = scheme.primary;
    let track = div()
        .relative()
        .w_full()
        .h(px(4.))
        .rounded_full()
        .overflow_hidden()
        .bg(scheme.container_highest);
    match share {
        Some(share) if share.is_finite() => track.child(
            div()
                .h_full()
                .rounded_full()
                .bg(color)
                .w(relative(share.clamp(0., 1.))),
        ),
        _ => track.child(
            canvas(
                |_, _, _| {},
                move |bounds, (), window, cx| {
                    static START: OnceLock<Instant> = OnceLock::new();
                    let time = START.get_or_init(Instant::now).elapsed().as_secs_f32();
                    let at = match cx.reduce_motion() {
                        true => 0.35,
                        false => (time / 1.6).fract() * 1.4 - 0.4,
                    };
                    let mut bar = bounds;
                    bar.origin.x += bounds.size.width * at;
                    bar.size = size(bounds.size.width * 0.4, bounds.size.height);
                    window
                        .paint_quad(gpui::fill(bar.intersect(&bounds), color).corner_radii(px(2.)));
                    if !cx.reduce_motion() {
                        window.request_animation_frame();
                    }
                },
            )
            .size_full(),
        ),
    }
}
