use gpui::prelude::*;
use gpui::{Div, FontWeight, div, rems};

/// Material 3's type scale. Sizes are in rems, so Android's font scale applies to all of them.
pub trait Type: Styled + Sized {
    fn type_scale(self, size: f32, line: f32, weight: u16) -> Self {
        self.text_size(rems(size / 16.))
            .line_height(rems(line / 16.))
            .font_weight(FontWeight(f32::from(weight)))
    }
    fn headline_medium(self) -> Self {
        self.type_scale(28., 36., 400)
    }
    fn headline_small(self) -> Self {
        self.type_scale(24., 32., 400)
    }
    fn title_large(self) -> Self {
        self.type_scale(22., 28., 400)
    }
    fn title_medium(self) -> Self {
        self.type_scale(16., 24., 500)
    }
    fn title_small(self) -> Self {
        self.type_scale(14., 20., 500)
    }
    fn body_large(self) -> Self {
        self.type_scale(16., 24., 400)
    }
    fn body_medium(self) -> Self {
        self.type_scale(14., 20., 400)
    }
    fn body_small(self) -> Self {
        self.type_scale(12., 16., 400)
    }
    fn label_large(self) -> Self {
        self.type_scale(14., 20., 500)
    }
    fn label_medium(self) -> Self {
        self.type_scale(12., 16., 500)
    }
    fn label_small(self) -> Self {
        self.type_scale(11., 16., 500)
    }
}

impl<T: Styled> Type for T {}

/// Children side by side, centered on one line.
pub fn line() -> Div {
    div().flex().items_center()
}

/// Children below each other, as wide as the column.
pub fn col() -> Div {
    div().flex().flex_col()
}
