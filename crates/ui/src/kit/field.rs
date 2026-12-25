//! A Material text field: the system keyboard with composition, selection by finger, the
//! clipboard, and text that may be hidden.

use std::ops::Range;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    App, Autocapitalize, Bounds, ClipboardItem, Context, CursorStyle, DispatchPhase, Element,
    ElementId, ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle,
    Focusable, GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId, KeyBinding,
    LayoutId, LongPressEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, Role, ShapedLine, SharedString, Style, Subscription, Task, TextInputAction,
    TextInputConfiguration, TextRun, TouchPhase, UTF16Selection, UnderlineStyle, Window, actions,
    deferred, div, fill, point, px, relative, size,
};
use unicode_segmentation::UnicodeSegmentation as _;

use super::{Icon, IconButton, Type as _, col, line, ripple};
use crate::theme::ActiveTheme as _;

actions!(
    field,
    [
        Backspace,
        Delete,
        DeleteWord,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        SelectAll,
        Home,
        End,
        Paste,
        Cut,
        Copy,
        Submit,
        NextField,
        PreviousField
    ]
);

pub(crate) fn bind_keys(cx: &mut App) {
    const FIELD: Option<&str> = Some("TextField");
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, FIELD),
        KeyBinding::new("delete", Delete, FIELD),
        KeyBinding::new("ctrl-backspace", DeleteWord, FIELD),
        KeyBinding::new("left", Left, FIELD),
        KeyBinding::new("right", Right, FIELD),
        KeyBinding::new("shift-left", SelectLeft, FIELD),
        KeyBinding::new("shift-right", SelectRight, FIELD),
        KeyBinding::new("ctrl-a", SelectAll, FIELD),
        KeyBinding::new("home", Home, FIELD),
        KeyBinding::new("end", End, FIELD),
        KeyBinding::new("ctrl-v", Paste, FIELD),
        KeyBinding::new("ctrl-c", Copy, FIELD),
        KeyBinding::new("ctrl-x", Cut, FIELD),
        KeyBinding::new("enter", Submit, FIELD),
        KeyBinding::new("tab", NextField, FIELD),
        KeyBinding::new("shift-tab", PreviousField, FIELD),
    ]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldEvent {
    Changed,
    /// The confirm key of the keyboard.
    Submit,
}

/// What a field takes, which decides the help the keyboard gives.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Keyboard {
    #[default]
    Text,
    /// Addresses, keys and paths: no corrections.
    Plain,
    /// Digits, one point and a leading minus.
    Number,
    Search,
}

pub struct TextField {
    focus: FocusHandle,
    label: SharedString,
    placeholder: SharedString,
    support: SharedString,
    error: Option<SharedString>,
    leading: Option<Icon>,
    keyboard: Keyboard,
    /// Without a box, for a top bar.
    bare: bool,
    secret: bool,
    shown: bool,
    disabled: bool,
    autofocus: bool,
    content: String,
    selected: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    /// The line as it was last drawn, for finding the letter under a finger.
    drawn: Option<(ShapedLine, Bounds<Pixels>, Pixels)>,
    scroll: Pixels,
    selecting: bool,
    /// The word a long press chose, which stays selected as the finger moves on.
    picked: Range<usize>,
    tools: bool,
    blink: bool,
    blinking: Option<Task<()>>,
    focus_watch: Vec<Subscription>,
}

impl EventEmitter<FieldEvent> for TextField {}

impl TextField {
    pub fn new(label: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle().tab_stop(true),
            label: label.into(),
            placeholder: SharedString::default(),
            support: SharedString::default(),
            error: None,
            leading: None,
            keyboard: Keyboard::Text,
            bare: false,
            secret: false,
            shown: false,
            disabled: false,
            autofocus: false,
            content: String::new(),
            selected: 0..0,
            reversed: false,
            marked: None,
            drawn: None,
            scroll: px(0.),
            selecting: false,
            picked: 0..0,
            tools: false,
            blink: true,
            blinking: None,
            focus_watch: Vec::new(),
        }
    }
    pub fn value(mut self, value: impl Into<String>) -> Self {
        self.content = value.into();
        self.selected = self.content.len()..self.content.len();
        self
    }
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }
    /// A short line below the field.
    pub fn support(mut self, support: impl Into<SharedString>) -> Self {
        self.support = support.into();
        self
    }
    pub fn leading(mut self, icon: Icon) -> Self {
        self.leading = Some(icon);
        self
    }
    pub fn keyboard(mut self, keyboard: Keyboard) -> Self {
        self.keyboard = keyboard;
        self
    }
    /// Shows dots, with an eye to read the text.
    pub fn secret(mut self) -> Self {
        self.secret = true;
        self.keyboard = Keyboard::Plain;
        self
    }
    pub fn bare(mut self) -> Self {
        self.bare = true;
        self
    }
    /// Takes the keyboard as soon as it is drawn.
    pub fn autofocus(mut self) -> Self {
        self.autofocus = true;
        self
    }

    pub fn text(&self) -> &str {
        &self.content
    }
    /// The text without space around it.
    pub fn trimmed(&self) -> &str {
        self.content.trim()
    }
    pub fn is_empty(&self) -> bool {
        self.content.trim().is_empty()
    }
    pub fn set_text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        let text = text.into();
        if text != self.content {
            self.content = text;
            self.selected = self.content.len()..self.content.len();
            self.marked = None;
            self.scroll = px(0.);
            cx.emit(FieldEvent::Changed);
            cx.notify();
        }
    }
    pub fn set_error(&mut self, error: Option<impl Into<SharedString>>, cx: &mut Context<Self>) {
        let error = error.map(Into::into);
        if error != self.error {
            self.error = error;
            cx.notify();
        }
    }
    pub fn set_support(&mut self, support: impl Into<SharedString>, cx: &mut Context<Self>) {
        let support = support.into();
        if support != self.support {
            self.support = support;
            cx.notify();
        }
    }
    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        if disabled != self.disabled {
            self.disabled = disabled;
            cx.notify();
        }
    }

    fn cursor(&self) -> usize {
        match self.reversed {
            true => self.selected.start,
            false => self.selected.end,
        }
    }

    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        self.selected = offset..offset;
        self.reversed = false;
        self.tools = false;
        self.moved(window, cx);
    }

    fn select_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        let anchor = match self.reversed {
            true => self.selected.end,
            false => self.selected.start,
        };
        self.reversed = offset < anchor;
        self.selected = offset.min(anchor)..offset.max(anchor);
        self.moved(window, cx);
    }

    fn moved(&mut self, window: &Window, cx: &mut Context<Self>) {
        window.notify_text_selection_changed(&self.focus);
        self.restart_blink(cx);
        cx.notify();
    }

    fn restart_blink(&mut self, cx: &mut Context<Self>) {
        self.blink = true;
        self.blinking = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(530))
                    .await;
                let alive = this.update(cx, |this, cx| {
                    this.blink = !this.blink;
                    cx.notify();
                });
                if alive.is_err() {
                    return;
                }
            }
        }));
    }

    fn before(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .map(|(index, _)| index)
            .take_while(|index| *index < offset)
            .last()
            .unwrap_or(0)
    }

    fn after(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .map(|(index, _)| index)
            .find(|index| *index > offset)
            .unwrap_or(self.content.len())
    }

    fn word_at(&self, offset: usize) -> Range<usize> {
        self.content
            .split_word_bound_indices()
            .map(|(start, word)| start..start + word.len())
            .find(|word| word.contains(&offset) || word.end == offset)
            .unwrap_or(0..self.content.len())
    }

    fn dots(&self) -> bool {
        self.secret && !self.shown
    }

    /// Where `offset` of the text is in what is drawn.
    fn to_drawn(&self, offset: usize) -> usize {
        match self.dots() {
            true => self.content[..offset].chars().count() * '•'.len_utf8(),
            false => offset,
        }
    }

    fn offset_from_drawn(&self, offset: usize) -> usize {
        match self.dots() {
            true => self
                .content
                .char_indices()
                .nth(offset / '•'.len_utf8())
                .map_or(self.content.len(), |(index, _)| index),
            false => offset.min(self.content.len()),
        }
    }

    fn offset_at(&self, position: Point<Pixels>) -> usize {
        match &self.drawn {
            Some((line, bounds, scroll)) if !self.content.is_empty() => self
                .offset_from_drawn(line.closest_index_for_x(position.x - bounds.left() + *scroll)),
            _ => 0,
        }
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf16 = 0;
        self.content
            .char_indices()
            .find(|(_, letter)| {
                let reached = utf16 >= offset;
                utf16 += letter.len_utf16();
                reached
            })
            .map_or(self.content.len(), |(index, _)| index)
    }

    fn to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let count = |end: usize| self.content[..end].encode_utf16().count();
        count(range.start)..count(range.end)
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let start = self.offset_from_utf16(range.start);
        start..self.offset_from_utf16(range.end).max(start)
    }

    /// The text of a keyboard or the clipboard as this field may take it.
    fn accepted(&self, text: &str) -> String {
        text.chars()
            .map(|letter| match letter {
                // Many countries write a comma for the point of a number.
                ',' if self.keyboard == Keyboard::Number => '.',
                letter if letter.is_control() => ' ',
                letter => letter,
            })
            .filter(|letter| {
                self.keyboard != Keyboard::Number || matches!(letter, '0'..='9' | '.' | '-')
            })
            .collect()
    }

    fn replace(
        &mut self,
        range: Range<usize>,
        text: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let text = self.accepted(text);
        self.content.replace_range(range.clone(), &text);
        let end = range.start + text.len();
        self.selected = end..end;
        self.reversed = false;
        self.marked = None;
        self.tools = false;
        self.error = None;
        window.notify_text_input_changed(&self.focus);
        self.restart_blink(cx);
        cx.emit(FieldEvent::Changed);
        cx.notify();
    }

    fn paste_clipboard(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let text = match self.keyboard {
            Keyboard::Text => text.as_str(),
            _ => text.trim(),
        };
        self.replace(self.selected.clone(), text, window, cx);
    }

    fn copy_selection(&mut self, cx: &mut Context<Self>) {
        if self.selected.is_empty() || self.dots() {
            return;
        }
        let text = self.content[self.selected.clone()].to_owned();
        match self.secret {
            true => cx.global::<crate::Services>().platform.copy(&text, true),
            false => cx.write_to_clipboard(ClipboardItem::new_string(text)),
        }
        self.tools = false;
        cx.notify();
    }

    fn cut_selection(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.selected.is_empty() && !self.dots() {
            self.copy_selection(cx);
            self.replace(self.selected.clone(), "", window, cx);
        }
    }

    fn focus_changed(&mut self, focused: bool, cx: &mut Context<Self>) {
        match focused {
            true => {
                let number = self.keyboard == Keyboard::Number;
                cx.global::<crate::Services>()
                    .platform
                    .number_keyboard(number);
                self.restart_blink(cx);
            }
            false => {
                self.blinking = None;
                self.tools = false;
                self.selecting = false;
            }
        }
        cx.notify();
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        window.focus(&self.focus, cx);
        window.request_virtual_keyboard();
        let offset = self.offset_at(event.position);
        self.selecting = true;
        if event.click_count == 2 {
            self.selected = self.word_at(offset);
            self.reversed = false;
            self.tools = window.last_input_was_touch();
            self.moved(window, cx);
        } else if event.click_count > 2 {
            self.select_everything(window, cx);
        } else if event.modifiers.shift {
            self.select_to(offset, window, cx);
        } else {
            // A second tap at the cursor opens the tools, as on Android.
            let again = self.selected == (offset..offset) && window.last_input_was_touch();
            let tools = again && !self.tools && self.blinking.is_some();
            self.move_to(offset, window, cx);
            self.tools = tools;
        }
        cx.stop_propagation();
    }

    fn select_everything(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.selected = 0..self.content.len();
        self.reversed = false;
        self.moved(window, cx);
    }

    fn held(&mut self, event: &LongPressEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.phase {
            TouchPhase::Started => {
                window.focus(&self.focus, cx);
                window.request_virtual_keyboard();
                crate::haptic(model::Haptic::LongPress, cx);
                self.selected = self.word_at(self.offset_at(event.position));
                self.picked = self.selected.clone();
                self.reversed = false;
                self.moved(window, cx);
            }
            TouchPhase::Moved => {
                let at = self.offset_at(event.position);
                self.reversed = at < self.picked.start;
                self.selected = self.picked.start.min(at)..self.picked.end.max(at);
                self.moved(window, cx);
            }
            _ => {}
        }
        self.tools = event.phase != TouchPhase::Moved;
        cx.notify();
    }

    fn tool(
        &self,
        id: &'static str,
        run: fn(&mut Self, &Window, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let color = cx.scheme().on_surface;
        line()
            .id(id)
            .role(Role::Button)
            .aria_label(id)
            .relative()
            .h(px(48.))
            .px(px(12.))
            .label_large()
            .text_color(color)
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                run(this, window, cx);
            }))
            .child(id)
            .child(ripple(color, None))
    }
}

impl EntityInputHandler for TextField {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range);
        actual.replace(self.to_utf16(&range));
        Some(self.content[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.to_utf16(&self.selected),
            reversed: self.reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected = self.range_from_utf16(&range);
        self.reversed = false;
        self.moved(window, cx);
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|range| self.to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .map(|range| self.range_from_utf16(&range))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selected.clone());
        self.replace(range, text, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .map(|range| self.range_from_utf16(&range))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selected.clone());
        let start = range.start;
        self.replace(range, text, window, cx);
        let end = self.selected.end;
        self.marked = (end > start).then_some(start..end);
        if let Some(selected) = selected {
            let from = self.to_utf16(&(start..start)).start;
            let selected = self.range_from_utf16(&(from + selected.start..from + selected.end));
            self.selected = selected.start.min(end)..selected.end.min(end);
        }
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.range_from_utf16(&range);
        let (line, _, scroll) = self.drawn.as_ref()?;
        let x = |offset| bounds.left() - *scroll + line.x_for_index(self.to_drawn(offset));
        Some(Bounds::from_corners(
            point(x(range.start), bounds.top()),
            point(x(range.end), bounds.bottom()),
        ))
    }

    fn selection_bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        self.bounds_for_range(range, bounds, window, cx)
            .into_iter()
            .collect()
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let offset = self.offset_at(point);
        Some(self.to_utf16(&(offset..offset)).start)
    }

    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        !self.disabled
    }

    fn text_input_configuration(
        &mut self,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> TextInputConfiguration {
        let prose = self.keyboard == Keyboard::Text && !self.secret;
        TextInputConfiguration {
            autocorrect: false,
            autocapitalize: match prose {
                true => Autocapitalize::Sentences,
                false => Autocapitalize::None,
            },
            suggestions: prose,
            input_action: match self.keyboard {
                Keyboard::Search => TextInputAction::Search,
                _ => TextInputAction::Done,
            },
        }
    }
}

impl Focusable for TextField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.focus_watch.is_empty() {
            let focus = self.focus.clone();
            self.focus_watch = vec![
                cx.on_focus(&focus, window, |this, _, cx| this.focus_changed(true, cx)),
                cx.on_blur(&focus, window, |this, _, cx| this.focus_changed(false, cx)),
            ];
        }
        if std::mem::take(&mut self.autofocus) {
            let focus = self.focus.clone();
            window.defer(cx, move |window, cx| {
                window.focus(&focus, cx);
                window.request_virtual_keyboard();
            });
        }
        let scheme = cx.scheme();
        let focused = self.focus.is_focused(window);
        let raised = focused || !self.content.is_empty() || !self.placeholder.is_empty();
        let accent = match (&self.error, focused) {
            (Some(_), _) => scheme.error,
            (None, true) => scheme.primary,
            (None, false) => scheme.on_surface_variant,
        };
        let name = match self.label.is_empty() {
            true => self.placeholder.clone(),
            false => self.label.clone(),
        };
        let below = self.error.clone().unwrap_or_else(|| self.support.clone());
        let boxed = !self.bare;
        // Room for large text.
        let scale = cx.theme().font_scale.max(1.);

        let edit = line()
            .id("edit")
            .key_context("TextField")
            .track_focus(&self.focus)
            .role(match self.secret {
                true => Role::PasswordInput,
                false => Role::TextInput,
            })
            .aria_label(name)
            .when(!self.dots(), |this| this.aria_value(self.content.clone()))
            .when_some(self.error.clone(), |this, error| {
                this.aria_description(error)
            })
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(|this, _: &Backspace, window, cx| {
                let range = match this.selected.is_empty() {
                    true => this.before(this.cursor())..this.cursor(),
                    false => this.selected.clone(),
                };
                this.replace(range, "", window, cx);
            }))
            .on_action(cx.listener(|this, _: &Delete, window, cx| {
                let range = match this.selected.is_empty() {
                    true => this.cursor()..this.after(this.cursor()),
                    false => this.selected.clone(),
                };
                this.replace(range, "", window, cx);
            }))
            .on_action(cx.listener(|this, _: &DeleteWord, window, cx| {
                let end = this.selected.end;
                let start = this
                    .word_at(this.before(end))
                    .start
                    .min(this.selected.start);
                this.replace(start..end, "", window, cx);
            }))
            .on_action(cx.listener(|this, _: &Left, window, cx| {
                let to = match this.selected.is_empty() {
                    true => this.before(this.cursor()),
                    false => this.selected.start,
                };
                this.move_to(to, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Right, window, cx| {
                let to = match this.selected.is_empty() {
                    true => this.after(this.cursor()),
                    false => this.selected.end,
                };
                this.move_to(to, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectLeft, window, cx| {
                this.select_to(this.before(this.cursor()), window, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectRight, window, cx| {
                this.select_to(this.after(this.cursor()), window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &SelectAll, window, cx| this.select_everything(window, cx)),
            )
            .on_action(cx.listener(|this, _: &Home, window, cx| this.move_to(0, window, cx)))
            .on_action(cx.listener(|this, _: &End, window, cx| {
                this.move_to(this.content.len(), window, cx);
            }))
            .on_action(cx.listener(|this, _: &Paste, window, cx| this.paste_clipboard(window, cx)))
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy_selection(cx)))
            .on_action(cx.listener(|this, _: &Cut, window, cx| this.cut_selection(window, cx)))
            .on_action(cx.listener(|_, _: &Submit, window, cx| {
                window.dismiss_virtual_keyboard();
                cx.emit(FieldEvent::Submit);
            }))
            .on_action(|_: &NextField, window, cx| window.focus_next(cx))
            .on_action(|_: &PreviousField, window, cx| window.focus_prev(cx))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, _| this.selecting = false),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                if this.selecting && event.dragging() {
                    this.select_to(this.offset_at(event.position), window, cx);
                }
            }))
            .relative()
            .flex_1()
            .min_w_0()
            .min_h(px(if boxed { 56. + 28. * (scale - 1.) } else { 48. }))
            .body_large()
            .text_color(scheme.on_surface)
            .child(Line {
                field: cx.entity(),
                placeholder: scheme.on_surface_variant,
                accent: match self.error.is_some() {
                    true => scheme.error,
                    false => scheme.primary,
                },
            });

        let shown = self.shown;
        let boxed_field = line()
            .relative()
            .w_full()
            .when(boxed, |this| {
                this.rounded(px(4.))
                    .border_color(match (&self.error, focused) {
                        (Some(_), _) => scheme.error,
                        (None, true) => scheme.primary,
                        (None, false) => scheme.outline,
                    })
                    .map(|this| match focused {
                        true => this.border_2().pl(px(15.)).pr(px(3.)),
                        false => this.border_1().pl(px(16.)).pr(px(4.)),
                    })
            })
            .when_some(self.leading, |this, icon| {
                this.child(div().pr(px(12.)).child(icon.view(cx)))
            })
            .child(edit)
            .when(self.secret, |this| {
                let (icon, label) = match shown {
                    true => (Icon::VisibilityOff, "Hide"),
                    false => (Icon::Visibility, "Show"),
                };
                this.child(IconButton::new("shown", icon, label).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.shown = !this.shown;
                        this.scroll = px(0.);
                        cx.notify();
                    },
                )))
            })
            .when(
                !self.secret && !self.content.is_empty() && focused,
                |this| {
                    this.child(IconButton::new("clear", Icon::Close, "Clear").on_click(
                        cx.listener(|this, _, window, cx| {
                            this.replace(0..this.content.len(), "", window, cx);
                            window.focus(&this.focus, cx);
                        }),
                    ))
                },
            )
            .when(self.tools && focused, |this| {
                this.child(
                    deferred(
                        line()
                            .absolute()
                            .top(px(-52.))
                            .left_0()
                            .rounded(px(24.))
                            .px(px(8.))
                            .bg(scheme.container_high)
                            .shadow_md()
                            .occlude()
                            .when(!self.selected.is_empty() && !self.dots(), |this| {
                                this.child(self.tool(
                                    "Cut",
                                    |this, w, cx| this.cut_selection(w, cx),
                                    cx,
                                ))
                                .child(self.tool(
                                    "Copy",
                                    |this, _, cx| this.copy_selection(cx),
                                    cx,
                                ))
                            })
                            .child(self.tool(
                                "Paste",
                                |this, w, cx| this.paste_clipboard(w, cx),
                                cx,
                            ))
                            .child(self.tool(
                                "Select all",
                                |this, w, cx| {
                                    this.select_everything(w, cx);
                                    this.tools = true;
                                },
                                cx,
                            )),
                    )
                    .with_priority(5),
                )
            });
        col()
            .id(("field", cx.entity_id()))
            .w_full()
            .when(self.disabled, |this| this.opacity(0.38))
            .when(boxed && !self.label.is_empty(), |this| {
                this.pt(px(8. * scale))
            })
            .child(
                // GPUI paints a border over the children, so the label stands beside the box.
                div().relative().w_full().child(boxed_field).when(
                    boxed && !self.label.is_empty(),
                    |this| {
                        this.child(match raised {
                            true => div()
                                .absolute()
                                .top(px(-8. * scale - 1.))
                                .left(px(11.))
                                .px(px(4.))
                                .bg(scheme.surface)
                                .body_small()
                                .text_color(accent)
                                .child(self.label.clone()),
                            false => div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .flex()
                                .items_center()
                                .left(px(if self.leading.is_some() { 52. } else { 16. }))
                                .right(px(16.))
                                .truncate()
                                .body_large()
                                .text_color(scheme.on_surface_variant)
                                .child(self.label.clone()),
                        })
                    },
                ),
            )
            .when(!below.is_empty(), |this| {
                this.child(
                    div()
                        .px(px(16.))
                        .pt(px(4.))
                        .body_small()
                        .text_color(match self.error.is_some() {
                            true => scheme.error,
                            false => scheme.on_surface_variant,
                        })
                        .child(below),
                )
            })
    }
}

/// The line of text itself, with its cursor and selection.
struct Line {
    field: Entity<TextField>,
    placeholder: Hsla,
    accent: Hsla,
}

struct Drawn {
    line: ShapedLine,
    hitbox: Hitbox,
    scroll: Pixels,
}

impl Element for Line {
    type RequestLayoutState = ();
    type PrepaintState = Drawn;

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
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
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
    ) -> Drawn {
        let field = self.field.read(cx);
        let style = window.text_style();
        let empty = field.content.is_empty();
        let text: SharedString = match (empty, field.dots()) {
            (true, _) => field.placeholder.clone(),
            (false, true) => "•".repeat(field.content.chars().count()).into(),
            (false, false) => field.content.clone().into(),
        };
        let run = |len: usize, marked: bool| TextRun {
            len,
            font: style.font(),
            color: if empty { self.placeholder } else { style.color },
            background_color: None,
            underline: marked.then_some(UnderlineStyle {
                color: Some(style.color),
                thickness: px(1.),
                wavy: false,
            }),
            strikethrough: None,
        };
        let runs: Vec<_> = match field.marked.clone().filter(|_| !empty) {
            Some(marked) => {
                let (from, to) = (field.to_drawn(marked.start), field.to_drawn(marked.end));
                vec![
                    run(from, false),
                    run(to - from, true),
                    run(text.len() - to, false),
                ]
            }
            None => vec![run(text.len(), false)],
        };
        let runs: Vec<_> = runs.into_iter().filter(|run| run.len > 0).collect();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(text, font_size, &runs, None);
        let width = bounds.size.width;
        let mut scroll = field.scroll;
        if empty {
            scroll = px(0.);
        } else {
            let cursor = line.x_for_index(field.to_drawn(field.cursor()));
            scroll = scroll
                .min(cursor)
                .max(cursor + px(2.) - width)
                .min((line.width() + px(2.) - width).max(px(0.)))
                .max(px(0.));
        }
        Drawn {
            line,
            hitbox: window.insert_hitbox(bounds, HitboxBehavior::Normal),
            scroll,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        drawn: &mut Drawn,
        window: &mut Window,
        cx: &mut App,
    ) {
        let field = self.field.read(cx);
        let focus = field.focus.clone();
        let focused = focus.is_focused(window);
        let empty = field.content.is_empty();
        let hidden_placeholder = empty && !focused && field.placeholder.is_empty();
        let x = |offset: usize| {
            let offset = if empty { 0 } else { field.to_drawn(offset) };
            bounds.left() - drawn.scroll + drawn.line.x_for_index(offset)
        };
        let selection = (!field.selected.is_empty()).then(|| {
            Bounds::from_corners(
                point(x(field.selected.start), bounds.top()),
                point(x(field.selected.end), bounds.bottom()),
            )
        });
        let cursor = (focused && field.blink && field.selected.is_empty()).then(|| {
            Bounds::new(
                point(x(field.cursor()), bounds.top()),
                size(px(2.), bounds.size.height),
            )
        });
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.field.clone()),
            cx,
        );
        window.on_mouse_event({
            let (field, hitbox) = (self.field.clone(), drawn.hitbox.clone());
            move |event: &LongPressEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                let started = event.phase == TouchPhase::Started;
                if started && hitbox.is_hovered_at(event.start_position, window) {
                    window.prevent_default();
                    window.capture_long_press(&field);
                } else if started || !window.has_long_press_capture(&field) {
                    return;
                }
                cx.stop_propagation();
                field.update(cx, |field, cx| field.held(event, window, cx));
            }
        });
        if focused {
            crate::shell::note_focused_field(focus, bounds, cx);
        }
        let mask = gpui::ContentMask {
            bounds: Bounds::new(
                bounds.origin - point(px(1.), px(4.)),
                bounds.size + size(px(4.), px(8.)),
            ),
        };
        let accent = self.accent;
        window.with_content_mask(Some(mask), |window| {
            if let Some(selection) = selection {
                window.paint_quad(fill(selection, accent.opacity(0.3)));
            }
            if !hidden_placeholder {
                drawn
                    .line
                    .paint(
                        bounds.origin - point(drawn.scroll, px(0.)),
                        window.line_height(),
                        gpui::TextAlign::Left,
                        None,
                        window,
                        cx,
                    )
                    .ok();
            }
            if let Some(cursor) = cursor {
                window.paint_quad(fill(cursor, accent));
            }
        });
        let (line, scroll) = (drawn.line.clone(), drawn.scroll);
        self.field.update(cx, |field, _| {
            field.scroll = scroll;
            field.drawn = Some((line, bounds, scroll));
        });
    }
}
