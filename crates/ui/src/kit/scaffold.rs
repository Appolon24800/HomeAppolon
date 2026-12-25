use gpui::prelude::*;
use gpui::{
    AnyElement, App, Div, Hsla, Pixels, Role, ScrollHandle, SharedString, Stateful, TextRun,
    Window, canvas, div, point, px, rems,
};

use super::{Icon, IconButton, Type as _, col, line};
use crate::theme::ActiveTheme as _;

/// How wide lists of text and forms get on a tablet.
pub const READABLE: f32 = 720.;

/// The width a page has, without what the cutout takes on its sides.
pub fn content_width(window: &Window) -> Pixels {
    let insets = crate::insets(window).safe_area;
    window.viewport_size().width - insets.left - insets.right
}

/// A page: a top bar that shares its row with the camera when nothing overlaps, and a body.
#[derive(IntoElement)]
pub struct Scaffold {
    title: SharedString,
    subtitle: Option<SharedString>,
    title_view: Option<AnyElement>,
    back: Option<Icon>,
    /// The dashboard paints its bar, and leaves the title larger.
    colored: bool,
    actions: Vec<AnyElement>,
    below_bar: Option<AnyElement>,
    body: Option<AnyElement>,
    bottom: Option<AnyElement>,
    fab: Option<AnyElement>,
}

impl Scaffold {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            subtitle: None,
            title_view: None,
            back: Some(Icon::ArrowBack),
            colored: false,
            actions: Vec::new(),
            below_bar: None,
            body: None,
            bottom: None,
            fab: None,
        }
    }
    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        let subtitle = subtitle.into();
        self.subtitle = (!subtitle.is_empty()).then_some(subtitle);
        self
    }
    /// Something in place of the title, such as a search field.
    pub fn title_view(mut self, view: impl IntoElement) -> Self {
        self.title_view = Some(view.into_any_element());
        self
    }
    /// The first page of the app has no way back.
    pub fn root(mut self) -> Self {
        self.back = None;
        self
    }
    /// A cross in place of the arrow, for a form or a selection.
    pub fn closes(mut self) -> Self {
        self.back = Some(Icon::Close);
        self
    }
    pub fn colored(mut self) -> Self {
        self.colored = true;
        self
    }
    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.actions.push(action.into_any_element());
        self
    }
    pub fn actions(mut self, actions: impl IntoIterator<Item = AnyElement>) -> Self {
        self.actions.extend(actions);
        self
    }
    /// Chips or tabs below the bar.
    pub fn below_bar(mut self, view: impl IntoElement) -> Self {
        self.below_bar = Some(view.into_any_element());
        self
    }
    pub fn body(mut self, body: impl IntoElement) -> Self {
        self.body = Some(body.into_any_element());
        self
    }
    /// A bar at the bottom, above the keyboard.
    pub fn bottom(mut self, bottom: impl IntoElement) -> Self {
        self.bottom = Some(bottom.into_any_element());
        self
    }
    /// A button that floats over the lower right corner.
    pub fn fab(mut self, fab: impl IntoElement) -> Self {
        self.fab = Some(fab.into_any_element());
        self
    }
}

/// Where the bar's content starts. `top` is the inset the system asks for. When the bar's title
/// and buttons leave the camera free, they go beside it, below the display's round corners.
fn bar_top(
    top: f32,
    width: f32,
    title: (f32, f32),
    actions: f32,
    height: f32,
    cutouts: &[[f32; 4]],
    corner: f32,
) -> f32 {
    const GAP: f32 = 8.;
    if cutouts.is_empty() {
        return top;
    }
    let near: Vec<_> = cutouts
        .iter()
        .filter(|[left, cut_top, right, bottom]| {
            *cut_top < height && *bottom > 0. && *left < width && *right > 0.
        })
        .collect();
    let hits = |from: f32, to: f32, cut: &[f32; 4]| from < cut[2] + GAP && to > cut[0] - GAP;
    let blocked = near.iter().any(|cut| {
        hits(title.0, title.0 + title.1, cut)
            || (actions > 0. && hits(width - actions, width, cut))
            || cut[3] + GAP > height
    });
    let below = match blocked {
        true => near.iter().map(|cut| cut[3] + GAP).fold(0., f32::max),
        false => 0.,
    };
    let around_corner = match corner > 16. {
        true => corner - (corner * corner - (corner - 16.) * (corner - 16.)).sqrt(),
        false => 0.,
    };
    below
        .max(around_corner)
        .max(if near.is_empty() { 0. } else { 12. })
}

fn title_width(text: &SharedString, window: &Window) -> f32 {
    let style = window.text_style();
    let run = TextRun {
        len: text.len(),
        font: style.font(),
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let size = rems(22. / 16.).to_pixels(window.rem_size());
    window
        .text_system()
        .shape_line(text.clone(), size, &[run], None)
        .width()
        .as_f32()
}

impl RenderOnce for Scaffold {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        const BAR: f32 = 64.;
        let scheme = cx.scheme();
        let insets = crate::insets(window);
        let safe = insets.safe_area;
        let keyboard = insets.ime.bottom > px(0.);
        let (bar, on_bar) = match self.colored {
            true => (scheme.bar, scheme.on_bar),
            false => (scheme.surface, scheme.on_surface),
        };
        // The clock stands on this bar, so its color follows the title's.
        let dark = crate::theme::luminance(on_bar) < 0.4;
        let theme = cx.theme();
        if theme.on_top.get() && theme.dark_icons.replace(Some(dark)) != Some(dark) {
            cx.global::<crate::Services>()
                .platform
                .dark_status_icons(dark);
        }
        let start = if self.back.is_some() { 52. } else { 16. };
        let width = window.viewport_size().width.as_f32();
        let wanted = match self.title_view {
            Some(_) => width,
            None => title_width(&self.title, window),
        };
        let top = bar_top(
            safe.top.as_f32(),
            width,
            (safe.left.as_f32() + start, wanted),
            safe.right.as_f32() + 48. * self.actions.len() as f32 + 4.,
            BAR,
            &cx.theme().cutouts,
            insets.corner_radii.top_left.as_f32(),
        );
        let title = match self.title_view {
            Some(view) => div().flex_1().min_w_0().child(view),
            None => col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .id("title")
                        .role(Role::Heading)
                        .aria_level(1)
                        .aria_label(self.title.clone())
                        .title_large()
                        .truncate()
                        .text_color(on_bar)
                        .child(self.title),
                )
                .when_some(self.subtitle, |this, subtitle| {
                    this.child(
                        div()
                            .body_small()
                            .truncate()
                            .text_color(scheme.on_surface_variant)
                            .child(subtitle),
                    )
                }),
        };
        let bottom_inset = match keyboard {
            true => insets.effective().bottom,
            false => safe.bottom,
        };
        let has_bottom = self.bottom.is_some();
        let native_bar = cx.theme().has_server_bar() && !keyboard;
        // With nothing below it the content goes to the edge of the screen.
        let bleeds = !native_bar && !has_bottom && !keyboard;
        cx.theme()
            .foot
            .set(if bleeds { bottom_inset } else { px(0.) });
        col()
            .size_full()
            .bg(scheme.surface)
            .text_color(scheme.on_surface)
            .child(
                line()
                    .flex_none()
                    .w_full()
                    .bg(bar)
                    .pt(px(top))
                    .pl(safe.left + px(if self.back.is_some() { 4. } else { 16. }))
                    .pr(safe.right + px(4.))
                    .min_h(px(BAR + top))
                    .when_some(self.back, |this, icon| {
                        this.child(
                            IconButton::new("back", icon, "Back")
                                .color(on_bar)
                                // The click runs inside an update of the window, which back needs.
                                .on_click(|_, _, cx| {
                                    cx.defer(|cx| {
                                        crate::back(cx);
                                    });
                                }),
                        )
                    })
                    .child(title)
                    .children(self.actions),
            )
            .children(self.below_bar)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .pl(safe.left)
                    .pr(safe.right)
                    .children(self.body)
                    .when_some(self.fab, |this, fab| {
                        this.child(
                            div()
                                .absolute()
                                .right(safe.right + px(16.))
                                .bottom(px(16.))
                                .child(fab),
                        )
                    }),
            )
            .children(self.bottom)
            .when(!native_bar && !bleeds, |this| {
                this.child(
                    div()
                        .flex_none()
                        .h(bottom_inset)
                        .when(has_bottom, |this| this.bg(scheme.container)),
                )
            })
    }
}

/// Room for the system's gesture bar at the end of something that scrolls.
#[derive(IntoElement)]
pub struct Foot;

impl RenderOnce for Foot {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        div().flex_none().h(cx.theme().foot.get())
    }
}

/// A column that scrolls, no wider than reads well, and keeps the field that has the keyboard in
/// view.
pub fn form(
    id: &'static str,
    scroll: &ScrollHandle,
    children: impl IntoIterator<Item = AnyElement>,
) -> Stateful<Div> {
    let handle = scroll.clone();
    div()
        .id(id)
        .size_full()
        .overflow_y_scroll()
        .track_scroll(scroll)
        .child(
            col()
                .relative()
                .w_full()
                .max_w(px(READABLE))
                .mx_auto()
                .pt(px(8.))
                .pb(px(32.))
                .children(children)
                .child(Foot)
                .child(
                    canvas(
                        |_, _, _| {},
                        move |_, (), window, cx| {
                            let state = window.use_keyed_state("reveal", cx, |_, _| (None, px(0.)));
                            let height = handle.bounds().size.height;
                            let Some((focus, field)) = crate::shell::focused_field(cx) else {
                                return;
                            };
                            if !focus.is_focused(window) {
                                return;
                            }
                            let now = (Some(focus), height);
                            if *state.read(cx) == now {
                                return;
                            }
                            state.update(cx, |state, _| *state = now);
                            let view = handle.bounds();
                            let below = field.bottom() + px(40.) - view.bottom();
                            let above = view.top() + px(24.) - field.top();
                            let by = match below > px(0.) {
                                true => -below,
                                false => above.max(px(0.)),
                            };
                            if by != px(0.) {
                                handle.set_offset(handle.offset() + point(px(0.), by));
                                window.on_next_frame(|window, _| window.refresh());
                            }
                        },
                    )
                    .size(px(0.)),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::bar_top;

    const CAMERA: [f32; 4] = [190., 10., 222., 42.];

    #[test]
    fn a_short_title_goes_beside_the_camera() {
        assert_eq!(
            bar_top(42., 412., (16., 90.), 148., 64., &[CAMERA], 0.),
            12.
        );
    }

    #[test]
    fn a_long_title_goes_below_the_camera() {
        assert_eq!(
            bar_top(42., 412., (52., 200.), 148., 64., &[CAMERA], 0.),
            50.
        );
        assert_eq!(
            bar_top(42., 412., (16., 90.), 196., 64., &[CAMERA], 0.),
            50.
        );
    }

    #[test]
    fn without_a_known_cutout_the_inset_counts() {
        assert_eq!(bar_top(30., 412., (52., 300.), 48., 64., &[], 0.), 30.);
    }
}
