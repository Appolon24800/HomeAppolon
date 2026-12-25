//! The page that edits one record of a server: a form, Save, and where they make sense Test and
//! Delete.

use std::rc::Rc;

use api::Arr;
use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, Entity, ScrollHandle, SharedString, Subscription, Window, div, px,
};
use model::{Error, Get, Write};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::action::{self, Action};
use crate::form::{Form, Spec};
use crate::kit::{Button, Icon, IconButton, Scaffold, form, line, skeleton_rows};
use crate::load::{self, Remote};
use crate::shell::{self, Page};

type Specs = Rc<dyn Fn(&Value, &App) -> Vec<Spec>>;
type Send = Rc<dyn Fn(&Value, bool) -> Option<Write<Value>>>;
type Drop = Rc<dyn Fn(&Value) -> Option<Write<Value>>>;
type Extra = Rc<dyn Fn(&Entity<Form>, &mut Window, &mut App) -> AnyElement>;
type Asks = Rc<dyn Fn(Value, &str) -> Option<Write<Value>>>;

/// What a record page edits and what it can do with it.
pub struct Record {
    title: SharedString,
    remote: Entity<Remote<Value>>,
    specs: Specs,
    save: Send,
    test: Option<Send>,
    delete: Option<(SharedString, Drop)>,
    extra: Option<Extra>,
    asks: Option<Asks>,
    /// Entities the lines read, such as profiles that arrive later.
    watched: Vec<Box<dyn Fn(&mut Context<RecordPage>) -> Subscription>>,
    /// Whether the record does not exist yet.
    new: bool,
    /// Whether a refused save can be forced.
    forces: bool,
    /// Whether the page closes once it is saved.
    closes: bool,
}

/// A request whose answer comes back as plain JSON.
pub fn plain<T>(write: Write<T>) -> Write<Value> {
    let raw = write.raw;
    let mut plain = Write::new(
        &raw.server,
        raw.method,
        raw.path.clone(),
        raw.description.clone(),
    );
    plain.raw = raw;
    plain
}

/// Reads a typed record as JSON, which keeps what this app does not know.
pub fn json_of<T>(get: Get<T>, cx: &mut App) -> Entity<Remote<Value>>
where
    T: DeserializeOwned + Serialize + std::marker::Send + 'static,
{
    Remote::map(
        get,
        |record| serde_json::to_value(record).unwrap_or_default(),
        cx,
    )
}

/// Turns the JSON of a form back into its record.
pub fn typed<T: DeserializeOwned>(value: &Value) -> Option<T> {
    serde_json::from_value(value.clone()).ok()
}

impl Record {
    pub fn new(
        title: impl Into<SharedString>,
        remote: Entity<Remote<Value>>,
        specs: impl Fn(&Value, &App) -> Vec<Spec> + 'static,
        save: impl Fn(&Value, bool) -> Option<Write<Value>> + 'static,
    ) -> Self {
        Self {
            title: title.into(),
            remote,
            specs: Rc::new(specs),
            save: Rc::new(save),
            test: None,
            delete: None,
            extra: None,
            asks: None,
            watched: Vec::new(),
            new: false,
            forces: false,
            closes: true,
        }
    }
    pub fn test(mut self, test: impl Fn(&Value, bool) -> Option<Write<Value>> + 'static) -> Self {
        self.test = Some(Rc::new(test));
        self
    }
    /// `question` asks before it is deleted.
    pub fn delete(
        mut self,
        question: impl Into<SharedString>,
        delete: impl Fn(&Value) -> Option<Write<Value>> + 'static,
    ) -> Self {
        self.delete = Some((question.into(), Rc::new(delete)));
        self
    }
    /// Something below the form that changes its value too.
    pub fn extra(
        mut self,
        extra: impl Fn(&Entity<Form>, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        self.extra = Some(Rc::new(extra));
        self
    }
    /// How the form asks the server for the choices of a field.
    pub fn asks(mut self, asks: impl Fn(Value, &str) -> Option<Write<Value>> + 'static) -> Self {
        self.asks = Some(Rc::new(asks));
        self
    }
    /// Works the lines out again when `entity` changes.
    pub fn watch<E: 'static>(mut self, entity: &Entity<E>) -> Self {
        let entity = entity.clone();
        self.watched.push(Box::new(move |cx| {
            cx.observe(&entity, |page, _, cx| page.arrange(cx))
        }));
        self
    }
    pub fn is_new(mut self) -> Self {
        self.new = true;
        self
    }
    pub fn forces(mut self) -> Self {
        self.forces = true;
        self
    }
    /// The page stays after saving, as the settings of a whole server do.
    pub fn stays(mut self) -> Self {
        self.closes = false;
        self
    }
}

pub struct RecordPage {
    arr: Arr,
    record: Record,
    form: Option<Entity<Form>>,
    /// The answer the form was made from.
    seen: usize,
    refused: bool,
    scroll: ScrollHandle,
    key: SharedString,
    _watch: Vec<Subscription>,
}

impl RecordPage {
    pub fn new(arr: Arr, record: Record, cx: &mut Context<Self>) -> Self {
        let mut watch = vec![cx.observe(&record.remote, |this: &mut Self, _, cx| this.read(cx))];
        watch.extend(record.watched.iter().map(|watch| watch(cx)));
        let mut this = Self {
            key: format!("record {}", cx.entity_id()).into(),
            arr,
            record,
            form: None,
            seen: 0,
            refused: false,
            scroll: ScrollHandle::new(),
            _watch: watch,
        };
        this.read(cx);
        this
    }

    /// Takes over a new answer, unless the user is in the middle of changing the old one.
    fn read(&mut self, cx: &mut Context<Self>) {
        let remote = self.record.remote.read(cx);
        let changed = self
            .form
            .as_ref()
            .is_some_and(|form| form.read(cx).changed());
        if let Some(value) = remote.value().cloned()
            && remote.version() != self.seen
            && !changed
        {
            self.seen = remote.version();
            let specs = (self.record.specs)(&value, cx);
            let (arr, asks) = (self.arr.clone(), self.record.asks.clone());
            let form = cx.new(|cx| {
                let form = Form::new(&arr, &*value, specs, cx);
                match asks {
                    Some(asks) => form.asks(move |value, action, _| asks(value, action)),
                    None => form,
                }
            });
            self._watch.push(cx.observe(&form, |_, _, cx| cx.notify()));
            // What a line shows may depend on another one, so they follow each change.
            self._watch
                .push(cx.subscribe(&form, |this: &mut Self, _, _, cx| {
                    this.refused = false;
                    this.arrange(cx);
                }));
            self.form = Some(form);
        }
        cx.notify();
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        if let Some(form) = self.form.clone() {
            let value = form.read(cx).value().clone();
            let specs = (self.record.specs)(&value, cx);
            form.update(cx, |form, cx| form.set_specs(specs, cx));
        }
    }

    fn send(&mut self, force: bool, cx: &mut Context<Self>) {
        let Some(form) = self.form.clone() else {
            return;
        };
        let value = form.read(cx).value().clone();
        let Some(write) = (self.record.save)(&value, force) else {
            return form.update(cx, |form, cx| {
                form.set_error(Some("Something is missing"), cx);
            });
        };
        let (page, failed_page, failed) = (cx.weak_entity(), cx.weak_entity(), form.downgrade());
        let closes = self.record.closes;
        Action::new(write)
            .key(self.key.clone())
            .done("Saved")
            .then(move |_, cx| {
                form.update(cx, |form, cx| form.saved(cx));
                if closes && page.upgrade().is_some() {
                    shell::finish(cx);
                }
            })
            .failed(move |error, cx| {
                let refused = matches!(error, Error::Rejected { .. });
                failed_page
                    .update(cx, |page, cx| {
                        page.refused = refused;
                        page.scroll.set_offset(gpui::point(px(0.), px(0.)));
                        cx.notify();
                    })
                    .ok();
                failed
                    .update(cx, |form, cx| form.set_error(Some(error.to_string()), cx))
                    .is_ok()
            })
            .run(cx);
    }

    fn run_test(&mut self, cx: &mut Context<Self>) {
        let (Some(form), Some(test)) = (self.form.clone(), self.record.test.clone()) else {
            return;
        };
        let value = form.read(cx).value().clone();
        let Some(write) = test(&value, false) else {
            return;
        };
        let (failed, page) = (form.downgrade(), cx.weak_entity());
        form.update(cx, |form, cx| form.set_error(None::<SharedString>, cx));
        Action::new(write)
            .key(format!("{} test", self.key))
            .done("It works")
            .failed(move |error, cx| {
                page.update(cx, |page, _| {
                    page.scroll.set_offset(gpui::point(px(0.), px(0.)));
                })
                .ok();
                failed
                    .update(cx, |form, cx| form.set_error(Some(error.to_string()), cx))
                    .is_ok()
            })
            .run(cx);
    }

    fn ask_delete(&mut self, cx: &mut Context<Self>) {
        let (Some(form), Some((question, delete))) = (self.form.clone(), &self.record.delete)
        else {
            return;
        };
        let (value, delete) = (form.read(cx).value().clone(), delete.clone());
        let name = value["name"].as_str().unwrap_or_default().to_owned();
        let page = cx.weak_entity();
        shell::confirm(
            question.clone(),
            name,
            "Delete",
            move |_, cx| {
                let page = page.clone();
                if let Some(write) = delete(&value) {
                    Action::new(write)
                        .done("Deleted")
                        .then(move |_, cx| {
                            // Its changes are about something that is gone.
                            page.update(cx, |page, _| page.form = None).ok();
                            if page.upgrade().is_some() {
                                shell::pop(cx);
                            }
                        })
                        .run(cx);
                }
            },
            cx,
        );
    }

    fn changed(&self, cx: &App) -> bool {
        self.form
            .as_ref()
            .is_some_and(|form| form.read(cx).changed())
    }
}

/// Asks before the changes of a page are lost, then leaves it.
pub fn ask_discard(discard: impl Fn(&mut App) + 'static, cx: &mut App) {
    shell::confirm(
        "Discard changes?",
        "",
        "Discard",
        move |_, cx| {
            discard(cx);
            shell::pop(cx);
        },
        cx,
    );
}

impl Page for RecordPage {
    fn back(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.changed(cx) {
            return false;
        }
        let this = cx.weak_entity();
        ask_discard(
            move |cx| {
                this.update(cx, |this, _| this.form = None).ok();
            },
            cx,
        );
        true
    }

    fn holds_back(&self, cx: &App) -> bool {
        self.changed(cx)
    }
}

impl Render for RecordPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let remote = self.record.remote.clone();
        let loading = |cx: &App| skeleton_rows(None, cx).into_any_element();
        let body = match (load::shown(&remote, cx, loading), self.form.clone()) {
            (Err(instead), _) => instead,
            (Ok(_), None) => div().into_any_element(),
            (Ok(_), Some(form_view)) => {
                let extra = self
                    .record
                    .extra
                    .clone()
                    .map(|extra| extra(&form_view, window, cx));
                let more = form_view.read(cx).has_advanced().then(|| {
                    let (toggled, on) = (form_view.clone(), form_view.read(cx).advanced());
                    line()
                        .px(px(4.))
                        .child(
                            Button::text(
                                "advanced",
                                if on { "Fewer options" } else { "More options" },
                            )
                            .on_click(move |_, _, cx| {
                                toggled.update(cx, |form, cx| form.toggle_advanced(cx));
                            }),
                        )
                        .into_any_element()
                });
                form(
                    "record",
                    &self.scroll,
                    [Some(form_view.into_any_element()), more, extra]
                        .into_iter()
                        .flatten(),
                )
                .into_any_element()
            }
        };
        let ready = self.form.is_some();
        let saving = action::running(&self.key, cx);
        let testing = action::running(&format!("{} test", self.key), cx);
        let changed = self.changed(cx) || self.record.new;
        let force = self.refused && self.record.forces;
        Scaffold::new(self.record.title.clone())
            .actions(
                (ready && self.record.delete.is_some() && !self.record.new).then(|| {
                    IconButton::new("delete", Icon::Delete, "Delete")
                        .on_click(cx.listener(|this, _, _, cx| this.ask_delete(cx)))
                        .into_any_element()
                }),
            )
            .actions((ready && self.record.test.is_some()).then(|| {
                Button::text("test", "Test")
                    .busy(testing)
                    .on_click(cx.listener(|this, _, _, cx| this.run_test(cx)))
                    .into_any_element()
            }))
            .actions(ready.then(|| {
                Button::text("save", if force { "Save anyway" } else { "Save" })
                    .busy(saving)
                    .disabled(!changed)
                    .on_click(cx.listener(move |this, _, _, cx| this.send(force, cx)))
                    .into_any_element()
            }))
            .body(body)
    }
}
