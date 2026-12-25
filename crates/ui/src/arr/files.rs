//! Files on the server: how one is described, corrected and deleted.

use api::{Arr, CustomFormat, Language, MediaInfo, QualityModel};
use gpui::prelude::*;
use gpui::{AnyElement, App, SharedString, div, px};
use model::{AppType, Write};
use serde_json::{Value, json};

use super::edit::{fact, form_sheet, send_form};
use crate::action::Action;
use crate::form::{Choice, Form, Kind, Spec, sheet_title};
use crate::format;
use crate::kit::{Button, Keyboard, Row, col, line};
use crate::load::Remote;
use crate::shell;

/// A movie file, episode file or track file.
#[derive(Clone, Debug, Default)]
pub struct File {
    pub id: i64,
    pub name: String,
    pub size: i64,
    pub quality: Option<QualityModel>,
    pub languages: Vec<Language>,
    pub formats: Vec<CustomFormat>,
    pub score: i64,
    pub group: String,
    pub edition: String,
    pub info: Option<MediaInfo>,
    pub below_cutoff: bool,
    pub added: api::When,
}

fn file_name(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned()
}

impl From<api::MovieFile> for File {
    fn from(file: api::MovieFile) -> Self {
        Self {
            id: file.id,
            name: file_name(if file.relative_path.is_empty() {
                &file.path
            } else {
                &file.relative_path
            }),
            size: file.size,
            quality: file.quality,
            languages: file.languages,
            formats: file.custom_formats,
            score: file.custom_format_score,
            group: file.release_group,
            edition: file.edition,
            info: file.media_info,
            below_cutoff: file.quality_cutoff_not_met,
            added: file.date_added,
        }
    }
}

impl From<api::EpisodeFile> for File {
    fn from(file: api::EpisodeFile) -> Self {
        Self {
            id: file.id,
            name: file_name(if file.relative_path.is_empty() {
                &file.path
            } else {
                &file.relative_path
            }),
            size: file.size,
            quality: file.quality,
            languages: file.languages,
            formats: file.custom_formats,
            score: file.custom_format_score,
            group: file.release_group,
            edition: String::new(),
            info: file.media_info,
            below_cutoff: file.quality_cutoff_not_met,
            added: file.date_added,
        }
    }
}

impl From<api::TrackFile> for File {
    fn from(file: api::TrackFile) -> Self {
        Self {
            id: file.id,
            name: file_name(&file.path),
            size: file.size,
            quality: file.quality,
            languages: Vec::new(),
            formats: file.custom_formats,
            score: file.custom_format_score,
            group: file.release_group,
            edition: String::new(),
            info: file.media_info,
            below_cutoff: file.quality_cutoff_not_met,
            added: file.date_added,
        }
    }
}

pub fn quality_name(quality: Option<&QualityModel>) -> String {
    let Some(model) = quality else {
        return String::new();
    };
    let name = model
        .quality
        .as_ref()
        .map(|quality| quality.name.clone())
        .unwrap_or_default();
    match &model.revision {
        Some(revision) if revision.is_repack => format!("{name} Repack"),
        Some(revision) if revision.version > 1 => format!("{name} Proper"),
        _ => name,
    }
}

pub fn language_names(languages: &[Language]) -> String {
    let names: Vec<_> = languages
        .iter()
        .map(|language| language.name.as_str())
        .collect();
    names.join(", ")
}

pub fn format_names(formats: &[CustomFormat]) -> String {
    let names: Vec<_> = formats.iter().map(|format| format.name.as_str()).collect();
    names.join(", ")
}

/// A custom format score with its sign, or nothing for zero.
pub fn score(score: i64) -> String {
    match score {
        0 => String::new(),
        score => format!("{score:+}"),
    }
}

impl File {
    pub fn details(&self) -> String {
        format::joined([
            quality_name(self.quality.as_ref()),
            format::bytes(self.size),
            language_names(&self.languages),
            score(self.score),
        ])
    }
}

fn delete(arr: &Arr, ids: &[i64]) -> Write {
    match arr.app {
        AppType::Lidarr => api::lidarr::delete_files(arr, ids),
        AppType::Sonarr => api::sonarr::delete_files(arr, ids),
        _ => api::radarr::delete_files(arr, ids),
    }
}

pub fn row(arr: &Arr, index: usize, file: &File, cx: &App) -> AnyElement {
    use crate::theme::ActiveTheme as _;
    let (arr, tapped) = (arr.clone(), file.clone());
    Row::new(("file", index), file.name.clone())
        .line(file.details())
        .when(file.below_cutoff, |row| {
            row.colored_line("Below the cutoff", cx.scheme().tertiary)
        })
        .on_click(move |_, _, cx| open(&arr, tapped.clone(), cx))
        .into_any_element()
}

/// Everything known about a file.
pub fn open(arr: &Arr, file: File, cx: &mut App) {
    let arr = arr.clone();
    shell::sheet(
        move |_, cx| {
            let info = file.info.clone().unwrap_or_default();
            let channels = match info.audio_channels {
                0. => String::new(),
                channels => format!("{channels:.1}"),
            };
            let audio = format::joined([
                info.audio_codec.clone(),
                channels,
                info.audio_languages.replace('/', ", "),
                info.audio_bit_rate.clone(),
                info.audio_sample_rate.clone(),
            ]);
            let video = format::joined([
                info.video_codec.clone(),
                info.resolution.clone(),
                info.video_dynamic_range_type.clone(),
                match info.video_fps {
                    0. => String::new(),
                    rate => format!("{rate} fps"),
                },
            ]);
            let facts = [
                fact("Quality", quality_name(file.quality.as_ref()), cx),
                fact("Size", format::bytes(file.size), cx),
                fact("Languages", language_names(&file.languages), cx),
                fact(
                    "Formats",
                    format::joined([format_names(&file.formats), score(file.score)]),
                    cx,
                ),
                fact("Group", file.group.clone(), cx),
                fact("Edition", file.edition.clone(), cx),
                fact("Video", video, cx),
                fact("Audio", audio, cx),
                fact("Subtitles", info.subtitles.replace('/', ", "), cx),
                fact("Length", info.run_time.clone(), cx),
                fact("Added", super::item::ago(&file.added), cx),
            ];
            let (edited, deleted) = ((arr.clone(), file.clone()), (arr.clone(), file.clone()));
            col()
                .child(sheet_title(file.name.clone(), cx))
                .children(facts.into_iter().flatten())
                .child(
                    line()
                        .px(px(12.))
                        .pt(px(8.))
                        .justify_end()
                        .child(Button::text("delete", "Delete").danger(true).on_click(
                            move |_, _, cx| {
                                let (arr, file) = deleted.clone();
                                let id = file.id;
                                shell::confirm(
                                    "Delete this file?",
                                    file.name,
                                    "Delete",
                                    move |_, cx| {
                                        shell::close(cx);
                                        Action::new(delete(&arr, &[id])).done("Deleted").run(cx);
                                    },
                                    cx,
                                );
                            },
                        ))
                        .child(Button::text("edit", "Correct").on_click(move |_, _, cx| {
                            shell::close(cx);
                            correct(&edited.0, &edited.1, cx);
                        })),
                )
                .into_any_element()
        },
        cx,
    );
}

/// Quality and languages as choices, for every form that corrects what a server guessed.
pub struct Guesses {
    pub qualities: gpui::Entity<Remote<Vec<api::QualityDefinition>>>,
    pub languages: gpui::Entity<Remote<Vec<Language>>>,
}

impl Guesses {
    pub fn new(arr: &Arr, cx: &mut App) -> Self {
        Self {
            qualities: Remote::map(arr.quality_definitions(), |list| list.items, cx),
            languages: Remote::map(arr.languages(), |list| list.items, cx),
        }
    }

    pub fn specs(&self, app: AppType, cx: &App) -> Vec<Spec> {
        let qualities = self.qualities.read(cx).value().cloned().unwrap_or_default();
        let languages = self.languages.read(cx).value().cloned().unwrap_or_default();
        let mut specs = vec![Spec::choice(
            "/quality",
            "Quality",
            qualities
                .iter()
                .rev()
                .filter_map(|definition| definition.quality.as_ref())
                .map(|quality| Choice::new(quality.id, quality.name.clone()))
                .collect(),
        )];
        if app != AppType::Lidarr {
            specs.push(Spec::new(
                "/languages",
                "Languages",
                Kind::Many(
                    languages
                        .iter()
                        .filter(|language| language.id > 0)
                        .map(|language| Choice::new(language.id, language.name.clone()))
                        .collect(),
                ),
            ));
        }
        specs.push(Spec::new(
            "/releaseGroup",
            "Release group",
            Kind::Text(Keyboard::Plain),
        ));
        specs
    }

    /// The quality with this id, at the revision the file already has.
    pub fn quality(
        &self,
        id: &Value,
        old: Option<&QualityModel>,
        cx: &App,
    ) -> Option<QualityModel> {
        let id = id.as_i64()?;
        let all = self.qualities.read(cx).value()?;
        let quality = all
            .iter()
            .filter_map(|definition| definition.quality.clone())
            .find(|quality| quality.id == id)?;
        let mut model = old.cloned().unwrap_or_default();
        model.quality = Some(quality);
        model.revision.get_or_insert(api::Revision {
            version: 1,
            ..api::Revision::default()
        });
        Some(model)
    }

    pub fn languages(&self, ids: &Value, cx: &App) -> Vec<Language> {
        let all = self.languages.read(cx).value().cloned().unwrap_or_default();
        let ids: Vec<_> = ids
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_i64)
            .collect();
        all.iter()
            .filter(|language| ids.contains(&language.id))
            .cloned()
            .collect()
    }
}

/// What the form of a guess starts from.
pub fn guess(quality: Option<&QualityModel>, languages: &[Language], group: &str) -> Value {
    let id = quality
        .and_then(|model| model.quality.as_ref())
        .map(|quality| quality.id);
    let languages: Vec<_> = languages.iter().map(|language| language.id).collect();
    json!({ "quality": id, "languages": languages, "releaseGroup": group })
}

fn correct(arr: &Arr, file: &File, cx: &mut App) {
    let guesses = std::rc::Rc::new(Guesses::new(arr, cx));
    let mut start = guess(file.quality.as_ref(), &file.languages, &file.group);
    start["edition"] = file.edition.clone().into();
    let form = cx.new(|cx| {
        let watch_both = |cx: &mut gpui::Context<Form>| {
            let (first, second) = (guesses.clone(), guesses.clone());
            let app = arr.app;
            let specs = move |guesses: &Guesses, cx: &App| {
                let mut specs = guesses.specs(app, cx);
                if app == AppType::Radarr {
                    specs.push(Spec::new("/edition", "Edition", Kind::Text(Keyboard::Text)));
                }
                specs
            };
            cx.observe(&guesses.qualities, move |form, _, cx| {
                let specs = specs(&first, cx);
                form.set_specs(specs, cx);
            })
            .detach();
            cx.observe(&guesses.languages, move |form, _, cx| {
                let specs = specs(&second, cx);
                form.set_specs(specs, cx);
            })
            .detach();
        };
        watch_both(cx);
        Form::new(arr, &start, guesses.specs(arr.app, cx), cx)
    });
    let (arr, file) = (arr.clone(), file.clone());
    form_sheet(
        "Correct",
        "Save",
        form,
        "correct file",
        move |form, cx| {
            let value = form.read(cx).value().clone();
            let quality = guesses.quality(&value["quality"], file.quality.as_ref(), cx);
            let languages = Some(guesses.languages(&value["languages"], cx))
                .filter(|languages| !languages.is_empty());
            let group = value["releaseGroup"].as_str().map(str::to_owned);
            let ids = vec![file.id];
            let write = match arr.app {
                AppType::Lidarr => api::lidarr::edit_files(
                    &arr,
                    &api::TrackFileList {
                        track_file_ids: ids,
                        quality,
                        release_group: group,
                        ..api::TrackFileList::default()
                    },
                ),
                AppType::Sonarr => api::sonarr::edit_files(
                    &arr,
                    &api::EpisodeFileList {
                        episode_file_ids: ids,
                        quality,
                        languages,
                        release_group: group,
                        ..api::EpisodeFileList::default()
                    },
                ),
                _ => api::radarr::edit_files(
                    &arr,
                    &api::MovieFileList {
                        movie_file_ids: ids,
                        quality,
                        languages,
                        release_group: group,
                        edition: value["edition"].as_str().map(str::to_owned),
                        ..api::MovieFileList::default()
                    },
                ),
            };
            send_form(form, write, "correct file", "Saved", |_, _| {}, cx);
        },
        cx,
    );
}

/// A line that fills in for a list of files that is empty.
pub fn none(text: impl Into<SharedString>, cx: &App) -> AnyElement {
    use crate::kit::Type as _;
    use crate::theme::ActiveTheme as _;
    div()
        .px(px(16.))
        .py(px(8.))
        .body_medium()
        .text_color(cx.scheme().on_surface_variant)
        .child(text.into())
        .into_any_element()
}
