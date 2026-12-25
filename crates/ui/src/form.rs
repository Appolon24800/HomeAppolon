//! One form for everything a server lets the user change. It edits the JSON of a record, so what
//! this app does not know about it goes back untouched, and it draws any provider from the schema
//! the server sends.

use std::collections::HashMap;
use std::rc::Rc;

use api::{Arr, PrivacyLevel, ProviderField, Tag};
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, SharedString, Subscription, Window, div, px};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::action::Action;
use crate::kit::{
    Button, Checkbox, FieldEvent, Icon, IconButton, Keyboard, Radio, Row, Switch, TextField,
    Type as _, col, empty, group_header, line, said, skeleton_rows,
};
use crate::load::{self, Remote};
use crate::shell;
use crate::theme::ActiveTheme as _;

/// One of several values.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub value: Value,
    pub label: SharedString,
    pub hint: SharedString,
}

impl Choice {
    pub fn new(value: impl Into<Value>, label: impl Into<SharedString>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            hint: SharedString::default(),
        }
    }
}

/// The values of an enum of the API as choices, with readable names.
pub fn names<T: std::fmt::Display>(values: &[T]) -> Vec<Choice> {
    values
        .iter()
        .map(|value| {
            let value = value.to_string();
            let label = words(&value);
            Choice::new(value, label)
        })
        .collect()
}

/// `preferAndUpgrade` as "Prefer and upgrade".
pub fn words(name: &str) -> String {
    if matches!(name, "oidc" | "rss" | "http") {
        return name.to_uppercase();
    }
    let mut text = String::with_capacity(name.len() + 4);
    let mut before = ' ';
    for letter in name.chars() {
        if text.is_empty() {
            text.extend(letter.to_uppercase());
        } else if letter.is_uppercase() && (before.is_lowercase() || before.is_ascii_digit()) {
            text.push(' ');
            text.extend(letter.to_lowercase());
        } else {
            text.push(letter);
        }
        before = letter;
    }
    text
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Header,
    /// Text the server wants the user to read.
    Note,
    Toggle,
    Text(Keyboard),
    Secret,
    /// A folder or file on the server.
    Path {
        files: bool,
    },
    Choice(Vec<Choice>),
    Many(Vec<Choice>),
    /// Ids of the server's tags.
    Tags,
    /// Words the user types, kept as a list.
    Words,
    /// Choices the server works out from what the form holds, by the name of the action.
    Asked {
        action: String,
        many: bool,
    },
}

/// One line of a form: what it is called and where its value is, as a JSON pointer.
#[derive(Clone, Debug)]
pub struct Spec {
    pub at: String,
    pub label: SharedString,
    pub help: SharedString,
    pub unit: SharedString,
    pub kind: Kind,
    pub advanced: bool,
    /// Shows the line only while the value at this pointer is one of these.
    pub when: Option<(String, Vec<Value>)>,
    warning: SharedString,
}

impl Spec {
    pub fn new(at: impl Into<String>, label: impl Into<SharedString>, kind: Kind) -> Self {
        Self {
            at: at.into(),
            label: label.into(),
            help: SharedString::default(),
            unit: SharedString::default(),
            kind,
            advanced: false,
            when: None,
            warning: SharedString::default(),
        }
    }
    pub fn header(label: impl Into<SharedString>) -> Self {
        Self::new("", label, Kind::Header)
    }
    pub fn toggle(at: impl Into<String>, label: impl Into<SharedString>) -> Self {
        Self::new(at, label, Kind::Toggle)
    }
    pub fn text(at: impl Into<String>, label: impl Into<SharedString>) -> Self {
        Self::new(at, label, Kind::Text(Keyboard::Plain))
    }
    pub fn number(at: impl Into<String>, label: impl Into<SharedString>) -> Self {
        Self::new(at, label, Kind::Text(Keyboard::Number))
    }
    pub fn choice(
        at: impl Into<String>,
        label: impl Into<SharedString>,
        choices: Vec<Choice>,
    ) -> Self {
        Self::new(at, label, Kind::Choice(choices))
    }
    pub fn tags(at: impl Into<String>) -> Self {
        Self::new(at, "Tags", Kind::Tags)
    }
    pub fn folder(at: impl Into<String>, label: impl Into<SharedString>) -> Self {
        Self::new(at, label, Kind::Path { files: false })
    }
    pub fn help(mut self, help: impl Into<SharedString>) -> Self {
        self.help = help.into();
        self
    }
    pub fn unit(mut self, unit: impl Into<SharedString>) -> Self {
        self.unit = unit.into();
        self
    }
    pub fn advanced(mut self) -> Self {
        self.advanced = true;
        self
    }
    pub fn when(mut self, at: impl Into<String>, is: impl Into<Value>) -> Self {
        self.when = Some((at.into(), vec![is.into()]));
        self
    }
}

/// The lines for the fields a provider's schema describes. They lie below `/fields`.
pub fn schema(fields: &[ProviderField], base: &str) -> Vec<Spec> {
    let mut order: Vec<usize> = (0..fields.len()).collect();
    order.sort_by_key(|index| fields[*index].order);
    order
        .into_iter()
        .filter_map(|index| {
            let field = &fields[index];
            // What is hidden goes back with the rest of the record.
            if field.hidden == "hidden" || (field.hidden == "hiddenIfNotSet" && unset(&field.value))
            {
                return None;
            }
            let choices = || {
                let mut options: Vec<_> = field.select_options.iter().collect();
                options.sort_by_key(|option| option.order);
                options
                    .into_iter()
                    .map(|option| Choice {
                        value: option.value.clone(),
                        label: option.name.clone().into(),
                        hint: option.hint.clone().into(),
                    })
                    .collect::<Vec<_>>()
            };
            let many = field.value.is_array();
            let asks = !field.select_options_provider_action.is_empty();
            let kind = match field.kind.to_ascii_lowercase().as_str() {
                "checkbox" => Kind::Toggle,
                "password" => Kind::Secret,
                "textbox" | ""
                    if matches!(field.privacy, PrivacyLevel::ApiKey | PrivacyLevel::Password)
                        || secret(&field.name) =>
                {
                    Kind::Secret
                }
                "number" => Kind::Text(Keyboard::Number),
                "select" | "tagselect" | "device" if asks => Kind::Asked {
                    action: field.select_options_provider_action.clone(),
                    many: many || field.kind.eq_ignore_ascii_case("tagselect"),
                },
                "device" => Kind::Words,
                "select" | "tagselect" if many || field.kind.eq_ignore_ascii_case("tagselect") => {
                    Kind::Many(choices())
                }
                "select" => Kind::Choice(choices()),
                "tag" | "keyvaluelist" | "rootfolder" if many => Kind::Words,
                "path" => Kind::Path { files: false },
                "filepath" => Kind::Path { files: true },
                "info" => Kind::Note,
                // A sign-in in the browser needs the server's own page.
                "oauth" | "captcha" | "cardiganncaptcha" => return None,
                _ => Kind::Text(Keyboard::Plain),
            };
            let mut spec = Spec::new(
                format!("{base}/fields/{index}/value"),
                field.label.clone(),
                kind,
            )
            .help(field.help_text.clone())
            .unit(field.unit.clone());
            if spec.kind == Kind::Note {
                spec.help = field
                    .value
                    .as_str()
                    .map(|text| text.to_owned())
                    .unwrap_or_else(|| field.help_text.clone())
                    .into();
            }
            spec.warning = field.help_text_warning.clone().into();
            spec.advanced = field.advanced;
            Some(spec)
        })
        .collect()
}

/// Prowlarr's definitions do not mark their keys, so the name has to tell.
fn secret(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["apikey", "passkey", "rsskey", "cookie", "password", "token"]
        .iter()
        .any(|word| name.ends_with(word))
}

fn unset(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.is_empty(),
        Value::Array(items) => items.is_empty(),
        _ => false,
    }
}

/// Puts a value at a pointer, making the objects on the way.
pub fn put(root: &mut Value, at: &str, value: Value) {
    if let Some(place) = root.pointer_mut(at) {
        *place = value;
        return;
    }
    let mut place = root;
    for key in at.split('/').skip(1) {
        if !place.is_object() && !place.is_array() {
            *place = json!({});
        }
        place = match place {
            Value::Array(items) => match key.parse::<usize>().ok().and_then(|at| items.get_mut(at))
            {
                Some(item) => item,
                None => return,
            },
            other => &mut other[key],
        };
    }
    *place = value;
}

fn shown(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        Value::Number(number) => match number.as_f64() {
            // 5.0 is typed as 5.
            Some(number) if number.fract() == 0. && number.abs() < 1e15 => {
                format!("{}", number as i64)
            }
            _ => number.to_string(),
        },
        Value::Array(items) => items.iter().map(shown).collect::<Vec<_>>().join(", "),
        other => other.to_string(),
    }
}

/// Whether two values mean the same choice: servers send `1`, `"1"` and `1.0` for one another.
fn same(a: &Value, b: &Value) -> bool {
    a == b || (!a.is_null() && !b.is_null() && shown(a).eq_ignore_ascii_case(&shown(b)))
}

type AsksServer = Rc<dyn Fn(Value, &str, &App) -> Option<model::Write<Value>>>;

/// The state of a form.
pub struct Form {
    pub arr: Arr,
    value: Value,
    original: Value,
    specs: Vec<Spec>,
    fields: HashMap<String, (Entity<TextField>, Subscription)>,
    tags: Entity<Remote<Vec<Tag>>>,
    advanced: bool,
    error: Option<SharedString>,
    asks: Option<AsksServer>,
    _watch: Subscription,
}

pub enum FormEvent {
    /// The value at this pointer changed.
    Changed(String),
}

impl gpui::EventEmitter<FormEvent> for Form {}

pub(crate) fn tags_of(arr: &Arr, cx: &mut App) -> Entity<Remote<Vec<Tag>>> {
    Remote::map(
        arr.list::<Tag>(),
        |list| {
            let mut tags = list.items;
            tags.sort_by_key(|tag| tag.label.to_lowercase());
            tags
        },
        cx,
    )
}

impl Form {
    pub fn new<T: Serialize>(
        arr: &Arr,
        record: &T,
        specs: Vec<Spec>,
        cx: &mut Context<Self>,
    ) -> Self {
        let value = serde_json::to_value(record).unwrap_or_else(|_| json!({}));
        let tags = tags_of(arr, cx);
        let watch = cx.observe(&tags, |_, _, cx| cx.notify());
        Self {
            arr: arr.clone(),
            original: value.clone(),
            value,
            specs,
            fields: HashMap::new(),
            tags,
            advanced: false,
            error: None,
            asks: None,
            _watch: watch,
        }
    }

    /// How the form asks the server for the choices of a field, from its current value.
    pub fn asks(
        mut self,
        asks: impl Fn(Value, &str, &App) -> Option<model::Write<Value>> + 'static,
    ) -> Self {
        self.asks = Some(Rc::new(asks));
        self
    }

    pub fn value(&self) -> &Value {
        &self.value
    }

    pub fn at(&self, at: &str) -> &Value {
        self.value.pointer(at).unwrap_or(&Value::Null)
    }

    /// The record as it is now.
    pub fn record<T: DeserializeOwned>(&self) -> Option<T> {
        serde_json::from_value(self.value.clone()).ok()
    }

    pub fn changed(&self) -> bool {
        self.value != self.original
    }

    /// What is there now counts as saved.
    pub fn saved(&mut self, cx: &mut Context<Self>) {
        self.original = self.value.clone();
        self.error = None;
        cx.notify();
    }

    pub fn set_specs(&mut self, specs: Vec<Spec>, cx: &mut Context<Self>) {
        self.specs = specs;
        cx.notify();
    }

    pub fn set_error(&mut self, error: Option<impl Into<SharedString>>, cx: &mut Context<Self>) {
        self.error = error.map(Into::into);
        cx.notify();
    }

    pub fn set(&mut self, at: &str, value: impl Into<Value>, cx: &mut Context<Self>) {
        let value = value.into();
        if let Some((field, _)) = self.fields.get(at) {
            let text = shown(&value);
            field.update(cx, |field, cx| field.set_text(text, cx));
        }
        self.change(at, value, cx);
    }

    fn change(&mut self, at: &str, value: Value, cx: &mut Context<Self>) {
        if self.at(at) != &value {
            put(&mut self.value, at, value);
            self.error = None;
            cx.emit(FormEvent::Changed(at.to_owned()));
            cx.notify();
        }
    }

    fn field(&mut self, spec: &Spec, cx: &mut Context<Self>) -> Entity<TextField> {
        if let Some((field, _)) = self.fields.get(&spec.at) {
            return field.clone();
        }
        let value = shown(self.at(&spec.at));
        let label = match spec.unit.is_empty() {
            true => spec.label.clone(),
            false => format!("{} ({})", spec.label, spec.unit).into(),
        };
        let help = match spec.warning.is_empty() {
            true => spec.help.clone(),
            false => spec.warning.clone(),
        };
        let kind = spec.kind.clone();
        let field = cx.new(|cx| {
            let field = TextField::new(label, cx).value(value).support(help);
            match kind {
                Kind::Secret => field.secret(),
                Kind::Text(keyboard) => field.keyboard(keyboard),
                _ => field.keyboard(Keyboard::Plain),
            }
        });
        let at = spec.at.clone();
        let kind = spec.kind.clone();
        let watch = cx.subscribe(&field, move |this, field, event, cx| {
            if *event != FieldEvent::Changed {
                return;
            }
            let text = field.read(cx).text();
            let value = match &kind {
                Kind::Text(Keyboard::Number) => match text.trim() {
                    "" => Value::Null,
                    text => match (text.parse::<i64>(), text.parse::<f64>()) {
                        (Ok(whole), _) => whole.into(),
                        (_, Ok(part)) => part.into(),
                        // Half a number, such as "-". The old value stays until it is one.
                        _ => return,
                    },
                },
                Kind::Words => text
                    .split(',')
                    .map(str::trim)
                    .filter(|word| !word.is_empty())
                    .map(Value::from)
                    .collect::<Vec<_>>()
                    .into(),
                _ => text.into(),
            };
            this.change(&at, value, cx);
        });
        self.fields.insert(spec.at.clone(), (field.clone(), watch));
        field
    }

    fn visible(&self, spec: &Spec) -> bool {
        (self.advanced || !spec.advanced)
            && spec
                .when
                .as_ref()
                .is_none_or(|(at, values)| values.iter().any(|value| same(self.at(at), value)))
    }

    /// Whether there are lines that only show when asked for.
    pub fn has_advanced(&self) -> bool {
        self.specs.iter().any(|spec| spec.advanced)
    }

    pub fn advanced(&self) -> bool {
        self.advanced
    }

    pub fn toggle_advanced(&mut self, cx: &mut Context<Self>) {
        self.advanced = !self.advanced;
        cx.notify();
    }

    fn row(&mut self, index: usize, spec: &Spec, cx: &mut Context<Self>) -> AnyElement {
        let scheme = cx.scheme();
        let at = spec.at.clone();
        let value = self.at(&at).clone();
        let this = cx.entity();
        match &spec.kind {
            Kind::Header => group_header(spec.label.clone(), cx).into_any_element(),
            Kind::Note => div()
                .px(px(16.))
                .py(px(8.))
                .body_medium()
                .text_color(scheme.on_surface_variant)
                .when(!spec.label.is_empty(), |this| {
                    this.child(
                        div()
                            .title_small()
                            .text_color(scheme.on_surface)
                            .child(spec.label.clone()),
                    )
                })
                .child(said("note", plain(&spec.help)))
                .into_any_element(),
            Kind::Toggle => {
                let on = value.as_bool().unwrap_or(false);
                let (tapped, switched) = (at.clone(), at);
                Row::new(("form", index), spec.label.clone())
                    .long_line(spec.help.clone())
                    .trailing(
                        Switch::new("switch", on, spec.label.clone()).on_change(cx.listener(
                            move |this, on: &bool, _, cx| {
                                this.change(&switched, (*on).into(), cx);
                            },
                        )),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change(&tapped, (!on).into(), cx);
                    }))
                    .into_any_element()
            }
            Kind::Text(_) | Kind::Secret | Kind::Words => {
                let field = self.field(spec, cx);
                div().px(px(16.)).py(px(4.)).child(field).into_any_element()
            }
            Kind::Path { files } => {
                let field = self.field(spec, cx);
                let (arr, files) = (self.arr.clone(), *files);
                line()
                    .items_start()
                    .pl(px(16.))
                    .pr(px(4.))
                    .py(px(4.))
                    .child(div().flex_1().min_w_0().child(field))
                    .child(div().pt(px(12.)).child(
                        IconButton::new(("browse", index), Icon::FolderOpen, "Browse").on_click(
                            move |_, _, cx| {
                                let (this, at) = (this.clone(), at.clone());
                                let start = shown(this.read(cx).at(&at));
                                browse(
                                    &arr,
                                    start,
                                    files,
                                    move |path, cx| {
                                        this.update(cx, |this, cx| this.set(&at, path, cx));
                                    },
                                    cx,
                                );
                            },
                        ),
                    ))
                    .into_any_element()
            }
            Kind::Choice(choices) => {
                let now = choices
                    .iter()
                    .find(|choice| same(&choice.value, &value))
                    .map(|choice| choice.label.clone())
                    .unwrap_or_else(|| shown(&value).into());
                let (choices, title) = (choices.clone(), spec.label.clone());
                Row::new(("form", index), spec.label.clone())
                    .line(now)
                    .long_line(spec.help.clone())
                    .trailing(chevron(cx))
                    .on_click(move |_, _, cx| {
                        let (this, at) = (this.clone(), at.clone());
                        let now = this.read(cx).at(&at).clone();
                        pick(
                            title.clone(),
                            choices.clone(),
                            now,
                            move |value, cx| {
                                this.update(cx, |this, cx| this.change(&at, value, cx));
                            },
                            cx,
                        );
                    })
                    .into_any_element()
            }
            Kind::Many(choices) => {
                let names: Vec<_> = choices
                    .iter()
                    .filter(|choice| holds(&value, &choice.value))
                    .map(|choice| choice.label.to_string())
                    .collect();
                let (choices, title) = (choices.clone(), spec.label.clone());
                Row::new(("form", index), spec.label.clone())
                    .line(match names.is_empty() {
                        true => "None".to_owned(),
                        false => names.join(", "),
                    })
                    .long_line(spec.help.clone())
                    .trailing(chevron(cx))
                    .on_click(move |_, _, cx| {
                        let (read, write) = (this.clone(), this.clone());
                        let (from, to) = (at.clone(), at.clone());
                        pick_many(
                            title.clone(),
                            choices.clone(),
                            move |cx| read.read(cx).at(&from).clone(),
                            move |value, cx| {
                                write.update(cx, |this, cx| this.change(&to, value, cx));
                            },
                            cx,
                        );
                    })
                    .into_any_element()
            }
            Kind::Tags => {
                let known = self.tags.read(cx).value().cloned();
                let names: Vec<_> = known
                    .iter()
                    .flat_map(|tags| tags.iter())
                    .filter(|tag| holds(&value, &tag.id.into()))
                    .map(|tag| tag.label.clone())
                    .collect();
                let count = value.as_array().map_or(0, Vec::len);
                let (arr, tags) = (self.arr.clone(), self.tags.clone());
                Row::new(("form", index), spec.label.clone())
                    .line(match (names.is_empty(), count) {
                        (true, 0) => "None".to_owned(),
                        (true, count) => format!("{count}"),
                        _ => names.join(", "),
                    })
                    .long_line(spec.help.clone())
                    .trailing(chevron(cx))
                    .on_click(move |_, _, cx| {
                        let (read, write) = (this.clone(), this.clone());
                        let (from, to) = (at.clone(), at.clone());
                        pick_tags(
                            &arr,
                            tags.clone(),
                            move |cx| read.read(cx).at(&from).clone(),
                            move |value, cx| {
                                write.update(cx, |this, cx| this.change(&to, value, cx));
                            },
                            cx,
                        );
                    })
                    .into_any_element()
            }
            Kind::Asked { action, many } => {
                let (action, many, title) = (action.clone(), *many, spec.label.clone());
                let now = shown(&value);
                Row::new(("form", index), spec.label.clone())
                    .line(if now.is_empty() {
                        "None".to_owned()
                    } else {
                        now
                    })
                    .long_line(spec.help.clone())
                    .trailing(chevron(cx))
                    .on_click(move |_, _, cx| {
                        ask(&this, at.clone(), action.clone(), many, title.clone(), cx);
                    })
                    .into_any_element()
            }
        }
    }
}

/// A server's help text without its HTML.
fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('<') {
        out.push_str(before);
        let Some((tag, after)) = after.split_once('>') else {
            out.push('<');
            rest = after;
            break;
        };
        // The end of a line, a paragraph or a step of a list.
        let tag = tag.trim_matches(['/', ' ']).to_ascii_lowercase();
        if matches!(tag.as_str(), "br" | "p" | "li") && !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        rest = after;
    }
    out.push_str(rest);
    out.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .trim()
        .to_owned()
}

fn chevron(cx: &App) -> impl IntoElement + use<> {
    div().p(px(12.)).child(Icon::ChevronRight.view(cx))
}

fn holds(value: &Value, item: &Value) -> bool {
    value
        .as_array()
        .is_some_and(|items| items.iter().any(|held| same(held, item)))
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let specs: Vec<_> = self
            .specs
            .clone()
            .into_iter()
            .enumerate()
            .filter(|(_, spec)| self.visible(spec))
            .collect();
        let rows: Vec<_> = specs
            .iter()
            .enumerate()
            // A header whose lines are all hidden goes too.
            .filter(|(place, (_, spec))| {
                spec.kind != Kind::Header
                    || specs
                        .get(place + 1)
                        .is_some_and(|(_, next)| next.kind != Kind::Header)
            })
            .map(|(_, (index, spec))| self.row(*index, spec, cx))
            .collect();
        let scheme = cx.scheme();
        col()
            .w_full()
            .when_some(self.error.clone(), |this, error| {
                this.child(
                    line()
                        .id("form-error")
                        .role(gpui::Role::Alert)
                        .aria_label(error.clone())
                        .items_start()
                        .gap(px(12.))
                        .mx(px(16.))
                        .my(px(8.))
                        .p(px(12.))
                        .rounded(px(12.))
                        .bg(scheme.error_container)
                        .text_color(scheme.on_error_container)
                        .child(Icon::ErrorOutline.sized(px(20.), scheme.on_error_container))
                        .child(div().flex_1().min_w_0().body_medium().child(error)),
                )
            })
            .children(rows)
    }
}

/// The title above the lines of a sheet.
pub fn sheet_title(title: impl Into<SharedString>, cx: &App) -> gpui::Div {
    div()
        .px(px(16.))
        .pb(px(8.))
        .title_large()
        .text_color(cx.scheme().on_surface)
        .child(said("title", title))
}

/// Lets the user take one of several values, and closes.
pub fn pick(
    title: impl Into<SharedString>,
    choices: Vec<Choice>,
    now: Value,
    done: impl Fn(Value, &mut App) + 'static,
    cx: &mut App,
) {
    let (title, done) = (title.into(), Rc::new(done));
    shell::sheet(
        move |_, cx| {
            col()
                .child(sheet_title(title.clone(), cx))
                .children(choices.iter().enumerate().map(|(index, choice)| {
                    let (done, value) = (done.clone(), choice.value.clone());
                    Row::new(("choice", index), choice.label.clone())
                        .line(choice.hint.clone())
                        .leading(Radio(same(&choice.value, &now)))
                        .on_click(move |_, _, cx| {
                            shell::close(cx);
                            done(value.clone(), cx);
                        })
                }))
                .into_any_element()
        },
        cx,
    );
}

fn toggled_in(value: &Value, item: &Value, on: bool) -> Value {
    let mut items = value.as_array().cloned().unwrap_or_default();
    items.retain(|held| !same(held, item));
    if on {
        items.push(item.clone());
    }
    items.into()
}

/// Lets the user take any number of values. Each tap counts at once.
pub fn pick_many(
    title: impl Into<SharedString>,
    choices: Vec<Choice>,
    read: impl Fn(&App) -> Value + 'static,
    write: impl Fn(Value, &mut App) + 'static,
    cx: &mut App,
) {
    let (title, read, write) = (title.into(), Rc::new(read), Rc::new(write));
    shell::sheet(
        move |_, cx| {
            let now = read(cx);
            col()
                .child(sheet_title(title.clone(), cx))
                .children(choices.iter().enumerate().map(|(index, choice)| {
                    let on = holds(&now, &choice.value);
                    let (read, write, value) = (read.clone(), write.clone(), choice.value.clone());
                    Row::new(("choice", index), choice.label.clone())
                        .line(choice.hint.clone())
                        .leading(div().m(px(-12.)).child(Checkbox::new(
                            "check",
                            on,
                            choice.label.clone(),
                        )))
                        .on_click(move |_, _, cx| {
                            let next = toggled_in(&read(cx), &value, !on);
                            write(next, cx);
                        })
                }))
                .into_any_element()
        },
        cx,
    );
}

/// Lets the user take tags and make new ones.
pub fn pick_tags(
    arr: &Arr,
    tags: Entity<Remote<Vec<Tag>>>,
    read: impl Fn(&App) -> Value + 'static,
    write: impl Fn(Value, &mut App) + 'static,
    cx: &mut App,
) {
    let (read, write) = (Rc::new(read), Rc::new(write));
    let field = cx.new(|cx| TextField::new("New tag", cx).keyboard(Keyboard::Plain));
    let arr = arr.clone();
    let add = Rc::new({
        let (field, tags, read, write) = (field.clone(), tags.clone(), read.clone(), write.clone());
        move |cx: &mut App| {
            let label = field.read(cx).trimmed().to_lowercase();
            if label.is_empty() {
                return;
            }
            let known = tags.read(cx).value().and_then(|tags| {
                tags.iter()
                    .find(|tag| tag.label.to_lowercase() == label)
                    .map(|tag| tag.id)
            });
            field.update(cx, |field, cx| field.set_text("", cx));
            if let Some(id) = known {
                let next = toggled_in(&read(cx), &id.into(), true);
                return write(next, cx);
            }
            let (read, write, tags) = (read.clone(), write.clone(), tags.clone());
            let tag = Tag {
                label,
                ..Tag::default()
            };
            let mut request = arr.add(&tag, false);
            // The new tag's id is needed now.
            request.raw.queueable = false;
            Action::new(request)
                .then(move |tag, cx| {
                    if let Some(tag) = tag {
                        let next = toggled_in(&read(cx), &tag.id.into(), true);
                        write(next, cx);
                        load::refresh(&tags, cx);
                    }
                })
                .run(cx);
        }
    });
    let confirm = cx.subscribe(&field, {
        let add = add.clone();
        move |_, event, cx| {
            if *event == FieldEvent::Submit {
                add(cx);
            }
        }
    });
    let confirm = Rc::new(confirm);
    shell::sheet(
        move |window, cx| {
            let _held = &confirm;
            let now = read(cx);
            let (read, write, add) = (read.clone(), write.clone(), add.clone());
            let rows = load::view(
                &tags,
                window,
                cx,
                |cx| {
                    div()
                        .h(px(200.))
                        .child(skeleton_rows(None, cx))
                        .into_any_element()
                },
                move |tags, _, _| {
                    col()
                        .children(tags.iter().enumerate().map(|(index, tag)| {
                            let id = Value::from(tag.id);
                            let on = holds(&now, &id);
                            let (read, write) = (read.clone(), write.clone());
                            Row::new(("tag", index), tag.label.clone())
                                .leading(div().m(px(-12.)).child(Checkbox::new(
                                    "check",
                                    on,
                                    tag.label.clone(),
                                )))
                                .on_click(move |_, _, cx| {
                                    let next = toggled_in(&read(cx), &id, !on);
                                    write(next, cx);
                                })
                        }))
                        .into_any_element()
                },
            );
            col()
                .child(sheet_title("Tags", cx))
                .child(rows)
                .child(
                    line()
                        .items_start()
                        .px(px(16.))
                        .pt(px(8.))
                        .gap(px(4.))
                        .child(div().flex_1().min_w_0().child(field.clone()))
                        .child(
                            div().pt(px(12.)).child(
                                IconButton::new("add-tag", Icon::Add, "Add tag")
                                    .on_click(move |_, _, cx| add(cx)),
                            ),
                        ),
                )
                .into_any_element()
        },
        cx,
    );
}

/// Asks the server for choices, then lets the user take them.
fn ask(
    form: &Entity<Form>,
    at: String,
    action: String,
    many: bool,
    title: SharedString,
    cx: &mut App,
) {
    let this = form.read(cx);
    let Some(write) = this
        .asks
        .clone()
        .and_then(|asks| asks(this.value.clone(), &action, cx))
    else {
        return;
    };
    let form = form.downgrade();
    Action::new(write)
        .key("form options")
        .then(move |answer, cx| {
            let Some(form) = form.upgrade() else { return };
            let options = answer.unwrap_or_default();
            let list = ["options", "devices"]
                .iter()
                .find_map(|name| options.get(name).and_then(Value::as_array))
                .cloned()
                .unwrap_or_default();
            let choices: Vec<_> = list
                .iter()
                .map(|option| Choice {
                    value: ["value", "id"]
                        .iter()
                        .find_map(|name| option.get(name))
                        .cloned()
                        .unwrap_or_default(),
                    label: option["name"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned()
                        .into(),
                    hint: option["hint"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned()
                        .into(),
                })
                .collect();
            if choices.is_empty() {
                return shell::toast("The server offers nothing to choose", cx);
            }
            if many {
                let (read, write, from) = (form.clone(), form, at.clone());
                pick_many(
                    title,
                    choices,
                    move |cx| read.read(cx).at(&from).clone(),
                    move |value, cx| {
                        write.update(cx, |this, cx| this.change(&at, value, cx));
                    },
                    cx,
                );
            } else {
                let now = form.read(cx).at(&at).clone();
                pick(
                    title,
                    choices,
                    now,
                    move |value, cx| {
                        form.update(cx, |this, cx| this.change(&at, value, cx));
                    },
                    cx,
                );
            }
        })
        .run(cx);
}

struct Browser {
    arr: Arr,
    path: String,
    files: bool,
    listing: Entity<Remote<api::FileListing>>,
    _watch: Subscription,
}

impl Browser {
    fn go(&mut self, path: String, cx: &mut Context<Self>) {
        self.listing = Remote::new(self.arr.browse(&path, self.files), cx);
        self._watch = cx.observe(&self.listing, |_, _, cx| cx.notify());
        self.path = path;
        cx.notify();
    }
}

/// Lets the user walk through the folders of the server.
pub fn browse(
    arr: &Arr,
    start: String,
    files: bool,
    done: impl Fn(String, &mut App) + 'static,
    cx: &mut App,
) {
    let browser = cx.new(|cx| {
        let listing = Remote::new(arr.browse(&start, files), cx);
        Browser {
            arr: arr.clone(),
            path: start,
            files,
            _watch: cx.observe(&listing, |_, _, cx| cx.notify()),
            listing,
        }
    });
    let done = Rc::new(done);
    shell::sheet(
        move |window, cx| {
            let (listing, path) = {
                let this = browser.read(cx);
                (this.listing.clone(), this.path.clone())
            };
            let title = if path.is_empty() {
                "Folders".to_owned()
            } else {
                path.clone()
            };
            let (into, taken, take_file) = (browser.clone(), done.clone(), done.clone());
            let rows =
                load::view(
                    &listing,
                    window,
                    cx,
                    |cx| {
                        div()
                            .h(px(320.))
                            .child(skeleton_rows(None, cx))
                            .into_any_element()
                    },
                    move |listing, _, cx| {
                        let up = (!path_is_root(&listing.parent, &title)).then(|| {
                            let (into, parent) = (into.clone(), listing.parent.clone());
                            Row::new("up", "..")
                                .label("Parent folder")
                                .icon(Icon::ArrowUpward, cx)
                                .on_click(move |_, _, cx| {
                                    into.update(cx, |this, cx| this.go(parent.clone(), cx));
                                })
                        });
                        let none = listing.directories.is_empty() && listing.files.is_empty();
                        col()
                            .children(up)
                            .children(listing.directories.iter().enumerate().map(
                                |(index, entry)| {
                                    let (into, path) = (into.clone(), entry.path.clone());
                                    Row::new(("folder", index), entry.name.clone())
                                        .icon(Icon::Folder, cx)
                                        .on_click(move |_, _, cx| {
                                            into.update(cx, |this, cx| this.go(path.clone(), cx));
                                        })
                                },
                            ))
                            .children(listing.files.iter().enumerate().map(|(index, entry)| {
                                let (done, path) = (take_file.clone(), entry.path.clone());
                                Row::new(("file", index), entry.name.clone())
                                    .icon(Icon::Description, cx)
                                    .on_click(move |_, _, cx| {
                                        shell::close(cx);
                                        done(path.clone(), cx);
                                    })
                            }))
                            .when(none, |this| {
                                this.child(div().h(px(160.)).child(empty(
                                    Icon::FolderOpen,
                                    "Empty folder",
                                    cx,
                                )))
                            })
                            .into_any_element()
                    },
                );
            let chosen = path.clone();
            col()
                .child(sheet_title(
                    if path.is_empty() {
                        "Folders".to_owned()
                    } else {
                        path.clone()
                    },
                    cx,
                ))
                .child(rows)
                .when(!files, |this| {
                    this.child(
                        div().px(px(16.)).pt(px(8.)).child(
                            Button::filled("take", "Use this folder")
                                .wide()
                                .disabled(path.is_empty())
                                .on_click(move |_, _, cx| {
                                    shell::close(cx);
                                    taken(chosen.clone(), cx);
                                }),
                        ),
                    )
                })
                .into_any_element()
        },
        cx,
    );
}

fn path_is_root(parent: &str, path: &str) -> bool {
    parent.is_empty() && (path == "Folders" || path == "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_makes_the_way_to_it() {
        let mut value = json!({ "a": 1, "list": [{ "value": 1 }] });
        put(&mut value, "/addOptions/monitor", "all".into());
        put(&mut value, "/list/0/value", 2.into());
        put(&mut value, "/list/7/value", 3.into());
        assert_eq!(
            value,
            json!({ "a": 1, "list": [{ "value": 2 }], "addOptions": { "monitor": "all" } })
        );
    }

    #[test]
    fn numbers_and_names() {
        assert_eq!(shown(&json!(5.0)), "5");
        assert_eq!(shown(&json!(1.5)), "1.5");
        assert!(same(&json!(1), &json!("1")));
        assert!(!same(&json!(null), &json!("")));
        assert_eq!(words("preferAndUpgrade"), "Prefer and upgrade");
        assert_eq!(words("webdl1080p"), "Webdl1080p");
        assert_eq!(
            plain("Get it <a href='x'>here</a> &amp; there"),
            "Get it here & there"
        );
    }

    #[test]
    fn a_note_keeps_its_steps_apart() {
        let note = "<ol><li>Sign in</li><li>Copy the <b>key</b></li></ol>a &lt; b<br/>c &amp; d";
        assert_eq!(plain(note), "Sign in\nCopy the key\na < b\nc & d");
        assert_eq!(plain("less < more"), "less < more");
    }

    #[test]
    fn a_key_is_hidden_whatever_the_server_says_of_it() {
        let kind = |name: &str| {
            let field: ProviderField =
                serde_json::from_value(json!({ "name": name, "type": "textbox" }))
                    .unwrap_or_default();
            schema(&[field], "").remove(0).kind
        };
        assert_eq!(kind("apikey"), Kind::Secret);
        assert_eq!(kind("cookie"), Kind::Secret);
        assert_eq!(kind("baseUrl"), Kind::Text(Keyboard::Plain));
    }

    #[test]
    fn a_schema_becomes_lines_in_its_order() {
        let fields: Vec<ProviderField> = serde_json::from_value(json!([
            { "order": 2, "name": "apiKey", "label": "API key", "type": "password", "value": "x" },
            { "order": 1, "name": "url", "label": "URL", "type": "textbox", "value": "http://a" },
            { "order": 3, "name": "old", "label": "Old", "type": "textbox", "hidden": "hidden" },
            { "order": 4, "name": "cats", "label": "Categories", "type": "select", "value": [1],
              "selectOptions": [{ "value": 2, "name": "B", "order": 2 }, { "value": 1, "name": "A", "order": 1 }] },
            { "order": 5, "name": "seed", "label": "Seed ratio", "type": "number", "advanced": true }
        ]))
        .unwrap_or_default();
        let specs = schema(&fields, "");
        let labels: Vec<_> = specs.iter().map(|spec| spec.label.to_string()).collect();
        assert_eq!(labels, ["URL", "API key", "Categories", "Seed ratio"]);
        assert_eq!(specs[0].at, "/fields/1/value");
        assert_eq!(specs[1].kind, Kind::Secret);
        assert_eq!(
            specs[2].kind,
            Kind::Many(vec![Choice::new(1, "A"), Choice::new(2, "B")])
        );
        assert!(specs[3].advanced);
    }
}
