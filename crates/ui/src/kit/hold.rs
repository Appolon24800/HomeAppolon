//! A finger that stays on something, or a right click on the desktop.

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    App, ClickEvent, DispatchPhase, Div, HitboxBehavior, LongPressEvent, MouseButton,
    MouseClickEvent, MouseDownEvent, MouseUpEvent, Stateful, TouchPhase, Window, canvas,
};

/// Does `run` after a long press, with a short buzz. `on` has to be `relative()`.
pub fn held(
    on: Stateful<Div>,
    run: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let run = Rc::new(
        move |event: &ClickEvent, window: &mut Window, cx: &mut App| {
            crate::haptic(model::Haptic::LongPress, cx);
            run(event, window, cx);
        },
    );
    let pressed = run.clone();
    on.on_aux_click(move |event, window, cx| run(event, window, cx))
        .child(
            canvas(
                |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                move |_, hitbox, window, _| {
                    window.on_mouse_event(move |event: &LongPressEvent, phase, window, cx| {
                        let at = event.start_position;
                        if phase != DispatchPhase::Bubble
                            || event.phase != TouchPhase::Started
                            || !hitbox.is_hovered_at(at, window)
                        {
                            return;
                        }
                        // The gesture is taken, so the end of it is no tap.
                        window.prevent_default();
                        cx.stop_propagation();
                        let button = MouseButton::Right;
                        let down = MouseDownEvent {
                            button,
                            position: at,
                            ..Default::default()
                        };
                        let up = MouseUpEvent {
                            button,
                            position: at,
                            ..Default::default()
                        };
                        pressed(&ClickEvent::Mouse(MouseClickEvent { down, up }), window, cx);
                    });
                },
            )
            .absolute()
            .inset_0(),
        )
}
