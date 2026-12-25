//! The one view of the window: the stack of pages, what lies over them, and the way back.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    AnyElement, AnyView, App, Bounds, Context, DispatchPhase, Entity, FocusHandle, Global,
    HitboxBehavior, MouseButton, Pixels, Point, Role, SharedString, StyleRefinement, Subscription,
    Task, TouchDragEvent, TouchPhase, WeakEntity, Window, black, canvas, div, point, px,
};
use model::{BackGesture, Event, ServerId};

use crate::finger::Finger;
use crate::hub::EventHub;
use crate::kit::{Button, Icon, Type as _, col, line, quiet, ripple, said};
use crate::route::Route;
use crate::screens::hub::ServerBar;
use crate::theme::{ActiveTheme as _, Scheme, Theme, themed};
use crate::turn::{self, Picture, Place, turned};
use crate::{Services, prefs};

const ENTER: Duration = Duration::from_millis(300);
const LEAVE: Duration = Duration::from_millis(240);
const OVER_ENTER: Duration = Duration::from_millis(260);
const OVER_LEAVE: Duration = Duration::from_millis(200);
const TOAST: Duration = Duration::from_millis(4000);

/// A page. Its state lives as long as the page is in the stack.
pub trait Page: Render {
    /// Closes something inside the page, such as a selection. Answers whether there was anything.
    fn back(&mut self, _: &mut Context<Self>) -> bool {
        false
    }
    /// Whether [`Page::back`] would do something now.
    fn holds_back(&self, _: &App) -> bool {
        false
    }
}

/// A page without its type.
#[derive(Clone)]
pub struct PageHandle {
    view: AnyView,
    back: Rc<dyn Fn(&mut App) -> bool>,
    holds_back: Rc<dyn Fn(&App) -> bool>,
}

impl PageHandle {
    pub fn new<P: Page>(build: impl FnOnce(&mut Context<P>) -> P, cx: &mut App) -> Self {
        let page = cx.new(build);
        Self {
            view: page.clone().into(),
            back: Rc::new({
                let page = page.clone();
                move |cx| page.update(cx, |page, cx| page.back(cx))
            }),
            holds_back: Rc::new(move |cx| page.read(cx).holds_back(cx)),
        }
    }
}

struct Entry {
    id: usize,
    route: Route,
    page: PageHandle,
    /// The row of servers, for when it moves with the page.
    bar: Option<Entity<ServerBar>>,
    picture: Picture,
}

type Draw = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

enum Over {
    Sheet(Draw),
    Dialog(Draw),
    Menu {
        at: Point<Pixels>,
        items: Rc<Vec<MenuItem>>,
    },
}

struct Overlay {
    id: usize,
    over: Over,
    since: Instant,
    /// When it began to leave.
    leaving: Option<Instant>,
    /// How far a finger pulled a sheet down.
    pulled: Pixels,
}

/// One line of a menu.
pub struct MenuItem {
    label: SharedString,
    icon: Option<Icon>,
    checked: Option<bool>,
    danger: bool,
    disabled: bool,
    run: Rc<dyn Fn(&mut Window, &mut App)>,
}

impl MenuItem {
    pub fn new(
        label: impl Into<SharedString>,
        run: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            label: label.into(),
            icon: None,
            checked: None,
            danger: false,
            disabled: false,
            run: Rc::new(run),
        }
    }
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
    /// A choice out of several, or a setting that is on or off.
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

struct Toast {
    text: SharedString,
    action: Option<(SharedString, Rc<dyn Fn(&mut Window, &mut App)>)>,
    since: Instant,
    _timer: Task<()>,
}

enum Motion {
    /// The top page comes in from this side.
    Enter { since: Instant, up: bool },
    /// `entry` goes out, having already gone `from` of the way.
    Leave {
        since: Instant,
        entry: Box<Entry>,
        up: bool,
        from: f32,
        left: bool,
    },
}

/// A back gesture under way.
struct Preview {
    left: bool,
    progress: f32,
    finger: Finger,
    /// Whether the next frame looks the finger up.
    following: bool,
}

pub(crate) struct Root {
    stack: Vec<Entry>,
    /// The pages of servers the user switched away from.
    kept: HashMap<ServerId, Vec<Entry>>,
    overlays: Vec<Overlay>,
    toast: Option<Toast>,
    motion: Option<Motion>,
    preview: Option<Preview>,
    next_id: usize,
    held: Option<bool>,
    /// What [`turn::changes`] said when the pages were drawn last.
    changes: u64,
    focus: FocusHandle,
    _watch: Vec<Subscription>,
}

struct Shell(WeakEntity<Root>);
impl Global for Shell {}

#[derive(Default)]
struct Focused(std::cell::RefCell<Option<(FocusHandle, Bounds<Pixels>)>>);
impl Global for Focused {}

/// Where the field with the keyboard was last drawn.
pub(crate) fn note_focused_field(focus: FocusHandle, bounds: Bounds<Pixels>, cx: &App) {
    if let Some(focused) = cx.try_global::<Focused>() {
        focused.0.replace(Some((focus, bounds)));
    }
}

pub(crate) fn focused_field(cx: &App) -> Option<(FocusHandle, Bounds<Pixels>)> {
    cx.try_global::<Focused>()?.0.borrow().clone()
}

/// How long something has moved, by the refresh this frame is for. The time a frame happens to
/// begin at is not even.
fn elapsed(since: Instant, window: &Window) -> Duration {
    window.frame_time().saturating_duration_since(since)
}

fn eased(since: Instant, length: Duration, window: &Window, cx: &App) -> f32 {
    if cx.reduce_motion() {
        return 1.;
    }
    let share = (elapsed(since, window).as_secs_f32() / length.as_secs_f32()).min(1.);
    // Close to Material's fast out, slow in.
    let left = 1. - share;
    1. - left * left * left
}

impl Root {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.set_global(Focused::default());
        Theme::load(window.appearance(), cx);
        let hub = EventHub::entity(cx);
        let watch = vec![
            cx.observe_window_appearance(window, |_, window, cx| {
                Theme::load(window.appearance(), cx);
                cx.notify();
            }),
            cx.observe_window_bounds(window, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &hub,
                window,
                |this, _, event: &Event, window, cx| match event {
                    Event::Dashboard | Event::Settings => {
                        Theme::load(window.appearance(), cx);
                        cx.notify();
                    }
                    Event::Servers => this.drop_lost_servers(cx),
                    _ => {}
                },
            ),
        ];
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut this = Self {
            stack: Vec::new(),
            kept: HashMap::new(),
            overlays: Vec::new(),
            toast: None,
            motion: None,
            preview: None,
            next_id: 0,
            held: None,
            changes: 0,
            focus,
            _watch: watch,
        };
        let weak = cx.weak_entity();
        cx.set_global(Shell(weak));
        let mut pages = cx.global::<prefs::Prefs>().pages();
        let known = cx.global::<Services>().client.servers();
        pages.retain(|page| {
            page.server()
                .is_none_or(|id| known.iter().any(|server| server.id == *id))
        });
        if pages.first() != Some(&Route::Home) {
            pages.insert(0, Route::Home);
        }
        for route in pages {
            this.add(route, cx);
        }
        this
    }

    fn add(&mut self, route: Route, cx: &mut App) {
        self.next_id += 1;
        let page = route.build(cx);
        let server = route.server().filter(|_| route.has_server_bar()).cloned();
        self.stack.push(Entry {
            id: self.next_id,
            route,
            page,
            bar: server.map(|server| cx.new(|_| ServerBar(server))),
            picture: Picture::default(),
        });
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        let pages: Vec<_> = self.stack.iter().map(|entry| entry.route.clone()).collect();
        let shown = pages.last().and_then(Route::server).cloned();
        prefs::set_pages(pages, cx);
        EventHub::entity(cx).update(cx, |hub, cx| hub.show(shown, cx));
        cx.notify();
    }

    fn push(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        // A second tap while the page is on its way in.
        if self.stack.last().is_some_and(|top| top.route == route) {
            return;
        }
        self.overlays.clear();
        window.focus(&self.focus, cx);
        window.dismiss_virtual_keyboard();
        let up = matches!(route, Route::Login);
        self.add(route, cx);
        self.motion = Some(Motion::Enter {
            since: Instant::now(),
            up,
        });
        self.changed(cx);
    }

    fn pop(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.stack.len() < 2 {
            return false;
        }
        let Some(entry) = self.stack.pop() else {
            return false;
        };
        self.overlays.clear();
        window.focus(&self.focus, cx);
        window.dismiss_virtual_keyboard();
        let preview = self.preview.take();
        self.motion = Some(Motion::Leave {
            since: Instant::now(),
            up: matches!(entry.route, Route::Login),
            entry: Box::new(entry),
            from: preview.as_ref().map_or(0., |preview| preview.progress),
            left: preview.is_some_and(|preview| preview.left),
        });
        self.changed(cx);
        true
    }

    /// Back at the first page: the pages of the server on screen are kept for the next visit.
    fn home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.stack.len() < 2 {
            return;
        }
        let leaving = self.keep(cx);
        self.leave(leaving, window, cx);
    }

    fn leave(&mut self, entry: Option<Entry>, window: &mut Window, cx: &mut Context<Self>) {
        self.overlays.clear();
        window.focus(&self.focus, cx);
        window.dismiss_virtual_keyboard();
        self.motion = entry.map(|entry| Motion::Leave {
            since: Instant::now(),
            entry: Box::new(entry),
            up: false,
            from: 0.,
            left: false,
        });
        self.changed(cx);
    }

    /// Takes everything but the first page off the stack.
    fn keep(&mut self, _: &mut Context<Self>) -> Option<Entry> {
        let pages = self.stack.split_off(1);
        let last = pages.last().map(|entry| Entry {
            id: entry.id,
            route: entry.route.clone(),
            page: entry.page.clone(),
            bar: entry.bar.clone(),
            picture: entry.picture.clone(),
        });
        if let Some(server) = pages.iter().find_map(|entry| entry.route.server()).cloned() {
            // Not the settings or the list of servers opened from there: coming back would lead
            // to that page again, as if the tap on the server did nothing.
            let own = |entry: &Entry| entry.route.server() == Some(&server);
            let pages = pages.into_iter().filter(own).collect();
            self.kept.insert(server.clone(), pages);
        }
        last
    }

    fn open_server(&mut self, server: ServerId, window: &mut Window, cx: &mut Context<Self>) {
        let current = self
            .stack
            .last()
            .and_then(|top| top.route.server())
            .cloned();
        if current.as_ref() == Some(&server) {
            // The chip of the server on screen goes back to its first page.
            let hub = Route::Server { server };
            if let Some(place) = self.stack.iter().position(|entry| entry.route == hub)
                && place + 1 < self.stack.len()
            {
                let mut above = self.stack.split_off(place + 1);
                let last = above.pop();
                self.leave(last, window, cx);
            }
            return;
        }
        let from_home = self.stack.len() < 2;
        self.keep(cx);
        match self.kept.remove(&server) {
            Some(pages) => self.stack.extend(pages),
            None => self.add(Route::Server { server }, cx),
        }
        self.overlays.clear();
        window.focus(&self.focus, cx);
        self.motion = from_home.then(|| Motion::Enter {
            since: Instant::now(),
            up: false,
        });
        self.changed(cx);
    }

    /// A server was removed, here or by another page. Its pages have nothing left to show.
    fn drop_lost_servers(&mut self, cx: &mut Context<Self>) {
        let servers = cx.global::<Services>().client.servers();
        let known = |id: &ServerId| servers.iter().any(|server| server.id == *id);
        self.kept.retain(|id, _| known(id));
        let before = self.stack.len();
        self.stack.retain(|entry| {
            entry.route.server().is_none_or(&known)
                && !matches!(&entry.route, Route::ServerEdit { id: Some(id), .. } if !known(id))
        });
        if self.stack.len() != before {
            self.motion = None;
            self.overlays.clear();
        }
        self.changed(cx);
    }

    fn over(&mut self, over: Over, cx: &mut Context<Self>) {
        self.next_id += 1;
        self.overlays.push(Overlay {
            id: self.next_id,
            over,
            since: Instant::now(),
            leaving: None,
            pulled: px(0.),
        });
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(top) = self
            .overlays
            .iter_mut()
            .rev()
            .find(|overlay| overlay.leaving.is_none())
        else {
            return false;
        };
        top.leaving = Some(Instant::now());
        window.focus(&self.focus, cx);
        window.dismiss_virtual_keyboard();
        cx.notify();
        true
    }

    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // The first back while the keyboard is up belongs to the keyboard, which Android itself
        // closes. One that arrives here goes on.
        if self.close(window, cx) {
            self.preview = None;
            return true;
        }
        let Some(top) = self.stack.last() else {
            return false;
        };
        let back = top.page.back.clone();
        if back(cx) {
            self.preview = None;
            cx.notify();
            return true;
        }
        self.pop(window, cx)
    }

    fn gesture(&mut self, gesture: BackGesture, window: &mut Window, cx: &mut Context<Self>) {
        match gesture {
            BackGesture::Started { right_edge } => {
                self.preview = Some(Preview {
                    left: right_edge,
                    progress: 0.,
                    finger: Finger::default(),
                    following: false,
                });
            }
            BackGesture::Moved { progress, time } => {
                if let Some(preview) = &mut self.preview {
                    preview.finger.report(time, progress);
                    self.follow(window, cx);
                }
                return;
            }
            BackGesture::Cancelled => self.preview = None,
        }
        cx.notify();
    }

    /// Moves the preview to where the finger is in the next frame, and goes on for as long as the
    /// finger moves.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(preview) = &mut self.preview else {
            return;
        };
        if !preview.finger.is_behind() || std::mem::replace(&mut preview.following, true) {
            return;
        }
        cx.on_next_frame(window, |this, window, cx| {
            let Some(preview) = &mut this.preview else {
                return;
            };
            preview.following = false;
            if let Some(progress) = preview.finger.at(window.frame_time()) {
                preview.progress = progress;
                cx.notify();
                this.follow(window, cx);
            }
        });
    }

    fn toast(
        &mut self,
        text: SharedString,
        action: Option<(SharedString, Rc<dyn Fn(&mut Window, &mut App)>)>,
        cx: &mut Context<Self>,
    ) {
        let length = if action.is_some() { TOAST * 2 } else { TOAST };
        self.toast = Some(Toast {
            text,
            action,
            since: Instant::now(),
            _timer: cx.spawn(async move |this, cx| {
                cx.background_executor().timer(length).await;
                this.update(cx, |this, cx| {
                    this.toast = None;
                    cx.notify();
                })
                .ok();
            }),
        });
        cx.notify();
    }

    /// Tells the host what it needs to know of this frame, when it changed.
    fn tell_host(&mut self, cx: &mut Context<Self>) {
        let platform = cx.global::<Services>().platform.clone();
        let held = self.stack.len() > 1
            || self
                .overlays
                .iter()
                .any(|overlay| overlay.leaving.is_none())
            || self
                .stack
                .last()
                .is_some_and(|top| (top.page.holds_back.clone())(cx));
        if self.held != Some(held) {
            self.held = Some(held);
            platform.hold_back(held);
        }
    }

    fn draw_overlay(
        overlay: &Overlay,
        weak: WeakEntity<Self>,
        scheme: &Arc<Scheme>,
        gesture: f32,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let id = overlay.id;
        let shown = match overlay.leaving {
            Some(since) => 1. - eased(since, OVER_LEAVE, window, cx),
            None => eased(overlay.since, OVER_ENTER, window, cx),
        };
        if shown < 1. {
            window.request_animation_frame();
        }
        let viewport = window.viewport_size();
        let insets = crate::insets(window);
        let edges = insets.effective();
        let scrim = div()
            .id(("scrim", id))
            .role(Role::Button)
            .aria_label("Close")
            .absolute()
            .inset_0()
            .occlude()
            .on_click(|_, _, cx| close(cx));
        let inside = |surface: gpui::Hsla| {
            let mut inside = (**scheme).clone();
            inside.surface = surface;
            Arc::new(inside)
        };
        match &overlay.over {
            Over::Sheet(draw) => {
                let pulled = overlay.pulled + px(gesture * 80.);
                let lift = scheme.container_low;
                let draw = draw.clone();
                let room = viewport.height - insets.safe_area.top - px(48.) - insets.ime.bottom;
                div()
                    .absolute()
                    .inset_0()
                    .child(scrim.bg(black().opacity(0.45 * shown)))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .flex()
                            .justify_center()
                            .child(themed(
                                inside(lift),
                                Lazily(Some(Box::new(move |window, cx| {
                                    col()
                                        .id(("sheet", id))
                                        .role(Role::Dialog)
                                        .occlude()
                                        .relative()
                                        .w_full()
                                        .max_w(px(640.))
                                        .max_h(room.max(px(160.)))
                                        .rounded_t(px(28.))
                                        .bg(lift)
                                        .text_color(cx.scheme().on_surface)
                                        .pb(edges.bottom.max(px(16.)))
                                        .child(handle(weak, id, cx))
                                        .child(
                                            div()
                                                .id("sheet-body")
                                                .flex_1()
                                                .min_h_0()
                                                .overflow_y_scroll()
                                                .child(draw(window, cx)),
                                        )
                                        .with_slide(shown, pulled)
                                        .into_any_element()
                                }))),
                            )),
                    )
                    .into_any_element()
            }
            Over::Dialog(draw) => {
                let lift = scheme.container_high;
                let draw = draw.clone();
                div()
                    .absolute()
                    .inset_0()
                    .child(scrim.bg(black().opacity(0.45 * shown)))
                    .child(
                        div()
                            .absolute()
                            .top(edges.top)
                            .left_0()
                            .right_0()
                            .bottom(edges.bottom)
                            .flex()
                            .items_center()
                            .justify_center()
                            .p(px(24.))
                            .child(themed(
                                inside(lift),
                                Lazily(Some(Box::new(move |window, cx| {
                                    col()
                                        .id(("dialog", id))
                                        .role(Role::Dialog)
                                        .occlude()
                                        .w_full()
                                        .max_w(px(420.))
                                        .max_h_full()
                                        .rounded(px(28.))
                                        .bg(lift)
                                        .text_color(cx.scheme().on_surface)
                                        .opacity(shown)
                                        .child(draw(window, cx))
                                        .into_any_element()
                                }))),
                            )),
                    )
                    .into_any_element()
            }
            Over::Menu { at, items } => {
                let (at, items) = (*at, items.clone());
                let lift = scheme.container;
                let right = at.x > viewport.width / 2.;
                let up = at.y > viewport.height * 0.6;
                let room = match up {
                    true => at.y - edges.top,
                    false => viewport.height - at.y - edges.bottom,
                } - px(16.);
                div()
                    .absolute()
                    .inset_0()
                    .child(scrim)
                    .child(themed(
                        inside(lift),
                        Lazily(Some(Box::new(move |_, cx| {
                            menu_panel(items, id, cx)
                                .absolute()
                                .max_h(room.max(px(120.)))
                                .max_w(viewport.width - px(16.))
                                .map(|this| match right {
                                    true => {
                                        this.right((viewport.width - at.x - px(24.)).max(px(8.)))
                                    }
                                    false => this.left((at.x - px(24.)).max(px(8.))),
                                })
                                .map(|this| match up {
                                    true => this.bottom(viewport.height - at.y - px(8.)),
                                    false => this.top((at.y - px(8.)).max(edges.top)),
                                })
                                .opacity(shown)
                                .into_any_element()
                        }))),
                    ))
                    .into_any_element()
            }
        }
    }

    fn draw_toast(
        toast: &Toast,
        scheme: &Scheme,
        above: Pixels,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let shown = eased(toast.since, Duration::from_millis(200), window, cx);
        if shown < 1. {
            window.request_animation_frame();
        }
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom(above + px(12.))
            .flex()
            .justify_center()
            .px(px(12.))
            .child(
                line()
                    .id("toast")
                    .role(Role::Alert)
                    .aria_label(toast.text.clone())
                    .occlude()
                    .min_h(px(48.))
                    .max_w(px(600.))
                    .min_w_0()
                    .pl(px(16.))
                    .pr(px(if toast.action.is_some() { 4. } else { 16. }))
                    .rounded(px(8.))
                    .shadow_md()
                    .opacity(shown)
                    .bg(scheme.inverse_surface)
                    .text_color(scheme.inverse_on_surface)
                    .body_medium()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .py(px(8.))
                            .line_clamp(4)
                            .child(toast.text.clone()),
                    )
                    .when_some(toast.action.clone(), |this, (label, run)| {
                        this.child(
                            line()
                                .id("toast-action")
                                .role(Role::Button)
                                .aria_label(label.clone())
                                .flex_none()
                                .h(px(48.))
                                .px(px(12.))
                                .cursor_pointer()
                                .label_large()
                                .text_color(scheme.inverse_primary)
                                .on_click(move |_, window, cx| {
                                    with_root(cx, |root, cx| {
                                        root.toast = None;
                                        cx.notify();
                                    });
                                    run(window, cx);
                                })
                                .child(label),
                        )
                    }),
            )
            .into_any_element()
    }
}

/// Builds an element while it is laid out, so it takes the colors around it.
#[derive(IntoElement)]
struct Lazily(Option<Box<dyn FnOnce(&mut Window, &mut App) -> AnyElement>>);

impl RenderOnce for Lazily {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        match self.0 {
            Some(build) => build(window, cx),
            None => gpui::Empty.into_any_element(),
        }
    }
}

trait Slide: Styled + Sized {
    /// Moves a sheet by how much of it shows and by what a finger pulled.
    fn with_slide(self, shown: f32, pulled: Pixels) -> Self {
        self.opacity(shown.min(1.) * 4.)
            .layer_translate(point(px(0.), pulled + px(320.) * (1. - shown)))
    }
}
impl<T: Styled> Slide for T {}

/// The short bar at the top of a sheet, which a finger can pull down.
fn handle(root: WeakEntity<Root>, id: usize, cx: &App) -> impl IntoElement {
    let color = cx.scheme().on_surface_variant.opacity(0.4);
    div()
        .relative()
        .flex_none()
        .flex()
        .justify_center()
        .items_center()
        .w_full()
        .h(px(36.))
        .child(div().w(px(32.)).h(px(4.)).rounded_full().bg(color))
        .child(
            canvas(
                |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                move |_, hitbox, window, _| {
                    window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                        if phase != DispatchPhase::Bubble {
                            return;
                        }
                        if event.phase == TouchPhase::Started {
                            if hitbox.is_hovered_at(event.start_position, window) {
                                window.prevent_default();
                            }
                            return;
                        }
                        let by = (event.position.y - event.start_position.y).max(px(0.));
                        root.update(cx, |root, cx| {
                            let Some(sheet) =
                                root.overlays.iter_mut().find(|overlay| overlay.id == id)
                            else {
                                return;
                            };
                            match event.phase {
                                TouchPhase::Moved => sheet.pulled = by,
                                _ if by > px(96.) => {
                                    root.close(window, cx);
                                }
                                _ => sheet.pulled = px(0.),
                            }
                            cx.notify();
                        })
                        .ok();
                    });
                },
            )
            .absolute()
            .inset_0(),
        )
}

fn menu_panel(items: Rc<Vec<MenuItem>>, id: usize, cx: &App) -> gpui::Stateful<gpui::Div> {
    let scheme = cx.scheme();
    let marked = items.iter().any(|item| item.checked.is_some());
    col()
        .id(("menu", id))
        .role(Role::Menu)
        .occlude()
        .min_w(px(180.))
        .py(px(8.))
        .rounded(px(12.))
        .shadow_md()
        .bg(scheme.surface)
        .overflow_y_scroll()
        .children(items.iter().enumerate().map(|(index, item)| {
            let color = match item.danger {
                true => scheme.error,
                false => scheme.on_surface,
            };
            let run = item.run.clone();
            line()
                .id(index)
                .role(Role::MenuItem)
                .aria_label(item.label.clone())
                .when_some(item.checked, |this, on| this.aria_selected(on))
                .relative()
                .flex_none()
                .min_h(px(48.))
                .gap(px(12.))
                .px(px(16.))
                .body_large()
                .text_color(color)
                .when(item.disabled, |this| this.opacity(0.38))
                .when(!item.disabled, |this| {
                    this.cursor_pointer().on_click(move |_, window, cx| {
                        close(cx);
                        run(window, cx);
                    })
                })
                .when(marked, |this| {
                    this.child(match item.checked {
                        Some(true) => Icon::Check
                            .sized(px(20.), scheme.primary)
                            .into_any_element(),
                        _ => div().w(px(20.)).into_any_element(),
                    })
                })
                .when_some(item.icon, |this, icon| {
                    this.child(icon.sized(
                        px(20.),
                        if item.danger {
                            color
                        } else {
                            scheme.on_surface_variant
                        },
                    ))
                })
                .child(div().min_w_0().child(item.label.clone()))
                .child(ripple(color, None))
        }))
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.set_rem_size(px(16. * cx.theme().font_scale));
        self.overlays.retain(|overlay| {
            overlay
                .leaving
                .is_none_or(|since| elapsed(since, window) < OVER_LEAVE)
        });
        self.tell_host(cx);
        let finished = match &self.motion {
            Some(Motion::Enter { since, .. }) => elapsed(*since, window) >= ENTER,
            Some(Motion::Leave { since, .. }) => elapsed(*since, window) >= LEAVE,
            None => false,
        };
        if finished || cx.reduce_motion() {
            self.motion = None;
        }
        if self.motion.is_some() {
            window.request_animation_frame();
        }
        let width = window.viewport_size().width;
        let height = window.viewport_size().height;
        let pulls_overlay = self
            .overlays
            .iter()
            .any(|overlay| overlay.leaving.is_none());
        let preview = match &self.preview {
            Some(preview)
                if !pulls_overlay
                    && self.stack.len() > 1
                    && !self
                        .stack
                        .last()
                        .is_some_and(|top| (top.page.holds_back.clone())(cx)) =>
            {
                Some((preview.progress, preview.left))
            }
            _ => None,
        };
        let count = self.stack.len();
        // What is on screen, from the back: the page, how far it is moved, and how much smaller.
        struct Shown<'a> {
            entry: &'a Entry,
            shift: Point<Pixels>,
            scale: f32,
            dim: f32,
        }
        let still = Place::STILL.shift;
        let mut shown = Vec::with_capacity(2);
        let base = |entry, dim| Shown {
            entry,
            shift: still,
            scale: 1.,
            dim,
        };
        // Android's own preview: the page shrinks to nine tenths and moves toward the edge.
        let previewed = |entry, progress: f32, left: bool| Shown {
            entry,
            shift: point(
                width * 0.05 * progress * if left { -1. } else { 1. },
                px(0.),
            ),
            scale: 1. - 0.1 * progress,
            dim: 0.,
        };
        match (&self.motion, preview) {
            (Some(Motion::Enter { since, up }), _) => {
                let left = 1. - eased(*since, ENTER, window, cx);
                if count > 1 {
                    shown.push(base(&self.stack[count - 2], 0.3 * (1. - left)));
                }
                if let Some(entry) = self.stack.last() {
                    shown.push(Shown {
                        entry,
                        shift: match up {
                            true => point(px(0.), height * left),
                            false => point(width * left, px(0.)),
                        },
                        scale: 1.,
                        dim: 0.,
                    });
                }
            }
            (
                Some(Motion::Leave {
                    since,
                    entry,
                    up,
                    from,
                    left,
                }),
                _,
            ) => {
                let gone = eased(*since, LEAVE, window, cx);
                if let Some(entry) = self.stack.last() {
                    shown.push(base(entry, 0.3 * (1. - gone)));
                }
                let start = previewed(entry, *from, *left);
                let side = if *left { -1. } else { 1. };
                shown.push(Shown {
                    shift: match up {
                        true => point(px(0.), height * gone),
                        false => point(
                            start.shift.x + (width * side - start.shift.x) * gone,
                            px(0.),
                        ),
                    },
                    ..start
                });
            }
            (None, Some((progress, left))) => {
                shown.push(base(&self.stack[count - 2], 0.3 * (1. - progress * 0.5)));
                shown.push(previewed(&self.stack[count - 1], progress, left));
            }
            (None, None) => shown.extend(self.stack.last().map(|entry| base(entry, 0.))),
        }
        let keyboard = crate::insets(window).ime.bottom > px(0.);
        // The row of servers stays put while pages above it change.
        let shared_bar = !keyboard && shown.iter().all(|page| page.entry.route.has_server_bar());
        let top_route = self
            .stack
            .last()
            .map_or(Route::Home, |entry| entry.route.clone());
        let scheme = cx.scheme();
        let safe_bottom = crate::insets(window).safe_area.bottom;
        let bar = |route: &Route| {
            let server = route.server().cloned();
            themed(
                scheme.clone(),
                Lazily(Some(Box::new(move |window, cx| {
                    crate::screens::hub::server_bar(server, window, cx).into_any_element()
                }))),
            )
        };
        let last = shown.len().saturating_sub(1);
        let turning = self.motion.is_some() || preview.is_some();
        // While something moves over or with a page, the page is drawn again only when it
        // changed. At rest each frame draws it, as pages do not watch all they read.
        let kept = turning
            || self.preview.is_some()
            || self.overlays.iter().any(|overlay| {
                overlay.leaving.is_some()
                    || overlay.pulled > px(0.)
                    || elapsed(overlay.since, window) < OVER_ENTER
            });
        let changes = turn::changes(cx);
        let stale = std::mem::replace(&mut self.changes, changes) != changes;
        let keep = |view: AnyView| match kept {
            true => view
                .cached(StyleRefinement::default().size_full())
                .stale(stale)
                .into_any_element(),
            false => view.into_any_element(),
        };
        let pages: Vec<_> = shown
            .into_iter()
            .enumerate()
            .map(|(place, page)| {
                let route = &page.entry.route;
                let moved = page.shift != still || page.scale < 1.;
                let id = page.entry.id;
                let lifted = moved && place == last;
                let content = col()
                    .size_full()
                    .when(lifted, |this| this.shadow_lg())
                    .child(
                        div().flex_1().min_h_0().w_full().child(
                            themed(scheme.clone(), keep(page.entry.page.view.clone()))
                                .server_bar(route.has_server_bar())
                                .on_top(place == last),
                        ),
                    )
                    .when(!shared_bar && !keyboard, |this| {
                        this.children(page.entry.bar.clone().map(|bar| {
                            // Large text can need a higher row, which only drawing it tells.
                            let known = cx.theme().font_scale <= 1.3;
                            let height = px(56.) + safe_bottom;
                            div()
                                .flex_none()
                                .w_full()
                                .when(known, |this| this.h(height))
                                .child(themed(
                                    scheme.clone(),
                                    match known {
                                        true => keep(bar.into()),
                                        false => bar.into_any_element(),
                                    },
                                ))
                        }))
                    });
                let place_now = turning.then_some(Place {
                    shift: page.shift,
                    scale: page.scale,
                });
                div()
                    .id(("page", page.entry.id))
                    .absolute()
                    .inset_0()
                    .child(turned(
                        page.entry.picture.clone(),
                        place_now,
                        lifted,
                        content,
                    ))
                    .when(page.dim > 0., |this| {
                        this.child(
                            div()
                                .absolute()
                                .inset_0()
                                .occlude()
                                .bg(black().opacity(page.dim)),
                        )
                    })
                    .map(|this| quiet(("read page", id), pulls_overlay || place != last, this))
            })
            .collect();
        let weak = cx.weak_entity();
        let gesture = self
            .preview
            .as_ref()
            .filter(|_| pulls_overlay)
            .map_or(0., |preview| preview.progress);
        let top_overlay = self.overlays.len().saturating_sub(1);
        let overlays: Vec<_> = self
            .overlays
            .iter()
            .enumerate()
            .map(|(place, overlay)| {
                let gesture = if place == top_overlay { gesture } else { 0. };
                let drawn = Self::draw_overlay(overlay, weak.clone(), &scheme, gesture, window, cx);
                quiet(("read overlay", overlay.id), place != top_overlay, drawn)
            })
            .collect();
        let insets = crate::insets(window).effective();
        let above = match shared_bar {
            true => insets.bottom + px(56.),
            false => insets.bottom,
        };
        let toast = self
            .toast
            .as_ref()
            .map(|toast| Self::draw_toast(toast, &scheme, above, window, cx));
        col()
            .id("root")
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .font_family(crate::font_family())
            .bg(scheme.surface)
            .text_color(scheme.on_surface)
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" && this.back(window, cx) {
                    cx.stop_propagation();
                }
            }))
            // A tap beside a field puts the keyboard away.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if !this.focus.is_focused(window) {
                        window.focus(&this.focus, cx);
                        window.dismiss_virtual_keyboard();
                    }
                }),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .children(pages),
            )
            .when(shared_bar, |this| {
                this.child(quiet("read bar", pulls_overlay, bar(&top_route)))
            })
            .children(overlays)
            .children(toast)
    }
}

fn with_root<R>(cx: &mut App, run: impl FnOnce(&mut Root, &mut Context<Root>) -> R) -> Option<R> {
    let root = cx.try_global::<Shell>()?.0.clone();
    root.update(cx, run).ok()
}

/// Runs `run` with the shell and its window, right after the current update.
fn later(cx: &mut App, run: impl FnOnce(&mut Root, &mut Window, &mut Context<Root>) + 'static) {
    cx.defer(move |cx| {
        in_window(cx, run);
    });
}

fn in_window<R>(
    cx: &mut App,
    run: impl FnOnce(&mut Root, &mut Window, &mut Context<Root>) -> R,
) -> Option<R> {
    let window = *cx.windows().first()?;
    let root = cx.try_global::<Shell>()?.0.upgrade()?;
    window
        .update(cx, |_, window, cx| {
            root.update(cx, |root, cx| run(root, window, cx))
        })
        .ok()
}

/// Opens a page over the one on screen.
pub fn open(route: Route, cx: &mut App) {
    later(cx, move |root, window, cx| root.push(route, window, cx));
}

/// Leaves the page on top.
pub fn pop(cx: &mut App) {
    later(cx, |root, window, cx| {
        root.pop(window, cx);
    });
}

/// Leaves the page on top after its work is done, and with it the page that offered what to add.
pub fn finish(cx: &mut App) {
    later(cx, |root, window, cx| {
        while let [.., below, _] = root.stack.as_slice()
            && below.route.is_choice()
        {
            root.stack.remove(root.stack.len() - 2);
        }
        root.pop(window, cx);
    });
}

/// Goes back to the dashboard.
pub fn go_home(cx: &mut App) {
    later(cx, |root, window, cx| root.home(window, cx));
}

/// Shows a server where the user left it.
pub fn open_server(server: ServerId, cx: &mut App) {
    later(cx, move |root, window, cx| {
        root.open_server(server, window, cx)
    });
}

/// Shows a sheet at the bottom. `draw` runs for every frame, so it reads the page's own state.
pub fn sheet(draw: impl Fn(&mut Window, &mut App) -> AnyElement + 'static, cx: &mut App) {
    let draw = Rc::new(draw);
    later(cx, move |root, _, cx| root.over(Over::Sheet(draw), cx));
}

/// Shows a dialog. [`confirm`] and [`dialog_frame`] cover the usual ones.
pub fn dialog(draw: impl Fn(&mut Window, &mut App) -> AnyElement + 'static, cx: &mut App) {
    let draw = Rc::new(draw);
    later(cx, move |root, _, cx| root.over(Over::Dialog(draw), cx));
}

/// The title, body and buttons of a dialog.
pub fn dialog_frame(
    title: impl Into<SharedString>,
    body: impl IntoElement,
    buttons: impl IntoIterator<Item = Button>,
    cx: &App,
) -> AnyElement {
    let (scheme, title) = (cx.scheme(), title.into());
    col()
        .min_h_0()
        .p(px(24.))
        .gap(px(16.))
        .child(
            div()
                .id("dialog-title")
                .role(Role::Heading)
                .aria_label(title.clone())
                .headline_small()
                .text_color(scheme.on_surface)
                .child(title),
        )
        .child(
            div()
                .id("dialog-body")
                .min_h_0()
                .overflow_y_scroll()
                .body_medium()
                .text_color(scheme.on_surface_variant)
                .child(body),
        )
        .child(
            line()
                .flex_none()
                .flex_wrap()
                .justify_end()
                .gap(px(8.))
                .mb(px(-8.))
                .children(buttons),
        )
        .into_any_element()
}

/// Asks before something that cannot be taken back.
pub fn confirm(
    title: impl Into<SharedString>,
    text: impl Into<SharedString>,
    action: impl Into<SharedString>,
    run: impl Fn(&mut Window, &mut App) + 'static,
    cx: &mut App,
) {
    let (title, text, action, run) = (title.into(), text.into(), action.into(), Rc::new(run));
    dialog(
        move |_, cx| {
            let run = run.clone();
            dialog_frame(
                title.clone(),
                div().child(said("text", text.clone())),
                [
                    Button::text("cancel", "Cancel").on_click(|_, _, cx| close(cx)),
                    Button::text("confirm", action.clone())
                        .danger(true)
                        .on_click(move |_, window, cx| {
                            close(cx);
                            run(window, cx);
                        }),
                ],
                cx,
            )
        },
        cx,
    );
}

/// Shows a menu at a finger.
pub fn menu(at: Point<Pixels>, items: Vec<MenuItem>, cx: &mut App) {
    let items = Rc::new(items);
    later(cx, move |root, _, cx| {
        root.over(Over::Menu { at, items }, cx)
    });
}

/// Closes the sheet, dialog or menu on top.
pub fn close(cx: &mut App) {
    later(cx, |root, window, cx| {
        root.close(window, cx);
    });
}

/// A short message at the bottom.
pub fn toast(text: impl Into<SharedString>, cx: &mut App) {
    let text = text.into();
    later(cx, move |root, _, cx| root.toast(text, None, cx));
}

/// A message with one thing to do about it.
pub fn toast_with(
    text: impl Into<SharedString>,
    label: impl Into<SharedString>,
    run: impl Fn(&mut Window, &mut App) + 'static,
    cx: &mut App,
) {
    let (text, label) = (text.into(), label.into());
    let run: Rc<dyn Fn(&mut Window, &mut App)> = Rc::new(run);
    later(cx, move |root, _, cx| {
        root.toast(text, Some((label, run)), cx)
    });
}

pub(crate) fn back(cx: &mut App) -> bool {
    in_window(cx, |root, window, cx| root.back(window, cx)).unwrap_or(false)
}

pub(crate) fn back_gesture(gesture: BackGesture, cx: &mut App) {
    in_window(cx, |root, window, cx| root.gesture(gesture, window, cx));
}

pub(crate) fn system_changed(cx: &mut App) {
    in_window(cx, |_, window, cx| {
        Theme::load(window.appearance(), cx);
        cx.notify();
    });
}

/// The page on top, when it is a `P`.
#[cfg(test)]
pub fn top<P: 'static>(cx: &mut App) -> Option<gpui::Entity<P>> {
    with_root(cx, |root, _| {
        let top = root.stack.last()?.page.view.clone();
        top.downcast::<P>().ok()
    })
    .flatten()
}

/// The routes on the stack, for tests and the preview.
pub fn routes(cx: &mut App) -> Vec<Route> {
    with_root(cx, |root, _| {
        root.stack.iter().map(|entry| entry.route.clone()).collect()
    })
    .unwrap_or_default()
}
