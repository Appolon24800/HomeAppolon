//! What a screen reader needs beyond roles and labels.

use gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Pixels, Role, SharedString, Text, Window, accesskit,
};

/// Text a screen reader stops at. Plain text is only drawn. `id` tells it from its siblings.
pub fn said(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Text {
    Text::new(id.into(), text.into())
}

/// Hides what it holds from a screen reader while `quiet`, as a dialog does with the page below.
pub fn quiet(id: impl Into<ElementId>, quiet: bool, child: impl IntoElement) -> Quiet {
    Quiet {
        id: id.into(),
        quiet,
        child: child.into_any_element(),
    }
}

pub struct Quiet {
    id: ElementId,
    quiet: bool,
    child: AnyElement,
}

impl Element for Quiet {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn a11y_role(&self) -> Option<Role> {
        self.quiet.then_some(Role::Group)
    }

    fn write_a11y_info(&self, node: &mut accesskit::Node) {
        node.set_hidden();
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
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
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}
