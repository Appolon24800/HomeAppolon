//! Pages in motion. A page that slides or shrinks looks the same in every frame, so it is drawn
//! once and only its picture moves, until something in it changes.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use gpui::{
    AnyElement, App, Bounds, Context, Corners, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayerFilter, LayoutId, Pixels, Point, Window, point, px,
};

/// How far the shadow of a page reaches past it.
const SHADOW: Pixels = px(52.);

/// Counts the changes of what pages read without watching it, such as pictures and loaded data.
/// A page that is not drawn again for every frame has to be once this moves on.
#[derive(Default)]
struct Changes(Cell<u64>);
impl gpui::Global for Changes {}

pub(crate) fn init(cx: &mut App) {
    cx.set_global(Changes::default());
}

pub(crate) fn changes(cx: &App) -> u64 {
    cx.global::<Changes>().0.get()
}

/// Says that pages in motion have to be drawn again.
pub(crate) fn changed(cx: &App) {
    let count = &cx.global::<Changes>().0;
    count.set(count.get() + 1);
}

/// Has every change of this entity count as one of the pages that read it.
pub(crate) fn announce<T: 'static>(cx: &mut Context<T>) {
    cx.observe_self(|_, cx| changed(cx)).detach();
}

/// Knows whether a page looks as it did in the frame before.
#[derive(Clone, Default)]
pub(crate) struct Picture(Rc<Cell<Seen>>);

#[derive(Clone, Copy, Default)]
struct Seen {
    /// What the renderer knows the picture by, and whether it has a shadow.
    name: Option<(u64, bool)>,
    /// Whether a view in it rendered in this frame.
    rendered: bool,
}

impl Picture {
    fn begin(&self) {
        let seen = self.0.get();
        self.0.set(Seen {
            rendered: false,
            ..seen
        });
    }

    /// Runs a step of the layout of the page.
    fn watch(&self, window: &mut Window, step: impl FnOnce(&mut Window)) {
        let before = window.views_rendered();
        step(window);
        if window.views_rendered() != before {
            self.0.set(Seen {
                name: None,
                rendered: true,
            });
        }
    }

    /// The name of the picture in this frame. `None` when the page was drawn anew.
    fn name(&self, shadow: bool) -> Option<u64> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let seen = self.0.get();
        if seen.rendered {
            return None;
        }
        let name = match seen.name {
            Some((name, had)) if had == shadow => name,
            _ => NEXT.fetch_add(1, Ordering::Relaxed),
        };
        self.0.set(Seen {
            name: Some((name, shadow)),
            ..seen
        });
        Some(name)
    }
}

/// Where a page is while pages change.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Place {
    pub shift: Point<Pixels>,
    pub scale: f32,
}

impl Place {
    pub const STILL: Self = Self {
        shift: point(px(0.), px(0.)),
        scale: 1.,
    };
}

/// Draws a page, whose views are cached while `place` says where it goes.
pub(crate) fn turned(
    picture: Picture,
    place: Option<Place>,
    shadow: bool,
    page: impl IntoElement,
) -> Turned {
    Turned {
        picture,
        place,
        shadow,
        page: page.into_any_element(),
    }
}

pub(crate) struct Turned {
    picture: Picture,
    place: Option<Place>,
    shadow: bool,
    page: AnyElement,
}

impl Element for Turned {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let page = &mut self.page;
        let mut layout = None;
        self.picture.begin();
        self.picture.watch(window, |window| {
            layout = Some(page.request_layout(window, cx));
        });
        let layout = layout.unwrap_or_else(|| window.request_layout(Default::default(), [], cx));
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let page = &mut self.page;
        self.picture.watch(window, |window| {
            page.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(place) = self.place else {
            return self.page.paint(window, cx);
        };
        let small = place.scale < 1.;
        let filter = LayerFilter {
            translate: Some(place.shift),
            scale: Some(place.scale),
            clip_corners: small,
            still: self.picture.name(self.shadow),
            ..LayerFilter::default()
        };
        let corners = match small {
            true => Corners::all(px(28.) * ((1. - place.scale) * 10.).min(1.)),
            false => Corners::default(),
        };
        let reach = if self.shadow { SHADOW } else { px(0.) };
        let page = &mut self.page;
        window.with_clipped_filter(bounds, filter, corners, 0., reach, |window| {
            page.paint(window, cx);
        });
    }
}
