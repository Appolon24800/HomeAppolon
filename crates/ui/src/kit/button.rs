use gpui::prelude::*;
use gpui::{App, ClickEvent, ElementId, Hsla, Role, SharedString, Window, div, px};

use super::{Icon, Type as _, line, ripple, spinner};
use crate::theme::ActiveTheme as _;

type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Filled,
    Tonal,
    Outlined,
    Text,
}

/// A Material button: 40 dp high in a 48 dp target.
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    kind: Kind,
    icon: Option<Icon>,
    danger: bool,
    disabled: bool,
    busy: bool,
    wide: bool,
    on_click: Option<OnClick>,
}

impl Button {
    fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, kind: Kind) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind,
            icon: None,
            danger: false,
            disabled: false,
            busy: false,
            wide: false,
            on_click: None,
        }
    }
    pub fn filled(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::new(id, label, Kind::Filled)
    }
    pub fn tonal(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::new(id, label, Kind::Tonal)
    }
    pub fn outlined(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::new(id, label, Kind::Outlined)
    }
    pub fn text(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::new(id, label, Kind::Text)
    }
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    /// In the error color, for what destroys something.
    pub fn danger(mut self, danger: bool) -> Self {
        self.danger = danger;
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Shows a spinner and takes no taps.
    pub fn busy(mut self, busy: bool) -> Self {
        self.busy = busy;
        self
    }
    /// As wide as its column.
    pub fn wide(mut self) -> Self {
        self.wide = true;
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

impl RenderOnce for Button {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let scheme = cx.scheme();
        let accent = if self.danger {
            scheme.error
        } else {
            scheme.primary
        };
        let (background, text) = match self.kind {
            Kind::Filled if self.danger => (Some(scheme.error), scheme.on_error),
            Kind::Filled => (Some(scheme.primary), scheme.on_primary),
            Kind::Tonal => (
                Some(scheme.secondary_container),
                scheme.on_secondary_container,
            ),
            Kind::Outlined | Kind::Text => (None, accent),
        };
        let off = self.disabled;
        let (background, text) = match off {
            true => (
                background.map(|_| scheme.on_surface.opacity(0.12)),
                scheme.on_surface.opacity(0.38),
            ),
            false => (background, text),
        };
        let live = !off && !self.busy;
        let side = if self.kind == Kind::Text {
            px(12.)
        } else {
            px(24.)
        };
        div()
            .id(self.id)
            .role(Role::Button)
            .aria_label(self.label.clone())
            .flex()
            .items_center()
            .min_h(px(48.))
            .when(self.wide, |this| this.w_full())
            .when(!self.wide, |this| this.flex_none())
            .when(live, |this| {
                this.cursor_pointer().focusable().tab_stop(true)
            })
            .when_some(self.on_click.filter(|_| live), |this, on_click| {
                this.on_click(move |event, window, cx| on_click(event, window, cx))
            })
            .child(
                line()
                    .relative()
                    .justify_center()
                    .gap(px(8.))
                    .min_h(px(40.))
                    .when(self.wide, |this| this.w_full())
                    .px(side)
                    .when(self.icon.is_some() && self.kind != Kind::Text, |this| {
                        this.pl(px(16.))
                    })
                    .rounded_full()
                    .when_some(background, |this, color| this.bg(color))
                    .when(self.kind == Kind::Outlined, |this| {
                        this.border_1().border_color(match off {
                            true => scheme.on_surface.opacity(0.12),
                            false => scheme.outline,
                        })
                    })
                    .label_large()
                    .text_color(text)
                    .when(self.busy, |this| this.child(spinner(px(18.), text)))
                    .when_some(self.icon.filter(|_| !self.busy), |this, icon| {
                        this.child(icon.sized(px(18.), text))
                    })
                    .child(div().min_w_0().py(px(4.)).text_center().child(self.label))
                    .when(live, |this| this.child(ripple(text, Some(px(28.))))),
            )
    }
}

/// An icon in a 48 dp target. The label is for screen readers.
#[derive(IntoElement)]
pub struct IconButton {
    id: ElementId,
    icon: Icon,
    label: SharedString,
    color: Option<Hsla>,
    disabled: bool,
    selected: Option<bool>,
    badge: usize,
    on_click: Option<OnClick>,
}

impl IconButton {
    pub fn new(id: impl Into<ElementId>, icon: Icon, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            icon,
            label: label.into(),
            color: None,
            disabled: false,
            selected: None,
            badge: 0,
            on_click: None,
        }
    }
    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// A button that stays on, such as a star.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }
    /// A small number at the corner. Zero shows none.
    pub fn badge(mut self, count: usize) -> Self {
        self.badge = count;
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

impl RenderOnce for IconButton {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let scheme = cx.scheme();
        let color = self.color.unwrap_or(match self.selected {
            Some(true) => scheme.primary,
            _ => scheme.on_surface_variant,
        });
        let color = if self.disabled {
            color.opacity(0.38)
        } else {
            color
        };
        div()
            .id(self.id)
            .role(Role::Button)
            .aria_label(self.label)
            .when_some(self.selected, |this, on| this.aria_selected(on))
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(48.))
            .rounded_full()
            .when(!self.disabled, |this| {
                this.cursor_pointer().focusable().tab_stop(true)
            })
            .when_some(
                self.on_click.filter(|_| !self.disabled),
                |this, on_click| {
                    this.on_click(move |event, window, cx| {
                        // A button inside a row must not open the row too.
                        cx.stop_propagation();
                        on_click(event, window, cx);
                    })
                },
            )
            .child(self.icon.sized(px(24.), color))
            .when(self.badge > 0, |this| {
                this.child(
                    div()
                        .absolute()
                        .top(px(6.))
                        .left(px(26.))
                        .min_w(px(16.))
                        .px(px(4.))
                        .rounded_full()
                        .bg(scheme.error)
                        .text_color(scheme.on_error)
                        .text_center()
                        .label_small()
                        .child(match self.badge {
                            count @ ..=99 => count.to_string(),
                            _ => "99+".to_owned(),
                        }),
                )
            })
            .when(!self.disabled, |this| {
                this.child(ripple(color, Some(px(24.))))
            })
    }
}
