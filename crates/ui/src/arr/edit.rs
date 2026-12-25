//! Changing and deleting movies, series and artists.

use std::rc::Rc;

use api::{Arr, Artist, Movie, Series};
use gpui::prelude::*;
use gpui::{App, Entity, SharedString, div, px};
use model::{AppType, Write};
use serde_json::Value;

use super::item::{self, Refs, bulk_edit, bulk_specs, bulk_start, edit_specs, season_pass, words};
use crate::action::{self, Action};
use crate::form::{Form, sheet_title};
use crate::format;
use crate::kit::{Button, Checkbox, Row, col, line};
use crate::shell;

/// A form in a sheet, with one button that sends it.
pub fn form_sheet(
    title: impl Into<SharedString>,
    button: impl Into<SharedString>,
    form: Entity<Form>,
    key: &'static str,
    send: impl Fn(&Entity<Form>, &mut App) + 'static,
    cx: &mut App,
) {
    let (title, button, send) = (title.into(), button.into(), Rc::new(send));
    shell::sheet(
        move |_, cx| {
            let (form, send) = (form.clone(), send.clone());
            col()
                .child(sheet_title(title.clone(), cx))
                .child(form.clone())
                .child(
                    div().px(px(16.)).pt(px(12.)).child(
                        Button::filled("send", button.clone())
                            .wide()
                            .busy(action::running(key, cx))
                            .on_click(move |_, _, cx| send(&form, cx)),
                    ),
                )
                .into_any_element()
        },
        cx,
    );
}

/// Shows the server's answer to a sheet's button: closes it, or puts the error in the form.
pub fn send_form<T: serde::de::DeserializeOwned + Send + 'static>(
    form: &Entity<Form>,
    write: Write<T>,
    key: &'static str,
    done: impl Into<SharedString>,
    then: impl FnOnce(Option<T>, &mut App) + 'static,
    cx: &mut App,
) {
    let form = form.downgrade();
    Action::new(write)
        .key(key)
        .done(done)
        .then(move |answer, cx| {
            shell::close(cx);
            then(answer, cx);
        })
        .failed(move |error, cx| {
            form.update(cx, |form, cx| form.set_error(Some(error.to_string()), cx))
                .is_ok()
        })
        .run(cx);
}

/// Changes several at once. Each comes with whether it is monitored now.
pub fn edit_many(arr: &Arr, chosen: Vec<(i64, bool)>, refs: &Entity<Refs>, cx: &mut App) {
    let specs = bulk_specs(arr.app, refs.read(cx), cx);
    let form = cx.new(|cx| Form::new(arr, &bulk_start(), specs, cx));
    let words = words(arr.app);
    let title = format!(
        "Edit {}",
        format::count(chosen.len(), words.one, words.many)
    );
    let ids: Vec<_> = chosen.iter().map(|(id, _)| *id).collect();
    let arr = arr.clone();
    form_sheet(
        title,
        "Save",
        form,
        "edit many",
        move |form, cx| {
            let Some(write) = bulk_edit(&arr, &ids, form.read(cx).value()) else {
                return;
            };
            let episodes = season_pass(&arr, &chosen, form.read(cx).value());
            let then = move |_, cx: &mut App| {
                if let Some(episodes) = episodes {
                    Action::new(episodes).run(cx);
                }
            };
            send_form(form, write, "edit many", "Saved", then, cx);
        },
        cx,
    );
}

/// Turns the edited record into its request. The files follow a new path when `move_files` is on.
fn save(arr: &Arr, value: &Value, move_files: bool) -> Option<Write<Value>> {
    fn whole<T>(write: Write<T>) -> Write<Value> {
        let mut plain = Write::new(
            &write.raw.server,
            write.raw.method,
            write.raw.path.clone(),
            write.raw.description.clone(),
        );
        plain.raw = write.raw;
        plain
    }
    let value = value.clone();
    Some(match arr.app {
        AppType::Lidarr => {
            let artist: Artist = serde_json::from_value(value).ok()?;
            whole(api::lidarr::save_artist(arr, &artist, move_files))
        }
        AppType::Sonarr => {
            let series: Series = serde_json::from_value(value).ok()?;
            whole(api::sonarr::save_series(arr, &series, move_files))
        }
        _ => {
            let movie: Movie = serde_json::from_value(value).ok()?;
            whole(api::radarr::save_movie(arr, &movie, move_files))
        }
    })
}

/// Changes one. `record` is what the server sent.
pub fn edit_one(arr: &Arr, record: &impl serde::Serialize, refs: &Entity<Refs>, cx: &mut App) {
    let specs = edit_specs(arr.app, refs.read(cx), cx);
    let form = cx.new(|cx| Form::new(arr, record, specs, cx));
    let path = form.read(cx).at("/path").clone();
    let arr = arr.clone();
    form_sheet(
        "Edit",
        "Save",
        form,
        "edit one",
        move |form, cx| {
            if !form.read(cx).changed() {
                return shell::close(cx);
            }
            let moved = *form.read(cx).at("/path") != path;
            let (arr, form) = (arr.clone(), form.clone());
            let run = move |move_files: bool, cx: &mut App| {
                if let Some(write) = save(&arr, form.read(cx).value(), move_files) {
                    send_form(&form, write, "edit one", "Saved", |_, _| {}, cx);
                }
            };
            match moved {
                false => run(false, cx),
                true => ask_move(run, cx),
            }
        },
        cx,
    );
}

fn ask_move(run: impl Fn(bool, &mut App) + 'static, cx: &mut App) {
    let run = Rc::new(run);
    shell::dialog(
        move |_, cx| {
            let (stay, go) = (run.clone(), run.clone());
            shell::dialog_frame(
                "Move the files too?",
                div().child(crate::kit::said("text", "The path changed.")),
                [
                    Button::text("cancel", "Cancel").on_click(|_, _, cx| shell::close(cx)),
                    Button::text("stay", "Only the path").on_click(move |_, _, cx| {
                        shell::close(cx);
                        stay(false, cx);
                    }),
                    Button::text("move", "Move files").on_click(move |_, _, cx| {
                        shell::close(cx);
                        go(true, cx);
                    }),
                ],
                cx,
            )
        },
        cx,
    );
}

struct Delete {
    files: bool,
    exclude: bool,
}

/// Asks what to delete with the items, then does it.
pub fn delete_dialog(
    arr: &Arr,
    ids: Vec<i64>,
    title: Option<SharedString>,
    then: impl Fn(&mut App) + 'static,
    cx: &mut App,
) {
    let words = words(arr.app);
    let what = title.unwrap_or_else(|| format::count(ids.len(), words.one, words.many).into());
    let state = cx.new(|_| Delete {
        files: false,
        exclude: false,
    });
    let (arr, then) = (arr.clone(), Rc::new(then));
    shell::dialog(
        move |_, cx| {
            let (files, exclude) = {
                let state = state.read(cx);
                (state.files, state.exclude)
            };
            let (first, second) = (state.clone(), state.clone());
            let (arr, ids, then) = (arr.clone(), ids.clone(), then.clone());
            let check = |id: &'static str, label: &'static str, on: bool| {
                Row::new(id, label)
                    .leading(div().m(px(-12.)).child(Checkbox::new("check", on, label)))
            };
            shell::dialog_frame(
                format!("Delete {what}?"),
                col()
                    .mx(px(-16.))
                    .child(check("files", "Delete the files too", files).on_click(
                        move |_, _, cx| {
                            first.update(cx, |state, cx| {
                                state.files = !state.files;
                                cx.notify();
                            });
                        },
                    ))
                    .child(
                        check("exclude", "Keep import lists from adding it", exclude).on_click(
                            move |_, _, cx| {
                                second.update(cx, |state, cx| {
                                    state.exclude = !state.exclude;
                                    cx.notify();
                                });
                            },
                        ),
                    ),
                [
                    Button::text("cancel", "Cancel").on_click(|_, _, cx| shell::close(cx)),
                    Button::text("delete", "Delete")
                        .danger(true)
                        .on_click(move |_, _, cx| {
                            shell::close(cx);
                            let then = then.clone();
                            Action::new(item::delete(&arr, &ids, files, exclude))
                                .done("Deleted")
                                .then(move |_, cx| then(cx))
                                .run(cx);
                        }),
                ],
                cx,
            )
        },
        cx,
    );
}

/// A line of text and what it means, for facts about a file or an item.
pub fn fact(label: &'static str, text: impl Into<String>, cx: &App) -> Option<gpui::Div> {
    use crate::kit::Type as _;
    use crate::theme::ActiveTheme as _;
    let text = text.into();
    let scheme = cx.scheme();
    (!text.trim().is_empty()).then(|| {
        line()
            .items_start()
            .gap(px(16.))
            .px(px(16.))
            .py(px(4.))
            .body_medium()
            .child(
                div()
                    .flex_none()
                    .w(px(112.))
                    .text_color(scheme.on_surface_variant)
                    .child(label),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(scheme.on_surface)
                    .child(text),
            )
    })
}
