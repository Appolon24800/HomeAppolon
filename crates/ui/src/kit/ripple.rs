use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, ContentMask, DispatchPhase, Element, ElementId, GlobalElementId, Hitbox,
    HitboxBehavior, Hsla, InspectorElementId, LayoutId, MouseButton, MouseDownEvent, Pixels, Point,
    Position, Style, Window, fill, point, px, relative, size,
};

use crate::theme::ActiveTheme as _;

const GROW: Duration = Duration::from_millis(225);
const FADE: Duration = Duration::from_millis(375);
const STRENGTH: f32 = 0.12;

/// The wave that answers a tap. Put it as the last child of a `relative()` element with an id.
/// A control with round corners passes their radius and gets a flash of its own shape, because
/// only rectangles can clip.
pub fn ripple(color: Hsla, radius: Option<Pixels>) -> Ripple {
    Ripple { color, radius }
}

pub struct Ripple {
    color: Hsla,
    radius: Option<Pixels>,
}

type Wave = Rc<Cell<Option<(Point<Pixels>, Instant)>>>;

impl Element for Ripple {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some("ripple".into())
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
        let mut style = Style {
            position: Position::Absolute,
            ..Style::default()
        };
        style.inset.left = px(0.).into();
        style.inset.top = px(0.).into();
        style.size = size(relative(1.).into(), relative(1.).into());
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) -> Hitbox {
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(id) = id else { return };
        let wave = window.with_element_state(id, |wave: Option<Wave>, _| {
            let wave = wave.unwrap_or_default();
            (wave.clone(), wave)
        });
        let view = window.current_view();
        window.on_mouse_event({
            let (wave, hitbox) = (wave.clone(), hitbox.clone());
            move |event: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble
                    && event.button == MouseButton::Left
                    && hitbox.is_hovered(window)
                {
                    wave.set(Some((event.position, Instant::now())));
                    cx.notify(view);
                }
            }
        });
        let Some((at, since)) = wave.get() else {
            return;
        };
        let elapsed = since.elapsed();
        if elapsed >= FADE || cx.reduce_motion() {
            wave.set(None);
            return;
        }
        // The wave of a page that another one covers stands still, so the page need not be drawn
        // again while it goes under.
        if cx.theme().on_top.get() {
            window.request_animation_frame();
        }
        let grown = (elapsed.as_secs_f32() / GROW.as_secs_f32()).min(1.);
        let gone = elapsed.as_secs_f32() / FADE.as_secs_f32();
        let color = self.color.opacity(STRENGTH * (1. - gone * gone));
        if let Some(radius) = self.radius {
            let radius = radius
                .min(bounds.size.height / 2.)
                .min(bounds.size.width / 2.);
            window.paint_quad(fill(bounds, color).corner_radii(radius));
            return;
        }
        let far = |from: Pixels, low: Pixels, high: Pixels| (from - low).max(high - from);
        let reach = px((far(at.x, bounds.left(), bounds.right()).as_f32())
            .hypot(far(at.y, bounds.top(), bounds.bottom()).as_f32()));
        let radius = reach * (0.2 + 0.8 * (1. - (1. - grown) * (1. - grown)));
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            let circle = Bounds::new(at - point(radius, radius), size(radius * 2., radius * 2.));
            window.paint_quad(fill(circle, color).corner_radii(radius));
        });
    }
}
