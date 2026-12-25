use gpui::prelude::*;
use gpui::{
    AnimationExt as _, App, Bounds, ClickEvent, DispatchPhase, Div, ElementId, HitboxBehavior,
    MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Role, SharedString, SpringAnimation,
    SpringConfig, Stateful, Toggled, TouchDragEvent, Window, canvas, div, px, relative,
};
use std::rc::Rc;

use super::{Icon, Type as _, line, ripple};
use crate::theme::{ActiveTheme as _, mix};

type OnToggle = Box<dyn Fn(&bool, &mut Window, &mut App)>;

fn toggled(on: bool) -> Toggled {
    if on { Toggled::True } else { Toggled::False }
}

/// A switch in a 48 dp target. Without `on_change` it only shows a state, as in a row that takes
/// the tap itself.
#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    on: bool,
    label: SharedString,
    disabled: bool,
    on_change: Option<OnToggle>,
}

impl Switch {
    pub fn new(id: impl Into<ElementId>, on: bool, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            on,
            label: label.into(),
            disabled: false,
            on_change: None,
        }
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn on_change(mut self, on_change: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Box::new(on_change));
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        const SPRING: SpringConfig = SpringConfig::new(800., 45., 1.);
        let scheme = cx.scheme();
        let on = self.on;
        let live = !self.disabled;
        div()
            .id(self.id)
            .role(Role::Switch)
            .aria_label(self.label)
            .aria_toggled(toggled(on))
            .flex()
            .flex_none()
            .items_center()
            .pr(px(12.))
            .h(px(48.))
            .when(!live, |this| this.opacity(0.38))
            .when_some(self.on_change.filter(|_| live), |this, on_change| {
                this.cursor_pointer()
                    .focusable()
                    .tab_stop(true)
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        crate::haptic(model::Haptic::Tick, cx);
                        on_change(&!on, window, cx);
                    })
            })
            .child(
                div()
                    .relative()
                    .w(px(52.))
                    .h(px(32.))
                    .rounded_full()
                    .with_spring(
                        "switch",
                        SpringAnimation::new(SPRING).to(if on { 1_f32 } else { 0. }),
                        move |track, share| {
                            let share = share.clamp(0., 1.);
                            let side = px(16. + 8. * share);
                            let knob = mix(scheme.outline, scheme.on_primary, share);
                            track
                                .bg(mix(scheme.container_highest, scheme.primary, share))
                                .border_2()
                                .border_color(mix(scheme.outline, scheme.primary, share))
                                .child(
                                    div()
                                        .absolute()
                                        .left(px(6. + 14. * share))
                                        .top(px(14.) - side / 2.)
                                        .size(side)
                                        .rounded_full()
                                        .bg(knob),
                                )
                        },
                    ),
            )
    }
}

fn mark(id: ElementId, role: Role, on: bool, label: SharedString) -> Stateful<Div> {
    div()
        .id(id)
        .role(role)
        .aria_label(label)
        .aria_toggled(toggled(on))
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(48.))
}

/// A checkbox in a 48 dp target.
#[derive(IntoElement)]
pub struct Checkbox {
    id: ElementId,
    on: bool,
    label: SharedString,
    on_change: Option<OnToggle>,
}

impl Checkbox {
    pub fn new(id: impl Into<ElementId>, on: bool, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            on,
            label: label.into(),
            on_change: None,
        }
    }
    pub fn on_change(mut self, on_change: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Box::new(on_change));
        self
    }
}

impl RenderOnce for Checkbox {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let scheme = cx.scheme();
        let on = self.on;
        let (icon, color) = match on {
            true => (Icon::CheckBox, scheme.primary),
            false => (Icon::CheckBoxOutlineBlank, scheme.on_surface_variant),
        };
        mark(self.id, Role::CheckBox, on, self.label)
            .child(icon.sized(px(24.), color))
            .when_some(self.on_change, |this, on_change| {
                this.cursor_pointer()
                    .focusable()
                    .tab_stop(true)
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        on_change(&!on, window, cx);
                    })
                    .child(ripple(color, Some(px(24.))))
            })
    }
}

/// The mark of one choice out of several. The row around it takes the tap.
#[derive(IntoElement)]
pub struct Radio(pub bool);

impl RenderOnce for Radio {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let scheme = cx.scheme();
        match self.0 {
            true => Icon::RadioButtonChecked.sized(px(24.), scheme.primary),
            false => Icon::RadioButtonUnchecked.sized(px(24.), scheme.on_surface_variant),
        }
    }
}

/// A chip, 32 dp high in a 48 dp target. `selected` makes it a filter.
#[derive(IntoElement)]
pub struct Chip {
    id: ElementId,
    label: SharedString,
    selected: Option<bool>,
    icon: Option<(Icon, Option<gpui::Hsla>)>,
    trailing: Option<Icon>,
    disabled: bool,
    on_click: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
}

impl Chip {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            selected: None,
            icon: None,
            trailing: None,
            disabled: false,
            on_click: None,
        }
    }
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some((icon, None));
        self
    }
    pub fn colored_icon(mut self, icon: Icon, color: gpui::Hsla) -> Self {
        self.icon = Some((icon, Some(color)));
        self
    }
    pub fn trailing(mut self, icon: Icon) -> Self {
        self.trailing = Some(icon);
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    pub fn on_click(
        mut self,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(on_click));
        self
    }
}

impl RenderOnce for Chip {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let scheme = cx.scheme();
        let on = self.selected == Some(true);
        let text = match on {
            true => scheme.on_secondary_container,
            false => scheme.on_surface_variant,
        };
        div()
            .id(self.id)
            .role(Role::Button)
            .aria_label(self.label.clone())
            .when_some(self.selected, |this, on| this.aria_toggled(toggled(on)))
            .flex()
            .flex_none()
            .items_center()
            .min_h(px(48.))
            .when(self.disabled, |this| this.opacity(0.38))
            .when_some(
                self.on_click.filter(|_| !self.disabled),
                |this, on_click| {
                    this.cursor_pointer()
                        .focusable()
                        .tab_stop(true)
                        .on_click(move |event, window, cx| on_click(event, window, cx))
                },
            )
            .child(
                line()
                    .relative()
                    .gap(px(8.))
                    .min_h(px(32.))
                    .px(px(if self.icon.is_some() { 8. } else { 16. }))
                    .when(self.icon.is_some(), |this| this.pr(px(16.)))
                    .when(self.trailing.is_some(), |this| this.pr(px(8.)))
                    .rounded(px(8.))
                    .border_1()
                    .map(|this| match on {
                        true => this
                            .bg(scheme.secondary_container)
                            .border_color(scheme.secondary_container),
                        false => this.border_color(scheme.outline_variant),
                    })
                    .label_large()
                    .text_color(text)
                    .when_some(self.icon, |this, (icon, color)| {
                        this.child(icon.sized(px(18.), color.unwrap_or(text)))
                    })
                    .child(div().max_w(px(260.)).truncate().child(self.label))
                    .when_some(self.trailing, |this, icon| {
                        this.child(icon.sized(px(18.), text))
                    })
                    .child(ripple(text, Some(px(8.)))),
            )
    }
}

/// Material's tabs. `selected` is the index of the open one.
pub fn tabs(
    id: impl Into<ElementId>,
    labels: impl IntoIterator<Item = impl Into<SharedString>>,
    selected: usize,
    on_select: impl Fn(&usize, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Stateful<Div> {
    let scheme = cx.scheme();
    let on_select = Rc::new(on_select);
    line()
        .id(id)
        .role(Role::TabList)
        .w_full()
        .flex_none()
        .overflow_x_scroll()
        .border_b_1()
        .border_color(scheme.outline_variant)
        .children(labels.into_iter().enumerate().map(|(index, label)| {
            let label = label.into();
            let on = index == selected;
            let color = if on {
                scheme.primary
            } else {
                scheme.on_surface_variant
            };
            let on_select = on_select.clone();
            line()
                .id(index)
                .role(Role::Tab)
                .aria_label(label.clone())
                .aria_selected(on)
                .relative()
                .flex_1()
                .flex_shrink_0()
                .justify_center()
                .min_h(px(48.))
                .px(px(16.))
                .cursor_pointer()
                .title_small()
                .text_color(color)
                .on_click(move |_, window, cx| on_select(&index, window, cx))
                .child(div().whitespace_nowrap().child(label))
                .when(on, |this| {
                    this.child(
                        div()
                            .absolute()
                            .bottom_0()
                            .h(px(3.))
                            .w(relative(0.5))
                            .rounded_t(px(3.))
                            .bg(scheme.primary),
                    )
                })
                .child(ripple(color, None))
        }))
}

type OnSlide = Rc<dyn Fn(&f32, &mut Window, &mut App)>;

/// A slider between 0 and 1. `on_change` runs while the finger moves.
#[derive(IntoElement)]
pub struct Slider {
    id: ElementId,
    value: f32,
    label: SharedString,
    on_change: OnSlide,
}

impl Slider {
    pub fn new(
        id: impl Into<ElementId>,
        value: f32,
        label: impl Into<SharedString>,
        on_change: impl Fn(&f32, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            value: if value.is_finite() {
                value.clamp(0., 1.)
            } else {
                0.
            },
            label: label.into(),
            on_change: Rc::new(on_change),
        }
    }
}

impl RenderOnce for Slider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scheme = cx.scheme();
        let held = window.use_keyed_state(self.id.clone(), cx, |_, _| false);
        let on_change = self.on_change;
        let step = |by: f32| {
            let on_change = on_change.clone();
            let value = self.value;
            move |_: Option<&gpui::accesskit::ActionData>, window: &mut Window, cx: &mut App| {
                on_change(&(value + by).clamp(0., 1.), window, cx)
            }
        };
        let (up, down) = (step(0.05), step(-0.05));
        div()
            .id(self.id)
            .role(Role::Slider)
            .aria_label(self.label)
            .aria_numeric_value(f64::from(self.value))
            .aria_min_numeric_value(0.)
            .aria_max_numeric_value(1.)
            .on_a11y_action(gpui::AccessibleAction::Increment, up)
            .on_a11y_action(gpui::AccessibleAction::Decrement, down)
            .relative()
            .w_full()
            .h(px(48.))
            .cursor_pointer()
            .child(
                div()
                    .absolute()
                    .left(px(10.))
                    .right(px(10.))
                    .top(px(22.))
                    .h(px(4.))
                    .rounded_full()
                    .bg(scheme.container_highest)
                    .child(
                        div()
                            .h_full()
                            .w(relative(self.value))
                            .rounded_full()
                            .bg(scheme.primary),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(relative(self.value))
                            .top(px(-8.))
                            .ml(px(-10.))
                            .size(px(20.))
                            .rounded_full()
                            .bg(scheme.primary),
                    ),
            )
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |bounds, hitbox, window, _| {
                        let share = move |x: Pixels, bounds: Bounds<Pixels>| {
                            ((x - bounds.left() - px(10.)) / (bounds.size.width - px(20.)))
                                .clamp(0., 1.)
                        };
                        window.on_mouse_event({
                            let (hitbox, held, on_change) =
                                (hitbox.clone(), held.clone(), on_change.clone());
                            move |event: &MouseDownEvent, phase, window, cx| {
                                if phase == DispatchPhase::Bubble
                                    && event.button == MouseButton::Left
                                    && hitbox.is_hovered(window)
                                {
                                    held.update(cx, |held, _| *held = true);
                                    on_change(&share(event.position.x, bounds), window, cx);
                                }
                            }
                        });
                        window.on_mouse_event({
                            let (held, on_change) = (held.clone(), on_change.clone());
                            move |event: &MouseMoveEvent, _, window, cx| {
                                if !*held.read(cx) {
                                } else if event.dragging() {
                                    on_change(&share(event.position.x, bounds), window, cx);
                                } else {
                                    held.update(cx, |held, _| *held = false);
                                }
                            }
                        });
                        window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                            if phase != DispatchPhase::Bubble {
                                return;
                            }
                            // Claims the finger, so the page behind does not scroll.
                            if event.phase == gpui::TouchPhase::Started {
                                if hitbox.is_hovered_at(event.start_position, window) {
                                    window.prevent_default();
                                    held.update(cx, |held, _| *held = true);
                                }
                            } else if *held.read(cx) {
                                on_change(&share(event.position.x, bounds), window, cx);
                                if event.phase != gpui::TouchPhase::Moved {
                                    held.update(cx, |held, _| *held = false);
                                }
                            }
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
    }
}
