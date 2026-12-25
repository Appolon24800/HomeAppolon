use gpui::prelude::*;
use gpui::{AnyElement, App, ClickEvent, ElementId, Hsla, Role, SharedString, Window, div, px};

use super::{Icon, Type as _, col, held, line, ripple};
use crate::theme::ActiveTheme as _;

type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// One line of a list: something in front, a title with up to a few lines below it, something
/// behind.
#[derive(IntoElement)]
pub struct Row {
    id: ElementId,
    title: SharedString,
    lines: Vec<(SharedString, Option<Hsla>)>,
    /// Whether the last line may wrap.
    wraps: bool,
    title_lines: usize,
    leading: Option<AnyElement>,
    trailing: Option<AnyElement>,
    below: Option<AnyElement>,
    selected: bool,
    disabled: bool,
    strong: bool,
    label: Option<SharedString>,
    on_click: Option<OnClick>,
    on_hold: Option<OnClick>,
}

impl Row {
    pub fn new(id: impl Into<ElementId>, title: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            lines: Vec::new(),
            wraps: false,
            title_lines: 2,
            leading: None,
            trailing: None,
            below: None,
            selected: false,
            disabled: false,
            strong: false,
            label: None,
            on_click: None,
            on_hold: None,
        }
    }
    /// A line below the title. An empty one is left out.
    pub fn line(mut self, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        if !text.trim().is_empty() {
            self.lines.push((text, None));
        }
        self
    }
    pub fn colored_line(mut self, text: impl Into<SharedString>, color: Hsla) -> Self {
        let text = text.into();
        if !text.trim().is_empty() {
            self.lines.push((text, Some(color)));
        }
        self
    }
    /// A last line that wraps, for the help of a setting.
    pub fn long_line(mut self, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        if !text.trim().is_empty() {
            self.lines.push((text, None));
            self.wraps = true;
        }
        // What a server asks can be a whole sentence.
        self.title_lines = 6;
        self
    }
    /// The title keeps to one line. Lists of equal rows need it.
    pub fn single(mut self) -> Self {
        self.title_lines = 1;
        self
    }
    pub fn strong(mut self) -> Self {
        self.strong = true;
        self
    }
    pub fn icon(self, icon: Icon, cx: &App) -> Self {
        self.leading(icon.view(cx))
    }
    pub fn leading(mut self, leading: impl IntoElement) -> Self {
        self.leading = Some(leading.into_any_element());
        self
    }
    pub fn trailing(mut self, trailing: impl IntoElement) -> Self {
        self.trailing = Some(trailing.into_any_element());
        self
    }
    /// Something as wide as the text below it, such as a progress bar.
    pub fn below(mut self, below: impl IntoElement) -> Self {
        self.below = Some(below.into_any_element());
        self
    }
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// What a screen reader says instead of the title.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }
    pub fn on_click(
        mut self,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(on_click));
        self
    }
    /// A long press, or a right click on the desktop.
    pub fn on_hold(
        mut self,
        on_hold: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_hold = Some(Box::new(on_hold));
        self
    }
}

impl RenderOnce for Row {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let scheme = cx.scheme();
        let label = self.label.unwrap_or_else(|| {
            let mut label = self.title.to_string();
            for (text, _) in &self.lines {
                label.push_str(", ");
                label.push_str(text);
            }
            label.into()
        });
        let live = self.on_click.is_some() && !self.disabled;
        let count = self.lines.len();
        line()
            .id(self.id)
            .role(if live { Role::Button } else { Role::ListItem })
            .aria_label(label)
            .when(self.selected, |this| {
                this.aria_selected(true).bg(scheme.secondary_container)
            })
            .relative()
            .w_full()
            .min_h(px(56.))
            .pl(px(16.))
            .pr(px(if self.trailing.is_some() { 4. } else { 16. }))
            .py(px(8.))
            .gap(px(16.))
            .when(self.disabled, |this| this.opacity(0.38))
            .when(live, |this| {
                this.cursor_pointer().focusable().tab_stop(true)
            })
            .when_some(self.on_click.filter(|_| live), |this, on_click| {
                this.on_click(move |event, window, cx| on_click(event, window, cx))
            })
            .when_some(self.on_hold.filter(|_| !self.disabled), |this, on_hold| {
                held(this, on_hold)
            })
            .children(self.leading)
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .map(|this| match self.strong {
                                true => this.title_medium(),
                                false => this.body_large(),
                            })
                            .text_color(scheme.on_surface)
                            .map(|this| match self.title_lines {
                                1 => this.truncate(),
                                lines => this.line_clamp(lines).text_ellipsis(),
                            })
                            .child(self.title),
                    )
                    .children(
                        self.lines
                            .into_iter()
                            .enumerate()
                            .map(|(place, (text, color))| {
                                div()
                                    .body_medium()
                                    .text_color(color.unwrap_or(scheme.on_surface_variant))
                                    .map(|this| match self.wraps && place + 1 == count {
                                        true => this.body_small(),
                                        false => this.truncate(),
                                    })
                                    .child(text)
                            }),
                    )
                    .children(self.below),
            )
            .children(self.trailing)
            .when(live, |this| this.child(ripple(scheme.on_surface, None)))
    }
}
