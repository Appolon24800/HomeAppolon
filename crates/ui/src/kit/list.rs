//! Lists in groups whose header stays at the top while the group passes under it.

use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, Element, ElementId, GlobalElementId,
    InspectorElementId, LayoutId, ListAlignment, ListState, Pixels, Position, Style, Window, div,
    list, point, px, relative, size,
};

use super::group_header;
use crate::theme::ActiveTheme as _;

/// A group: a header, unless the title is empty, and a number of rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub title: gpui::SharedString,
    pub rows: usize,
}

impl Section {
    pub fn new(title: impl Into<gpui::SharedString>, rows: usize) -> Self {
        Self {
            title: title.into(),
            rows,
        }
    }
    fn header(&self) -> usize {
        usize::from(!self.title.is_empty())
    }
    fn len(&self) -> usize {
        self.header() + self.rows
    }
}

/// What a page keeps for such a list: its groups and where it is scrolled to.
pub struct Sections {
    state: ListState,
    sections: Rc<Vec<Section>>,
}

impl Default for Sections {
    fn default() -> Self {
        Self {
            state: ListState::new(0, ListAlignment::Top, px(600.)),
            sections: Rc::default(),
        }
    }
}

impl Sections {
    /// Says what the list holds now. It stays where it is scrolled to.
    pub fn set(&mut self, sections: Vec<Section>) {
        if *self.sections == sections {
            self.state.remeasure();
            return;
        }
        let count = sections.iter().map(Section::len).sum();
        let top = self.state.logical_scroll_top();
        self.state.reset(count);
        self.state.scroll_to(top);
        self.sections = Rc::new(sections);
    }

    pub fn is_empty(&self) -> bool {
        self.sections.iter().all(|section| section.rows == 0)
    }

    /// Whether the list is scrolled to its top, for pull to refresh.
    pub fn at_top(&self) -> impl Fn() -> bool + use<> {
        let state = self.state.clone();
        move || {
            let top = state.logical_scroll_top();
            top.item_ix == 0 && top.offset_in_item <= px(0.)
        }
    }

    pub fn scroll_to_top(&self) {
        self.state.scroll_to(gpui::ListOffset::default());
    }

    /// Puts a group's header at the top.
    pub fn scroll_to_section(&self, section: usize) {
        self.state.scroll_to(gpui::ListOffset {
            item_ix: self.sections.iter().take(section).map(Section::len).sum(),
            offset_in_item: px(0.),
        });
    }

    /// The last row on screen as its group and place, to load more in time.
    pub fn on_scroll_near_end(&self, near: impl Fn(&mut Window, &mut App) + 'static) {
        self.state.set_scroll_handler(move |event, window, cx| {
            if event.visible_range.end + 10 >= event.count {
                near(window, cx);
            }
        });
    }
}

type Header = Rc<dyn Fn(usize, &mut Window, &mut App) -> AnyElement>;

/// Draws [`Sections`].
#[derive(IntoElement)]
pub struct SectionList {
    state: ListState,
    sections: Rc<Vec<Section>>,
    header: Option<Header>,
    row: Rc<dyn Fn(usize, usize, &mut Window, &mut App) -> AnyElement>,
}

impl SectionList {
    /// `row` draws one row from the index of its group and its own.
    pub fn new(
        sections: &Sections,
        row: impl Fn(usize, usize, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        Self {
            state: sections.state.clone(),
            sections: sections.sections.clone(),
            header: None,
            row: Rc::new(row),
        }
    }
    /// Draws the headers in place of the usual ones.
    pub fn header(
        mut self,
        header: impl Fn(usize, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        self.header = Some(Rc::new(header));
        self
    }
}

impl RenderOnce for SectionList {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let sections = self.sections;
        let header = self.header.unwrap_or_else(|| {
            let sections = sections.clone();
            Rc::new(move |index, _, cx| match sections.get(index) {
                Some(section) => group_header(section.title.clone(), cx).into_any_element(),
                None => div().into_any_element(),
            })
        });
        let draw = {
            let (sections, header, row) = (sections.clone(), header.clone(), self.row);
            move |mut item: usize, window: &mut Window, cx: &mut App| {
                for (index, section) in sections.iter().enumerate() {
                    if item < section.len() {
                        return match item.checked_sub(section.header()) {
                            Some(place) => row(index, place, window, cx),
                            None => header(index, window, cx),
                        };
                    }
                    item -= section.len();
                }
                div().into_any_element()
            }
        };
        div()
            .relative()
            .size_full()
            .child(
                list(self.state.clone(), draw)
                    .size_full()
                    .pb(cx.theme().foot.get()),
            )
            .child(Sticky {
                state: self.state,
                sections,
                header,
            })
    }
}

/// The header of the group at the top, pushed out by the next one.
struct Sticky {
    state: ListState,
    sections: Rc<Vec<Section>>,
    header: Header,
}

impl Sticky {
    /// The group at the top and the item where the next header is.
    fn current(&self) -> Option<(usize, Option<usize>)> {
        let top = self.state.logical_scroll_top();
        let mut start = 0;
        for (index, section) in self.sections.iter().enumerate() {
            let end = start + section.len();
            if top.item_ix < end {
                let scrolled = top.item_ix > start || top.offset_in_item > px(0.);
                let next = self
                    .sections
                    .get(index + 1)
                    .is_some_and(|next| next.header() == 1);
                return (scrolled && section.header() == 1).then_some((index, next.then_some(end)));
            }
            start = end;
        }
        None
    }
}

impl Element for Sticky {
    type RequestLayoutState = ();
    type PrepaintState = Option<AnyElement>;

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
        let mut style = Style {
            position: Position::Absolute,
            size: size(relative(1.).into(), relative(1.).into()),
            ..Style::default()
        };
        style.inset.top = px(0.).into();
        style.inset.left = px(0.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let (section, next) = self.current()?;
        let mut header = (self.header)(section, window, cx);
        let space = size(
            AvailableSpace::Definite(bounds.size.width),
            AvailableSpace::MinContent,
        );
        let height = header.layout_as_root(space, window, cx).height;
        let push = next
            .and_then(|next| self.state.bounds_for_item(next))
            .map_or(px(0.), |next| {
                (next.top() - bounds.top() - height).min(px(0.))
            });
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            header.prepaint_at(bounds.origin + point(px(0.), push), window, cx);
        });
        Some(header)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        header: &mut Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(header) = header {
            window.with_content_mask(Some(ContentMask { bounds }), |window| {
                header.paint(window, cx);
            });
        }
    }
}
