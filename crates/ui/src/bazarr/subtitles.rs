//! The episodes of a series, and the subtitles of one episode or movie.

use std::cmp::Reverse;
use std::sync::Arc;

use api::bazarr::{
    Subtitle, SubtitleChoice, SubtitleLanguage, SubtitleProfile, SubtitleResult, SubtitledEpisode,
    SubtitledMovie, SubtitledSeries, Video,
};
use api::{Arr, List, bazarr};
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, ScrollHandle, Subscription, Window, div, px};
use model::ServerId;

use super::library::{choose_profile, codes, sheet_frame};
use super::listing::Listing;
use super::system::show_text;
use super::{Page, mark, pill, subtitle_name, wanted_name};
use crate::action::{self, Action};
use crate::kit::{
    Button, Chip, Icon, IconButton, Radio, Row, Scaffold, Type as _, col, empty, form,
    group_header, line, linear_progress, pull, skeleton_rows, spinner, stale_line,
};
use crate::load::{self, Remote};
use crate::route::Route;
use crate::shell::{self, MenuItem};
use crate::theme::{ActiveTheme as _, healthy};
use crate::{Services, format};

/// The endings Bazarr reads.
const FILES: &[&str] = &[
    "application/x-subrip",
    "text/plain",
    "text/x-ssa",
    "application/octet-stream",
];

pub(super) struct Series {
    arr: Arr,
    id: i64,
    series: Entity<Remote<Option<SubtitledSeries>>>,
    profiles: Entity<Remote<List<SubtitleProfile>>>,
    episodes: Entity<Listing<SubtitledEpisode>>,
    missing_only: bool,
    _watch: [Subscription; 2],
}

impl Series {
    pub fn new(arr: Arr, id: i64, cx: &mut Context<Self>) -> Self {
        let series = Remote::map(bazarr::series(&arr, id), |all| all.into_iter().next(), cx);
        let profiles = Remote::new(bazarr::profiles(&arr), cx);
        let server = arr.id.clone();
        let episodes = Listing::whole(
            "bazarr-episodes",
            bazarr::episodes(&arr, id),
            |all| all.items,
            (Icon::Tv, "No episodes"),
            move |episode, _, cx| episode_row(episode, &server, cx),
            cx,
        );
        let mut this = Self {
            arr,
            id,
            _watch: [
                cx.observe(&series, |_, _, cx| cx.notify()),
                cx.observe(&profiles, |_, _, cx| cx.notify()),
            ],
            series,
            profiles,
            episodes,
            missing_only: false,
        };
        this.arrange(cx);
        this
    }

    /// The last season first, as new episodes are what lacks subtitles.
    fn arrange(&mut self, cx: &mut Context<Self>) {
        let missing_only = self.missing_only;
        self.episodes.update(cx, |list, cx| {
            list.arrange(
                Arc::new(move |episodes| {
                    let mut places: Vec<usize> = (0..episodes.len())
                        .filter(|place| {
                            !missing_only
                                || episodes
                                    .get(*place)
                                    .is_some_and(|episode| !episode.missing_subtitles.is_empty())
                        })
                        .collect();
                    places.sort_by_key(|place| {
                        episodes
                            .get(*place)
                            .map(|episode| (Reverse(episode.season), Reverse(episode.episode)))
                    });
                    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
                    for place in places {
                        let Some(episode) = episodes.get(place) else {
                            continue;
                        };
                        let title = match episode.season {
                            0 => "Specials".to_owned(),
                            season => format!("Season {season}"),
                        };
                        match groups.last_mut() {
                            Some((last, places)) if *last == title => places.push(place),
                            _ => groups.push((title, vec![place])),
                        }
                    }
                    groups
                }),
                cx,
            );
        });
        cx.notify();
    }

    fn run(&self, action: &'static str, done: &'static str, cx: &mut App) {
        Action::new(bazarr::series_action(&self.arr, self.id, action))
            .done(done)
            .run(cx);
    }

    fn menu(&self, at: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let item = |label: &'static str, icon: Icon, action: &'static str, done: &'static str| {
            let this = this.clone();
            MenuItem::new(label, move |_, cx| {
                this.update(cx, |this, cx| this.run(action, done, cx)).ok();
            })
            .icon(icon)
        };
        let profile = this.clone();
        let items = vec![
            item(
                "Search missing",
                Icon::Search,
                "search-missing",
                "Searching",
            ),
            item("Scan files", Icon::Folder, "scan-disk", "Scanning"),
            item("Synchronize subtitles", Icon::Sync, "sync", "Synchronizing"),
            MenuItem::new("Language profile", move |_, cx| {
                profile.update(cx, |this, cx| this.choose_profile(cx)).ok();
            })
            .icon(Icon::Translate),
        ];
        shell::menu(at, items, cx);
    }

    fn choose_profile(&self, cx: &mut Context<Self>) {
        let series = self.series.read(cx).value().cloned();
        let current = series
            .and_then(|series| series.as_ref().as_ref().map(|series| series.profile_id))
            .unwrap_or(0);
        let (arr, id) = (self.arr.clone(), self.id);
        choose_profile(
            self.profiles.clone(),
            Some(current),
            move |profile, cx| {
                Action::new(bazarr::set_series_profile(&arr, &[id], profile))
                    .done("Profile set")
                    .run(cx);
            },
            cx,
        );
    }
}

fn episode_row(episode: &SubtitledEpisode, server: &ServerId, cx: &App) -> AnyElement {
    let scheme = cx.scheme();
    let have = codes(
        episode
            .subtitles
            .iter()
            .map(|subtitle| (subtitle.code2.as_str(), subtitle.hi, subtitle.forced)),
    );
    let lacks = codes(
        episode
            .missing_subtitles
            .iter()
            .map(|language| (language.code2.as_str(), language.hi, language.forced)),
    );
    let route = Route::Bazarr {
        server: server.clone(),
        page: Page::Episode {
            series: episode.sonarr_series_id,
            id: episode.sonarr_episode_id,
        },
    };
    let mut row = Row::new(
        ("episode", episode.sonarr_episode_id as usize),
        format!("{}. {}", episode.episode, episode.title),
    )
    .on_click(move |_, _, cx| shell::open(route.clone(), cx));
    if !have.is_empty() {
        row = row.line(have);
    }
    if lacks.is_empty() {
        row = row.trailing(mark(Icon::CheckCircle.sized(px(20.), healthy())));
    } else {
        row = row.trailing(mark(pill(
            lacks,
            scheme.error_container,
            scheme.on_error_container,
        )));
    }
    row.into_any_element()
}

impl shell::Page for Series {}

impl Render for Series {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let series = self.series.read(cx).value().cloned();
        let series = series.as_ref().and_then(|series| series.as_ref().as_ref());
        let profile = series.and_then(|series| {
            let profiles = self.profiles.read(cx).value()?;
            profiles
                .iter()
                .find(|profile| profile.profile_id == series.profile_id)
                .map(|profile| profile.name.clone())
        });
        let title = series.map_or_else(|| "Series".to_owned(), |series| series.title.clone());
        let subtitle = series.map_or_else(String::new, |series| {
            format::joined([
                profile.unwrap_or_else(|| "No profile".to_owned()),
                match series.episode_missing_count {
                    0 => "Nothing missing".to_owned(),
                    missing => format!("{missing} missing"),
                },
            ])
        });
        Scaffold::new(title)
            .subtitle(subtitle)
            .action(
                IconButton::new("missing", Icon::FilterList, "Missing only")
                    .selected(self.missing_only)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.missing_only = !this.missing_only;
                        this.arrange(cx);
                    })),
            )
            .action(IconButton::new("more", Icon::MoreVert, "More").on_click(
                cx.listener(|this, event: &gpui::ClickEvent, _, cx| {
                    this.menu(event.position(), cx)
                }),
            ))
            .body(self.episodes.clone())
    }
}

/// What the page needs of an episode or a movie.
struct Shown {
    title: String,
    line: String,
    path: String,
    scene_name: String,
    audio: String,
    subtitles: Vec<Subtitle>,
    missing: Vec<SubtitleLanguage>,
}

fn audio(languages: &[SubtitleLanguage]) -> String {
    let names: Vec<&str> = languages
        .iter()
        .map(|language| language.name.as_str())
        .collect();
    names.join(", ")
}

impl Shown {
    fn episode(episode: SubtitledEpisode) -> Self {
        Self {
            line: format!("{}x{:02}", episode.season, episode.episode),
            audio: audio(&episode.audio_language),
            title: episode.title,
            path: episode.path,
            scene_name: episode.scene_name,
            subtitles: episode.subtitles,
            missing: episode.missing_subtitles,
        }
    }

    fn movie(movie: SubtitledMovie) -> Self {
        Self {
            line: movie.year,
            audio: audio(&movie.audio_language),
            title: movie.title,
            path: movie.path,
            scene_name: movie.scene_name,
            subtitles: movie.subtitles,
            missing: movie.missing_subtitles,
        }
    }
}

pub(super) struct VideoPage {
    arr: Arr,
    video: Video,
    shown: Entity<Remote<Option<Shown>>>,
    profiles: Entity<Remote<List<SubtitleProfile>>>,
    scroll: ScrollHandle,
    /// The file that waits for its language in the upload sheet.
    upload: Upload,
    _watch: Subscription,
}

#[derive(Clone, Default)]
struct Upload {
    file: Option<std::path::PathBuf>,
    language: Option<String>,
    hi: bool,
    forced: bool,
}

impl VideoPage {
    pub fn new(arr: Arr, video: Video, cx: &mut Context<Self>) -> Self {
        let shown = match video {
            Video::Movie(id) => Remote::map(
                bazarr::movie(&arr, id),
                move |all| {
                    all.into_iter()
                        .find(|movie| movie.radarr_id == id)
                        .map(Shown::movie)
                },
                cx,
            ),
            // The answer for the whole series is stored already.
            Video::Episode { series, episode } => Remote::map(
                bazarr::episodes(&arr, series),
                move |all| {
                    all.into_iter()
                        .find(|item| item.sonarr_episode_id == episode)
                        .map(Shown::episode)
                },
                cx,
            ),
        };
        Self {
            _watch: cx.observe(&shown, |_, _, cx| cx.notify()),
            profiles: Remote::new(bazarr::profiles(&arr), cx),
            arr,
            video,
            shown,
            scroll: ScrollHandle::new(),
            upload: Upload::default(),
        }
    }

    fn download(&self, language: &SubtitleLanguage, cx: &mut App) {
        let choice = SubtitleChoice {
            language: language.code2.clone(),
            forced: language.forced,
            hi: language.hi,
        };
        Action::new(bazarr::download(&self.arr, self.video, &choice))
            .key(download_key(self.video, language))
            .done(format!("Searching {}", wanted_name(language)))
            .run(cx);
    }

    fn delete(&self, subtitle: &Subtitle, cx: &mut App) {
        let write = bazarr::delete(&self.arr, self.video, subtitle);
        shell::confirm(
            "Delete this subtitle?",
            subtitle_name(subtitle),
            "Delete",
            move |_, cx| Action::new(write.clone()).done("Deleted").run(cx),
            cx,
        );
    }

    fn subtitle_menu(
        &self,
        subtitle: &Subtitle,
        at: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        let this = cx.weak_entity();
        let (arr, path) = (self.arr.clone(), subtitle.path.clone());
        let mut items = vec![
            MenuItem::new("View", move |_, cx| view_file(&arr, &path, cx)).icon(Icon::Visibility),
        ];
        for (label, icon, action) in [
            ("Synchronize", Icon::Sync, "sync"),
            ("Remove hearing impaired text", Icon::Hearing, "remove_HI"),
            ("Remove style tags", Icon::ContentCut, "remove_tags"),
            ("Fix common errors", Icon::AutoAwesome, "common"),
            ("Fix uppercase", Icon::Edit, "fix_uppercase"),
        ] {
            let write = bazarr::modify(&self.arr, self.video, subtitle, action);
            items.push(
                MenuItem::new(label, move |_, cx| {
                    Action::new(write.clone()).done("Done").run(cx);
                })
                .icon(icon),
            );
        }
        let subtitle = subtitle.clone();
        items.push(
            MenuItem::new("Delete", move |_, cx| {
                this.update(cx, |this, cx| this.delete(&subtitle, cx)).ok();
            })
            .icon(Icon::Delete)
            .danger(),
        );
        shell::menu(at, items, cx);
    }

    fn search(&self, cx: &mut Context<Self>) {
        let (arr, video) = (self.arr.clone(), self.video);
        // The best result first. The answer has them in the order of the providers.
        let results = Remote::map(
            bazarr::search(&arr, video),
            |results| {
                let mut results = results.items;
                results.sort_by(|a, b| b.score.total_cmp(&a.score));
                results
            },
            cx,
        );
        shell::sheet(
            move |window, cx| {
                let arr = arr.clone();
                let body = load::view(
                    &results,
                    window,
                    cx,
                    |cx| {
                        col()
                            .p(px(16.))
                            .gap(px(12.))
                            .child(linear_progress(None, cx))
                            .child(
                                div()
                                    .body_medium()
                                    .text_color(cx.scheme().on_surface_variant)
                                    .child("Asking the providers"),
                            )
                            .into_any_element()
                    },
                    move |results, _, cx| search_results(&arr, video, &results, cx),
                );
                sheet_frame("Search subtitles", body, cx)
            },
            cx,
        );
    }

    fn pick(&self, cx: &mut Context<Self>) {
        let file = cx.global::<Services>().platform.pick_file(FILES);
        cx.spawn(async move |this, cx| {
            let Some(file) = file.await else { return };
            this.update(cx, |this, cx| {
                this.upload.file = Some(file);
                this.open_upload(cx);
            })
            .ok();
        })
        .detach();
    }

    fn open_upload(&self, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let languages = Remote::map(
            bazarr::languages(&self.arr),
            |all| {
                all.into_iter()
                    .filter(|language| language.enabled)
                    .collect::<Vec<_>>()
            },
            cx,
        );
        shell::sheet(
            move |window, cx| {
                let this = this.clone();
                let body = load::view(
                    &languages,
                    window,
                    cx,
                    |cx| {
                        div()
                            .p(px(24.))
                            .child(linear_progress(None, cx))
                            .into_any_element()
                    },
                    move |languages, _, cx| upload_form(&this, &languages, cx),
                );
                sheet_frame("Upload a subtitle", body, cx)
            },
            cx,
        );
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        let Upload {
            file: Some(file),
            language: Some(language),
            hi,
            forced,
        } = std::mem::take(&mut self.upload)
        else {
            return;
        };
        let name = file
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "subtitle.srt".to_owned());
        let choice = SubtitleChoice {
            language,
            forced,
            hi,
        };
        shell::close(cx);
        Action::new(bazarr::upload(&self.arr, self.video, &choice, file, &name))
            .done("Uploaded")
            .run(cx);
    }
}

fn download_key(video: Video, language: &SubtitleLanguage) -> String {
    format!(
        "subtitle {video:?} {} {} {}",
        language.code2, language.hi, language.forced
    )
}

/// The language and kind of the file about to be sent.
fn upload_form(
    this: &gpui::WeakEntity<VideoPage>,
    languages: &[SubtitleLanguage],
    cx: &mut App,
) -> AnyElement {
    let Some(page) = this.upgrade() else {
        return gpui::Empty.into_any_element();
    };
    let upload = page.read(cx).upload.clone();
    let name = upload
        .file
        .as_ref()
        .and_then(|file| file.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let edit = |change: Box<dyn Fn(&mut Upload)>| {
        let page = page.clone();
        move |cx: &mut App| {
            page.update(cx, |page, cx| {
                change(&mut page.upload);
                cx.notify();
            });
        }
    };
    let rows = languages.iter().enumerate().map(|(place, language)| {
        let code = language.code2.clone();
        let choose = edit(Box::new(move |upload| upload.language = Some(code.clone())));
        Row::new(("language", place), language.name.clone())
            .leading(Radio(upload.language.as_ref() == Some(&language.code2)))
            .on_click(move |_, _, cx| choose(cx))
    });
    let hi = edit(Box::new(|upload| upload.hi = !upload.hi));
    let forced = edit(Box::new(|upload| upload.forced = !upload.forced));
    let send = page.clone();
    col()
        .min_h_0()
        .child(
            div()
                .px(px(16.))
                .pb(px(8.))
                .body_medium()
                .text_color(cx.scheme().on_surface_variant)
                .child(div().truncate().child(name)),
        )
        .child(
            col()
                .id("languages")
                .min_h_0()
                .overflow_y_scroll()
                .children(rows),
        )
        .child(
            line()
                .flex_none()
                .flex_wrap()
                .gap(px(8.))
                .px(px(16.))
                .child(
                    Chip::new("hi", "Hearing impaired")
                        .selected(upload.hi)
                        .on_click(move |_, _, cx| hi(cx)),
                )
                .child(
                    Chip::new("forced", "Forced")
                        .selected(upload.forced)
                        .on_click(move |_, _, cx| forced(cx)),
                ),
        )
        .child(
            line()
                .flex_none()
                .justify_end()
                .px(px(16.))
                .pt(px(8.))
                .child(
                    Button::filled("send", "Upload")
                        .disabled(upload.language.is_none())
                        .on_click(move |_, _, cx| send.update(cx, |page, cx| page.send(cx))),
                ),
        )
        .into_any_element()
}

fn search_results(
    arr: &Arr,
    video: Video,
    results: &Arc<Vec<SubtitleResult>>,
    cx: &App,
) -> AnyElement {
    if results.is_empty() {
        return div()
            .h(px(200.))
            .child(empty(Icon::Subtitles, "No provider has one", cx))
            .into_any_element();
    }
    let (arr, results) = (arr.clone(), results.clone());
    let count = results.len();
    // A provider can answer with hundreds, so only the rows in view exist.
    gpui::uniform_list("results", count, move |range, _, cx| {
        range
            .filter_map(|place| {
                let result = results.get(place)?;
                Some(result_row(&arr, video, place, result, cx))
            })
            .collect()
    })
    .h(px((count as f32 * RESULT_HEIGHT).min(480.)))
    .into_any_element()
}

const RESULT_HEIGHT: f32 = 72.;

fn result_row(
    arr: &Arr,
    video: Video,
    place: usize,
    result: &SubtitleResult,
    cx: &App,
) -> AnyElement {
    let scheme = cx.scheme();
    let yes = |word: &str| word.eq_ignore_ascii_case("true");
    let release = result.release_info.first().cloned().unwrap_or_default();
    let title = match release.is_empty() {
        true => result.provider.clone(),
        false => release,
    };
    let key = format!("result {} {}", result.provider, result.subtitle);
    let busy = action::running(&key, cx);
    let write = bazarr::download_result(arr, video, result);
    let score = result.score.round() as i64;
    let color = match score {
        90.. => healthy(),
        _ => scheme.on_surface_variant,
    };
    div()
        .h(px(RESULT_HEIGHT))
        .overflow_hidden()
        .child(
            Row::new(("result", place), title)
                .single()
                .line(format::joined([
                    result.language.to_uppercase(),
                    match yes(&result.hearing_impaired) {
                        true => "Hearing impaired".to_owned(),
                        false => String::new(),
                    },
                    match yes(&result.forced) {
                        true => "Forced".to_owned(),
                        false => String::new(),
                    },
                    result.provider.clone(),
                    result.uploader.clone(),
                ]))
                .trailing(
                    line()
                        .gap(px(4.))
                        .child(
                            div()
                                .label_large()
                                .text_color(color)
                                .child(format!("{score}%")),
                        )
                        .child(
                            IconButton::new("download", Icon::Download, "Download")
                                .disabled(busy)
                                .on_click(move |_, _, cx| {
                                    Action::new(write.clone())
                                        .key(key.clone())
                                        .done("Downloaded")
                                        .then(|_, cx| shell::close(cx))
                                        .run(cx);
                                }),
                        ),
                ),
        )
        .into_any_element()
}

/// The text of a subtitle file.
fn view_file(arr: &Arr, path: &str, cx: &mut App) {
    let text = Remote::map(
        bazarr::contents(arr, path),
        |answer| {
            let mut lines = Vec::new();
            collect_text(&answer, &mut lines);
            lines
        },
        cx,
    );
    shell::sheet(
        move |window, cx| {
            let body =
                load::view(
                    &text,
                    window,
                    cx,
                    |cx| {
                        div()
                            .p(px(24.))
                            .child(linear_progress(None, cx))
                            .into_any_element()
                    },
                    |lines, _, cx| {
                        if lines.is_empty() {
                            return div()
                                .h(px(200.))
                                .child(empty(Icon::Description, "The file is empty", cx))
                                .into_any_element();
                        }
                        let color = cx.scheme().on_surface;
                        gpui::uniform_list("lines", lines.len(), move |range, _, _| {
                            range
                                .filter_map(|place| {
                                    Some(
                                        div().px(px(16.)).body_medium().text_color(color).child(
                                            div().truncate().child(lines.get(place)?.clone()),
                                        ),
                                    )
                                })
                                .collect()
                        })
                        .h(px(480.))
                        .into_any_element()
                    },
                );
            sheet_frame("Subtitle", body, cx)
        },
        cx,
    );
}

/// Bazarr answers with the parsed lines, and its versions nest them differently.
fn collect_text(value: &serde_json::Value, lines: &mut Vec<String>) {
    use serde_json::Value;
    match value {
        Value::String(text) => lines.extend(text.lines().map(str::to_owned)),
        Value::Array(items) => items.iter().for_each(|item| collect_text(item, lines)),
        Value::Object(fields) => {
            match fields.get("content").or_else(|| fields.get("text")) {
                Some(text) => collect_text(text, lines),
                None => fields
                    .get("data")
                    .into_iter()
                    .for_each(|data| collect_text(data, lines)),
            };
        }
        _ => {}
    }
}

impl shell::Page for VideoPage {}

impl Render for VideoPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let remote = self.shown.clone();
        let stale = remote.read(cx).stale();
        let shown = remote.read(cx).value().cloned();
        let shown = shown.as_ref().and_then(|shown| shown.as_ref().as_ref());
        let title = shown.map_or_else(|| "Subtitles".to_owned(), |shown| shown.title.clone());
        let subtitle = shown.map(|shown| shown.line.clone()).unwrap_or_default();
        let (this, video) = (cx.entity(), self.video);
        let scroll = self.scroll.clone();
        let body = load::view(
            &remote,
            window,
            cx,
            |cx| skeleton_rows(None, cx).into_any_element(),
            move |shown, _, cx| match shown.as_ref() {
                Some(shown) => content(&this, video, shown, stale, &scroll, cx),
                None => empty(Icon::Subtitles, "Not in Bazarr any more", cx).into_any_element(),
            },
        );
        let (refreshing, top) = (remote.read(cx).refreshing(), self.scroll.clone());
        let is_movie = matches!(self.video, Video::Movie(_));
        Scaffold::new(title)
            .subtitle(subtitle)
            .action(
                IconButton::new("search", Icon::ManageSearch, "Search subtitles")
                    .on_click(cx.listener(|this, _, _, cx| this.search(cx))),
            )
            .action(
                IconButton::new("upload", Icon::Upload, "Upload a subtitle")
                    .on_click(cx.listener(|this, _, _, cx| this.pick(cx))),
            )
            .actions(is_movie.then(|| {
                IconButton::new("more", Icon::MoreVert, "More")
                    .on_click(cx.listener(|this, event: &gpui::ClickEvent, _, cx| {
                        this.movie_menu(event.position(), cx);
                    }))
                    .into_any_element()
            }))
            .body(pull::refreshable(
                "subtitles",
                refreshing,
                move || top.offset().y >= px(0.),
                move |_, cx| load::refresh(&remote, cx),
                body,
            ))
    }
}

impl VideoPage {
    fn movie_menu(&self, at: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        let Video::Movie(id) = self.video else { return };
        let item = |label: &'static str, icon: Icon, action: &'static str, done: &'static str| {
            let write = bazarr::movie_action(&self.arr, id, action);
            MenuItem::new(label, move |_, cx| {
                Action::new(write.clone()).done(done).run(cx);
            })
            .icon(icon)
        };
        let this = cx.weak_entity();
        let items = vec![
            item(
                "Search missing",
                Icon::Search,
                "search-missing",
                "Searching",
            ),
            item("Scan files", Icon::Folder, "scan-disk", "Scanning"),
            item("Synchronize subtitles", Icon::Sync, "sync", "Synchronizing"),
            MenuItem::new("Language profile", move |_, cx| {
                this.update(cx, |this, cx| {
                    let arr = this.arr.clone();
                    choose_profile(
                        this.profiles.clone(),
                        None,
                        move |profile, cx| {
                            Action::new(bazarr::set_movie_profile(&arr, &[id], profile))
                                .done("Profile set")
                                .run(cx);
                        },
                        cx,
                    );
                })
                .ok();
            })
            .icon(Icon::Translate),
        ];
        shell::menu(at, items, cx);
    }
}

fn content(
    this: &Entity<VideoPage>,
    video: Video,
    shown: &Shown,
    stale: Option<String>,
    scroll: &ScrollHandle,
    cx: &mut App,
) -> AnyElement {
    let mut rows: Vec<AnyElement> = Vec::new();
    rows.extend(stale.map(|text| stale_line(text, cx).into_any_element()));
    if !shown.missing.is_empty() {
        rows.push(group_header("Missing", cx).into_any_element());
    }
    for (place, language) in shown.missing.iter().enumerate() {
        let busy = action::running(&download_key(video, language), cx);
        let (page, wanted) = (this.clone(), language.clone());
        let button: AnyElement = match busy {
            true => line()
                .size(px(48.))
                .justify_center()
                .child(spinner(px(24.), cx.scheme().primary))
                .into_any_element(),
            false => IconButton::new("get", Icon::Download, "Find and download")
                .on_click(move |_, _, cx| {
                    page.update(cx, |page, cx| page.download(&wanted, cx));
                })
                .into_any_element(),
        };
        rows.push(
            Row::new(("missing", place), wanted_name(language))
                .icon(Icon::Subtitles, cx)
                .trailing(button)
                .into_any_element(),
        );
    }
    rows.push(group_header("Subtitles", cx).into_any_element());
    if shown.subtitles.is_empty() {
        rows.push(Row::new("none", "None").disabled(true).into_any_element());
    }
    for (place, subtitle) in shown.subtitles.iter().enumerate() {
        // A track inside the video can only be shown.
        let embedded = subtitle.path.is_empty();
        let detail = match (embedded, subtitle.file_size) {
            (true, _) => "In the video".to_owned(),
            (false, 0) => file_name(&subtitle.path).to_owned(),
            (false, size) => {
                format::joined([file_name(&subtitle.path).to_owned(), format::bytes(size)])
            }
        };
        let mut row = Row::new(("subtitle", place), subtitle_name(subtitle))
            .icon(Icon::Description, cx)
            .line(detail);
        if !embedded {
            let (page, subtitle) = (this.clone(), subtitle.clone());
            row = row.trailing(
                IconButton::new("subtitle-more", Icon::MoreVert, "More").on_click(
                    move |event: &gpui::ClickEvent, _, cx| {
                        page.update(cx, |page, cx| {
                            page.subtitle_menu(&subtitle, event.position(), cx);
                        });
                    },
                ),
            );
        }
        rows.push(row.into_any_element());
    }
    rows.push(group_header("File", cx).into_any_element());
    for (id, name, value) in [
        ("audio", "Audio", &shown.audio),
        ("path", "Path", &shown.path),
        ("scene", "Release", &shown.scene_name),
    ] {
        if !value.is_empty() {
            // A path is longer than the line, so a tap shows all of it.
            let text = value.clone();
            rows.push(
                Row::new(id, name)
                    .line(value.clone())
                    .on_click(move |_, _, cx| show_text(name, text.clone(), cx))
                    .into_any_element(),
            );
        }
    }
    form("video", scroll, rows).into_any_element()
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{collect_text, file_name};

    #[test]
    fn reads_the_text_of_a_file_in_any_nesting() {
        let mut lines = Vec::new();
        collect_text(
            &json!({"data": [{"content": "Hello\nthere"}, {"text": "you"}, {"start": 1}]}),
            &mut lines,
        );
        assert_eq!(lines, ["Hello", "there", "you"]);
    }

    #[test]
    fn names_a_file_of_any_system() {
        assert_eq!(file_name("/tv/a/b.srt"), "b.srt");
        assert_eq!(file_name("D:\\tv\\b.srt"), "b.srt");
        assert_eq!(file_name("b.srt"), "b.srt");
    }
}
