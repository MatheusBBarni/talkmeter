//! Tells screen readers when a button cannot be used.
//!
//! GPUI 0.3.0 has no `aria_disabled`, but it lets an element write its own node
//! of the accessibility tree. This one does it on top of a normal `div`.

use std::panic::Location;

use gpui::{
    A11ySubtreeBuilder, App, Bounds, ClickEvent, Div, Element, ElementId, GlobalElementId,
    InspectorElementId, LayoutId, Pixels, Role, Stateful, Window, accesskit::Node, prelude::*,
};

/// A button that may be disabled. Then it takes no clicks, from the mouse, the
/// keyboard or a screen reader.
pub struct Control {
    element: Stateful<Div>,
    disabled: bool,
}

impl Control {
    pub fn new(
        element: Stateful<Div>,
        disabled: bool,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            element: element.when(!disabled, |element| element.on_click(on_click)),
            disabled,
        }
    }
}

impl Element for Control {
    type RequestLayoutState = <Stateful<Div> as Element>::RequestLayoutState;
    type PrepaintState = <Stateful<Div> as Element>::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        // The builder methods of `div` have the same name as this one.
        Element::id(&self.element)
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        self.element.source_location()
    }

    fn a11y_role(&self) -> Option<Role> {
        self.element.a11y_role()
    }

    fn write_a11y_info(&self, node: &mut Node) {
        self.element.write_a11y_info(node);
        if self.disabled {
            node.set_disabled();
        }
    }

    fn a11y_synthetic_children(
        &mut self,
        prepaint: &mut Self::PrepaintState,
        builder: &mut A11ySubtreeBuilder,
    ) {
        Element::a11y_synthetic_children(&mut self.element, prepaint, builder);
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.element.request_layout(id, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.element
            .prepaint(id, inspector_id, bounds, layout, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.element
            .paint(id, inspector_id, bounds, layout, prepaint, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use gpui::div;

    use super::*;

    #[test]
    fn a_screen_reader_knows_when_a_button_is_disabled() {
        for disabled in [false, true] {
            let button = div().id("save").role(Role::Button).aria_label("Save");
            let mut node = Node::new(Role::Button);
            Control::new(button, disabled, |_, _, _| {}).write_a11y_info(&mut node);
            assert_eq!(node.label(), Some("Save"));
            assert_eq!(node.is_disabled(), disabled);
        }
    }
}
