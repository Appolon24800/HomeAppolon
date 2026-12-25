//! Pull to refresh, with Material 3's distances.

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnimationExt as _, AnyElement, App, DispatchPhase, ElementId, HitboxBehavior, Role,
    ScrollEvent, ScrollSource, SpringAnimation, SpringConfig, TouchPhase, Window, canvas, div, px,
};

use super::progress::arc;
use super::spinner;
use crate::theme::ActiveTheme as _;

/// How far a finger pulls before letting go refreshes.
pub const THRESHOLD: f32 = 80.;
/// Where the disk rests while the page refreshes.
const REST: f32 = 24.;
const DISK: f32 = 40.;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Pull {
    #[default]
    Idle,
    Pulled(f32),
    /// The finger is up. What is left of its momentum must not pull again.
    Released,
}

/// Takes one step of a scroll. Answers the new state, whether the step belongs to the pull rather
/// than to the page, and whether to refresh.
fn step(pull: Pull, phase: TouchPhase, dx: f32, dy: f32, at_top: bool) -> (Pull, bool, bool) {
    let before = match pull {
        Pull::Released if phase != TouchPhase::Started => return (pull, false, false),
        Pull::Pulled(distance) => distance,
        Pull::Idle | Pull::Released => 0.,
    };
    if phase == TouchPhase::Cancelled {
        return (Pull::Idle, false, false);
    }
    let sideways = before == 0. && dx.abs() > dy.abs();
    let distance = match at_top && !sideways {
        true => (before + dy).max(0.),
        false => before,
    };
    if phase == TouchPhase::Ended {
        return (Pull::Released, before > 0., distance >= THRESHOLD);
    }
    match distance > 0. {
        true => (Pull::Pulled(distance), true, false),
        false => (Pull::Idle, false, false),
    }
}

/// Wraps something that scrolls. `at_top` says whether it is scrolled to its top right now.
pub fn refreshable(
    id: impl Into<ElementId>,
    refreshing: bool,
    at_top: impl Fn() -> bool + 'static,
    on_refresh: impl Fn(&mut Window, &mut App) + 'static,
    child: impl IntoElement,
) -> Refreshable {
    Refreshable {
        id: id.into(),
        refreshing,
        at_top: Box::new(at_top),
        on_refresh: Box::new(on_refresh),
        child: child.into_any_element(),
    }
}

#[derive(IntoElement)]
pub struct Refreshable {
    id: ElementId,
    refreshing: bool,
    at_top: Box<dyn Fn() -> bool>,
    on_refresh: Box<dyn Fn(&mut Window, &mut App)>,
    child: AnyElement,
}

impl RenderOnce for Refreshable {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scheme = cx.scheme();
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| {
            Rc::new(Cell::new(Pull::default()))
        });
        let pull = state.read(cx).clone();
        let distance = match pull.get() {
            Pull::Pulled(distance) => distance,
            _ => 0.,
        };
        let refreshing = self.refreshing;
        let (at_top, on_refresh) = (self.at_top, self.on_refresh);
        let entity = state.entity_id();
        let target = match (refreshing, distance > 0.) {
            (true, _) => REST,
            // Past the threshold the disk resists.
            (false, true) => {
                let share = distance / THRESHOLD;
                -DISK + (DISK + REST) * share.min(1.) + 12. * (share - 1.).clamp(0., 2.)
            }
            (false, false) => -DISK - 8.,
        };
        let held = distance > 0. && !refreshing;
        let color = scheme.primary;
        div()
            .id(self.id)
            .relative()
            .size_full()
            .overflow_hidden()
            .child(self.child)
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |_, hitbox, window, _| {
                        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                            if phase != DispatchPhase::Capture
                                || event.source != ScrollSource::Touch
                                || !hitbox.is_hovered_at(event.position, window)
                            {
                                return;
                            }
                            let delta = event.delta.pixel_delta(window.line_height());
                            let (next, consume, refresh) = step(
                                pull.get(),
                                event.touch_phase,
                                delta.x.as_f32(),
                                delta.y.as_f32(),
                                at_top(),
                            );
                            if pull.replace(next) != next {
                                cx.notify(entity);
                            }
                            if consume {
                                cx.stop_propagation();
                            }
                            if refresh && !refreshing {
                                crate::haptic(model::Haptic::Tick, cx);
                                on_refresh(window, cx);
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top_0()
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .id("disk")
                            .role(Role::Status)
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(DISK))
                            .rounded_full()
                            .bg(scheme.container_high)
                            .when(refreshing || held, |this| this.shadow_md())
                            .child(match held {
                                true => canvas(
                                    |_, _, _| {},
                                    move |bounds, (), window, _| {
                                        let share = (distance / THRESHOLD).min(1.);
                                        arc(
                                            bounds.center(),
                                            px(8.),
                                            px(2.5),
                                            distance / THRESHOLD * 0.5 - 0.25,
                                            (share * 0.8).max(0.02),
                                            color.opacity(0.4 + 0.6 * share),
                                            window,
                                        );
                                    },
                                )
                                .size(px(24.))
                                .into_any_element(),
                                false if refreshing => spinner(px(24.), color).into_any_element(),
                                false => div().into_any_element(),
                            })
                            .with_spring(
                                "rest",
                                SpringAnimation::new(match held {
                                    // Stiff enough to stay under the finger.
                                    true => SpringConfig::new(4000., 130., 1.),
                                    false => SpringConfig::new(380., 38., 1.),
                                })
                                .to(px(target)),
                                |disk, top| disk.mt(top),
                            ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use TouchPhase::{Ended, Moved, Started};

    fn run(steps: &[(TouchPhase, f32, bool)]) -> (Pull, usize) {
        steps.iter().fold((Pull::Idle, 0), |(pull, fired), step_| {
            let (pull, _, refresh) = step(pull, step_.0, 0., step_.1, step_.2);
            (pull, fired + usize::from(refresh))
        })
    }

    #[test]
    fn a_long_pull_from_the_top_refreshes_once() {
        let steps = [
            (Started, 10., true),
            (Moved, 80., true),
            (Ended, 0., true),
            (Moved, 200., true),
            (Ended, 0., true),
        ];
        assert_eq!(run(&steps), (Pull::Released, 1));
    }

    #[test]
    fn a_pull_that_goes_back_or_starts_below_the_top_does_nothing() {
        assert_eq!(
            run(&[(Started, 90., true), (Moved, -60., true), (Ended, 0., true)]).1,
            0
        );
        assert_eq!(
            run(&[
                (Started, 90., false),
                (Moved, 90., false),
                (Ended, 0., false)
            ])
            .1,
            0
        );
    }

    #[test]
    fn going_back_past_the_top_gives_the_scroll_back_to_the_page() {
        let (pull, consumed, _) = step(Pull::Pulled(10.), Moved, 0., -30., true);
        assert_eq!((pull, consumed), (Pull::Idle, false));
    }
}
