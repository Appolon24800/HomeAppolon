//! What renaming files, or writing their tags, would change.

use std::collections::HashSet;

use api::Arr;
use gpui::prelude::*;
use gpui::{Context, Entity, Subscription, Window, div, px};
use model::AppType;

use crate::action::{self, Action};
use crate::kit::{
    Button, Checkbox, Icon, IconButton, Scaffold, Section, SectionList, Sections, Type as _, col,
    empty, line, ripple, skeleton_rows,
};
use crate::load::{self, Remote};
use crate::shell::{self, Page};
use crate::theme::ActiveTheme as _;

/// One file with what it is called now and what it would be.
struct Change {
    file: i64,
    before: String,
    after: Vec<String>,
}

pub struct Rename {
    arr: Arr,
    item: i64,
    tags: bool,
    changes: Entity<Remote<Vec<Change>>>,
    /// Files the user left out.
    skipped: HashSet<i64>,
    list: Sections,
    _watch: Subscription,
}

impl Rename {
    pub fn new(arr: Arr, item: i64, part: Option<i64>, tags: bool, cx: &mut Context<Self>) -> Self {
        let change = |file: i64, before: String, after: String| Change {
            file,
            before,
            after: vec![after],
        };
        let changes: Entity<Remote<Vec<Change>>> = match (arr.app, tags) {
            (AppType::Lidarr, true) => Remote::map(
                api::lidarr::retag_preview(&arr, item, part),
                |list| {
                    list.into_iter()
                        .map(|track| Change {
                            file: track.track_file_id,
                            before: track.path,
                            after: track
                                .changes
                                .into_iter()
                                .map(|change| {
                                    format!(
                                        "{}: {} to {}",
                                        change.field,
                                        quoted(&change.old_value),
                                        quoted(&change.new_value)
                                    )
                                })
                                .collect(),
                        })
                        .collect::<Vec<_>>()
                },
                cx,
            ),
            (AppType::Lidarr, false) => Remote::map(
                api::lidarr::rename_preview(&arr, item, part),
                move |list| {
                    list.into_iter()
                        .map(|file| change(file.track_file_id, file.existing_path, file.new_path))
                        .collect()
                },
                cx,
            ),
            (AppType::Sonarr, _) => Remote::map(
                api::sonarr::rename_preview(&arr, item, part),
                move |list| {
                    list.into_iter()
                        .map(|file| change(file.episode_file_id, file.existing_path, file.new_path))
                        .collect()
                },
                cx,
            ),
            _ => Remote::map(
                api::radarr::rename_preview(&arr, item),
                move |list| {
                    list.into_iter()
                        .map(|file| change(file.movie_file_id, file.existing_path, file.new_path))
                        .collect()
                },
                cx,
            ),
        };
        let watch = cx.observe(&changes, |this: &mut Self, changes, cx| {
            let count = changes.read(cx).value().map_or(0, |all| all.len());
            this.list.set(vec![Section::new("", count)]);
            cx.notify();
        });
        Self {
            arr,
            item,
            tags,
            changes,
            skipped: HashSet::new(),
            list: Sections::default(),
            _watch: watch,
        }
    }

    fn files(&self, cx: &gpui::App) -> Vec<i64> {
        self.changes
            .read(cx)
            .value()
            .into_iter()
            .flat_map(|all| all.iter())
            .map(|change| change.file)
            .filter(|file| !self.skipped.contains(file))
            .collect()
    }

    fn run(&mut self, cx: &mut Context<Self>) {
        let files = self.files(cx);
        let write = match (self.arr.app, self.tags) {
            (AppType::Lidarr, true) => api::lidarr::retag_files(&self.arr, self.item, &files),
            (AppType::Lidarr, false) => api::lidarr::rename_files(&self.arr, self.item, &files),
            (AppType::Sonarr, _) => api::sonarr::rename_files(&self.arr, self.item, &files),
            _ => api::radarr::rename_files(&self.arr, self.item, &files),
        };
        let this = cx.weak_entity();
        Action::new(write)
            .key("rename")
            .done(if self.tags {
                "Writing tags"
            } else {
                "Renaming"
            })
            .then(move |_, cx| {
                if this.upgrade().is_some() {
                    shell::pop(cx);
                }
            })
            .run(cx);
    }
}

fn quoted(text: &str) -> String {
    match text.is_empty() {
        true => "nothing".to_owned(),
        false => format!("\"{text}\""),
    }
}

impl Page for Rename {}

impl Render for Rename {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scheme = cx.scheme();
        let count = self.files(cx).len();
        let total = self.changes.read(cx).value().map_or(0, |all| all.len());
        let (skipped, list) = (self.skipped.clone(), &self.list);
        let page = cx.entity();
        let tags = self.tags;
        let body = load::view(
            &self.changes.clone(),
            window,
            cx,
            |cx| skeleton_rows(Some((px(24.), px(24.))), cx).into_any_element(),
            |changes, _, cx| {
                if changes.is_empty() {
                    let text = if tags {
                        "The tags are right"
                    } else {
                        "The names are right"
                    };
                    return empty(Icon::CheckCircle, text, cx).into_any_element();
                }
                SectionList::new(list, move |_, row, _, cx| {
                    let Some(change) = changes.get(row) else {
                        return div().into_any_element();
                    };
                    let scheme = cx.scheme();
                    let on = !skipped.contains(&change.file);
                    let (page, file) = (page.clone(), change.file);
                    line()
                        .id(("change", row))
                        .role(gpui::Role::CheckBox)
                        .aria_label(change.after.join(", "))
                        .relative()
                        .w_full()
                        .items_start()
                        .gap(px(4.))
                        .pl(px(4.))
                        .pr(px(16.))
                        .py(px(4.))
                        .cursor_pointer()
                        .on_click(move |_, _, cx| {
                            page.update(cx, |this, cx| {
                                if !this.skipped.remove(&file) {
                                    this.skipped.insert(file);
                                }
                                cx.notify();
                            });
                        })
                        .child(Checkbox::new("check", on, "Change this file"))
                        .child(
                            col()
                                .flex_1()
                                .min_w_0()
                                .pt(px(12.))
                                .pb(px(8.))
                                .gap(px(2.))
                                .body_medium()
                                .child(
                                    div()
                                        .text_color(scheme.on_surface_variant)
                                        .child(change.before.clone()),
                                )
                                .children(change.after.iter().map(|text| {
                                    div().text_color(scheme.on_surface).child(text.clone())
                                })),
                        )
                        .child(ripple(scheme.on_surface, None))
                        .into_any_element()
                })
                .into_any_element()
            },
        );
        Scaffold::new(if tags { "Write tags" } else { "Rename files" })
            .actions((total > 1).then(|| {
                IconButton::new("all", Icon::SelectAll, "Select all")
                    .on_click(cx.listener(|this, _, _, cx| {
                        match this.skipped.is_empty() {
                            true => this.skipped = this.files(cx).into_iter().collect(),
                            false => this.skipped.clear(),
                        }
                        cx.notify();
                    }))
                    .into_any_element()
            }))
            .body(body)
            .when(total > 0, |page| {
                page.bottom(
                    line()
                        .flex_none()
                        .w_full()
                        .min_h(px(64.))
                        .px(px(16.))
                        .justify_end()
                        .bg(scheme.container)
                        .child(
                            Button::filled(
                                "run",
                                match tags {
                                    true => format!("Write tags of {count}"),
                                    false => format!("Rename {count}"),
                                },
                            )
                            .busy(action::running("rename", cx))
                            .disabled(count == 0)
                            .on_click(cx.listener(|this, _, _, cx| this.run(cx))),
                        ),
                )
            })
    }
}
