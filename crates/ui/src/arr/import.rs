//! Import by hand: files in a folder or of a download, what each belongs to, and taking them.

use std::rc::Rc;
use std::sync::Arc;

use api::{Arr, ImportCandidate, ImportChoice, ImportMode, ImportSource, RejectionKind};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, Entity, SharedString, Subscription, Window, div, px, uniform_list,
};
use model::AppType;

use super::edit::form_sheet;
use super::files::{Guesses, guess, language_names, quality_name};
use super::item::{self, Item, words};
use crate::action::{self, Action};
use crate::form::{Form, browse, sheet_title};
use crate::format;
use crate::kit::{
    Button, Checkbox, Chip, FieldEvent, Icon, IconButton, Keyboard, Poster, Row, Scaffold, Section,
    SectionList, Sections, TextField, col, empty, line, skeleton_rows,
};
use crate::load::{self, Remote};
use crate::shell::{self, MenuItem, Page};
use crate::theme::ActiveTheme as _;

struct Found {
    candidate: ImportCandidate,
    choice: ImportChoice,
    /// What the file belongs to, in words.
    item: String,
    parts: String,
    picked: bool,
}

impl Found {
    fn new(candidate: ImportCandidate) -> Self {
        let choice = ImportChoice::from(&candidate);
        let item = candidate
            .movie
            .as_ref()
            .map(|movie| movie.title_and_year())
            .or(candidate.series.as_ref().map(|series| series.title.clone()))
            .or(candidate
                .artist
                .as_ref()
                .map(|artist| artist.artist_name.clone()))
            .unwrap_or_default();
        let episodes: Vec<_> = candidate
            .episodes
            .iter()
            .map(|episode| episode.code())
            .collect();
        let parts = match &candidate.album {
            Some(album) => format::joined([
                album.title.clone(),
                match candidate.tracks.len() {
                    0 => String::new(),
                    count => format::count(count, "track", "tracks"),
                },
            ]),
            None => episodes.join(", "),
        };
        Self {
            picked: candidate.rejections.is_empty(),
            candidate,
            choice,
            item,
            parts,
        }
    }

    /// Whether the server would know where to put it.
    fn ready(&self, app: AppType) -> bool {
        self.choice.quality.is_some()
            && match app {
                AppType::Lidarr => {
                    self.choice.artist_id.is_some()
                        && self.choice.album_id.is_some()
                        && !self.choice.track_ids.is_empty()
                }
                AppType::Sonarr => {
                    self.choice.series_id.is_some() && !self.choice.episode_ids.is_empty()
                }
                _ => self.choice.movie_id.is_some(),
            }
    }
}

pub struct Import {
    arr: Arr,
    source: ImportSource,
    remote: Option<Entity<Remote<Vec<ImportCandidate>>>>,
    /// The answer the rows were made from.
    seen: usize,
    rows: Vec<Found>,
    guesses: Rc<Guesses>,
    mode: ImportMode,
    list: Sections,
    _watch: Option<Subscription>,
}

impl Import {
    pub fn new(
        arr: Arr,
        folder: String,
        download: String,
        item: Option<i64>,
        season: Option<i64>,
        cx: &mut Context<Self>,
    ) -> Self {
        let some = |text: String| (!text.is_empty()).then_some(text);
        let guesses = Rc::new(Guesses::new(&arr, cx));
        let mut this = Self {
            source: ImportSource {
                folder: some(folder),
                download_id: some(download),
                item,
                season,
                replace_existing: item.is_some(),
            },
            arr,
            remote: None,
            seen: 0,
            rows: Vec::new(),
            guesses,
            mode: ImportMode::Auto,
            list: Sections::default(),
            _watch: None,
        };
        if this.source != ImportSource::default() {
            this.scan(cx);
        }
        this
    }

    fn scan(&mut self, cx: &mut Context<Self>) {
        let remote = Remote::map(
            self.arr.import_candidates(&self.source),
            |list| list.items,
            cx,
        );
        self._watch = Some(cx.observe(&remote, |this: &mut Self, remote, cx| {
            let remote = remote.read(cx);
            // Only a new answer replaces what the user changed.
            if remote.version() != this.seen
                && let Some(all) = remote.value()
            {
                this.seen = remote.version();
                this.rows = all.iter().cloned().map(Found::new).collect();
                this.list.set(vec![Section::new("", this.rows.len())]);
            }
            cx.notify();
        }));
        self.seen = 0;
        self.rows.clear();
        self.remote = Some(remote);
        cx.notify();
    }

    fn choose_folder(&mut self, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let start = self.source.folder.clone().unwrap_or_default();
        browse(
            &self.arr.clone(),
            start,
            false,
            move |path, cx| {
                this.update(cx, |this, cx| {
                    this.source = ImportSource {
                        folder: Some(path),
                        ..ImportSource::default()
                    };
                    this.scan(cx);
                })
                .ok();
            },
            cx,
        );
    }

    /// Lets the server judge the changed rows again.
    fn check(&mut self, places: Vec<usize>, cx: &mut Context<Self>) {
        let choices: Vec<_> = places
            .iter()
            .filter_map(|place| self.rows.get(*place))
            .filter(|row| row.ready(self.arr.app))
            .map(|row| row.choice.clone())
            .collect();
        cx.notify();
        if choices.is_empty() {
            return;
        }
        let this = cx.weak_entity();
        Action::new(self.arr.check_import(&choices))
            .then(move |answer, cx| {
                this.update(cx, |this, cx| {
                    for judged in answer.flatten().into_iter().flatten() {
                        let row = this.rows.iter_mut().find(|row| {
                            row.candidate.path == judged.path
                                || row.candidate.id == judged.id && judged.id != 0
                        });
                        if let Some(row) = row {
                            row.candidate.rejections = judged.rejections;
                        }
                    }
                    cx.notify();
                })
                .ok();
            })
            .run(cx);
    }

    fn assign(&mut self, places: Vec<usize>, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let arr = self.arr.clone();
        pick_item(
            &self.arr.clone(),
            move |item, cx| {
                let (arr, places, this) = (arr.clone(), places.clone(), this.clone());
                let name = item.title.to_string();
                let id = item.id;
                match arr.app {
                    AppType::Radarr => {
                        this.update(cx, |this, cx| {
                            for place in &places {
                                if let Some(row) = this.rows.get_mut(*place) {
                                    row.choice.movie_id = Some(id);
                                    row.item = name.clone();
                                    row.picked = true;
                                }
                            }
                            this.check(places, cx);
                        })
                        .ok();
                    }
                    _ => {
                        this.update(cx, |this, cx| {
                            for place in &places {
                                if let Some(row) = this.rows.get_mut(*place) {
                                    if arr.app == AppType::Sonarr {
                                        row.choice.series_id = Some(id);
                                        row.choice.episode_ids.clear();
                                    } else {
                                        row.choice.artist_id = Some(id);
                                        row.choice.album_id = None;
                                        row.choice.album_release_id = None;
                                        row.choice.track_ids.clear();
                                    }
                                    row.item = name.clone();
                                    row.parts.clear();
                                }
                            }
                            cx.notify();
                            if let [place] = places[..] {
                                this.assign_parts(place, cx);
                            }
                        })
                        .ok();
                    }
                }
            },
            cx,
        );
    }

    /// The episodes or tracks in a file.
    fn assign_parts(&mut self, place: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(place) else {
            return;
        };
        let this = cx.weak_entity();
        let arr = self.arr.clone();
        if arr.app == AppType::Sonarr {
            let Some(series) = row.choice.series_id else {
                return self.assign(vec![place], cx);
            };
            let parts = Remote::map(
                api::sonarr::episodes(&arr, series),
                |list| {
                    let mut all = list.items;
                    all.sort_by_key(|episode| (episode.season_number, episode.episode_number));
                    all.into_iter()
                        .map(|episode| Part {
                            id: episode.id,
                            short: episode.code(),
                            label: format!("{} {}", episode.code(), episode.title),
                        })
                        .collect()
                },
                cx,
            );
            let now = row.choice.episode_ids.clone();
            return pick_parts(
                "Episodes",
                parts,
                now,
                move |chosen, cx| {
                    this.update(cx, |this, cx| {
                        if let Some(row) = this.rows.get_mut(place) {
                            row.choice.episode_ids = chosen.iter().map(|part| part.id).collect();
                            let names: Vec<_> =
                                chosen.iter().map(|part| part.short.clone()).collect();
                            row.parts = names.join(", ");
                            row.picked = true;
                        }
                        this.check(vec![place], cx);
                    })
                    .ok();
                },
                cx,
            );
        }
        let Some(artist) = row.choice.artist_id else {
            return self.assign(vec![place], cx);
        };
        let albums = Remote::map(
            api::lidarr::albums(&arr, artist),
            |list| {
                let mut all = list.items;
                all.sort_by_key(|album| std::cmp::Reverse(album.release_date.seconds()));
                all.into_iter()
                    .map(|album| Part {
                        id: album.id,
                        short: album.title.clone(),
                        label: album.title,
                    })
                    .collect()
            },
            cx,
        );
        pick_one_part(
            "Album",
            albums,
            move |album, cx| {
                let tracks = Remote::map(
                    api::lidarr::tracks(&arr, artist, album.id),
                    |list| {
                        list.into_iter()
                            .map(|track| Part {
                                id: track.id,
                                short: track.track_number.clone(),
                                label: format!("{}. {}", track.track_number, track.title),
                            })
                            .collect()
                    },
                    cx,
                );
                let this = this.clone();
                pick_parts(
                    "Tracks",
                    tracks,
                    Vec::new(),
                    move |chosen, cx| {
                        this.update(cx, |this, cx| {
                            if let Some(row) = this.rows.get_mut(place) {
                                row.choice.album_id = Some(album.id);
                                row.choice.track_ids = chosen.iter().map(|part| part.id).collect();
                                row.parts = format::joined([
                                    album.label.clone(),
                                    format::count(chosen.len(), "track", "tracks"),
                                ]);
                                row.picked = true;
                            }
                            this.check(vec![place], cx);
                        })
                        .ok();
                    },
                    cx,
                );
            },
            cx,
        );
    }

    fn correct(&mut self, places: Vec<usize>, cx: &mut Context<Self>) {
        let Some(row) = places.first().and_then(|place| self.rows.get(*place)) else {
            return;
        };
        let start = guess(
            row.choice.quality.as_ref(),
            row.choice.languages.as_deref().unwrap_or_default(),
            row.choice.release_group.as_deref().unwrap_or_default(),
        );
        let arr = self.arr.clone();
        let guesses = self.guesses.clone();
        let form = cx.new(|cx| Form::new(&arr, &start, guesses.specs(arr.app, cx), cx));
        let this = cx.weak_entity();
        form_sheet(
            "Correct",
            "Done",
            form,
            "correct import",
            move |form, cx| {
                let value = form.read(cx).value().clone();
                shell::close(cx);
                let places = places.clone();
                this.update(cx, |this, cx| {
                    let languages = guesses.languages(&value["languages"], cx);
                    let group = value["releaseGroup"].as_str().map(str::to_owned);
                    for place in &places {
                        let Some(row) = this.rows.get_mut(*place) else {
                            continue;
                        };
                        let old = row.choice.quality.clone();
                        if let Some(quality) = guesses.quality(&value["quality"], old.as_ref(), cx)
                        {
                            row.choice.quality = Some(quality);
                        }
                        if !languages.is_empty() {
                            row.choice.languages = Some(languages.clone());
                        }
                        row.choice.release_group = group.clone().filter(|group| !group.is_empty());
                    }
                    this.check(places, cx);
                })
                .ok();
            },
            cx,
        );
    }

    fn row_menu(&mut self, place: usize, event: &gpui::ClickEvent, cx: &mut Context<Self>) {
        let words = words(self.arr.app);
        let this = cx.weak_entity();
        let run = |run: fn(&mut Self, usize, &mut Context<Self>)| {
            let this = this.clone();
            move |_: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| run(this, place, cx)).ok();
            }
        };
        let mut items = vec![
            MenuItem::new(
                format!("Choose the {}", words.one),
                run(|this, place, cx| this.assign(vec![place], cx)),
            )
            .icon(Icon::Search),
        ];
        if self.arr.app != AppType::Radarr {
            items.push(
                MenuItem::new(
                    match self.arr.app {
                        AppType::Lidarr => "Choose the album and tracks",
                        _ => "Choose the episodes",
                    },
                    run(|this, place, cx| this.assign_parts(place, cx)),
                )
                .icon(Icon::ViewList),
            );
        }
        items.push(
            MenuItem::new(
                "Quality and language",
                run(|this, place, cx| this.correct(vec![place], cx)),
            )
            .icon(Icon::Edit),
        );
        shell::menu(event.position(), items, cx);
    }

    fn run(&mut self, cx: &mut Context<Self>) {
        let choices: Vec<_> = self
            .rows
            .iter()
            .filter(|row| row.picked && row.ready(self.arr.app))
            .map(|row| row.choice.clone())
            .collect();
        if choices.is_empty() {
            return;
        }
        let this = cx.weak_entity();
        Action::new(self.arr.import(&choices, self.mode))
            .key("import")
            .done("Import started")
            .then(move |_, cx| {
                if this.upgrade().is_some() {
                    shell::pop(cx);
                }
            })
            .run(cx);
    }

    fn row(&self, place: usize, cx: &mut Context<Self>) -> AnyElement {
        let scheme = cx.scheme();
        let Some(row) = self.rows.get(place) else {
            return div().into_any_element();
        };
        let candidate = &row.candidate;
        let name = match candidate.relative_path.is_empty() {
            true => candidate.name.clone(),
            false => candidate.relative_path.clone(),
        };
        let missing = match (row.item.is_empty(), row.ready(self.arr.app)) {
            (true, _) => format!("Which {}?", words(self.arr.app).one),
            (false, false) if row.choice.quality.is_none() => "Which quality?".to_owned(),
            (false, false) => format!("Which {}?", words(self.arr.app).parts),
            _ => String::new(),
        };
        let reasons: Vec<_> = candidate
            .rejections
            .iter()
            .map(|rejection| rejection.reason.clone())
            .collect();
        let forever = candidate
            .rejections
            .iter()
            .any(|rejection| rejection.kind == RejectionKind::Permanent);
        Row::new(("file", place), name)
            .line(format::joined([row.item.clone(), row.parts.clone()]))
            .line(format::joined([
                quality_name(row.choice.quality.as_ref()),
                language_names(row.choice.languages.as_deref().unwrap_or_default()),
                format::bytes(candidate.size),
            ]))
            .colored_line(missing, scheme.error)
            .colored_line(
                reasons.join(". "),
                if forever {
                    scheme.error
                } else {
                    scheme.tertiary
                },
            )
            .leading(
                div()
                    .m(px(-12.))
                    .child(Checkbox::new("check", row.picked, "Import")),
            )
            .trailing(
                IconButton::new("change", Icon::MoreVert, "Change").on_click(
                    cx.listener(move |this, event, _, cx| this.row_menu(place, event, cx)),
                ),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(row) = this.rows.get_mut(place) {
                    row.picked = !row.picked;
                    cx.notify();
                }
            }))
            .into_any_element()
    }
}

/// An episode, album or track to choose.
#[derive(Clone, Debug)]
struct Part {
    id: i64,
    short: String,
    label: String,
}

/// Lets the user choose one of the library, which may be thousands.
pub fn pick_item(arr: &Arr, done: impl Fn(Item, &mut App) + 'static, cx: &mut App) {
    let library = item::library(arr, cx);
    let field = cx.new(|cx| {
        TextField::new("Search", cx)
            .leading(Icon::Search)
            .keyboard(Keyboard::Search)
    });
    let (arr, done) = (arr.clone(), Rc::new(done));
    let watch = Rc::new(cx.subscribe(&field, |field, event, cx| {
        if *event == FieldEvent::Changed {
            field.update(cx, |_, cx| cx.notify());
        }
    }));
    shell::sheet(
        move |window, cx| {
            let _held = &watch;
            let query = format::folded(field.read(cx).text());
            let height = window.viewport_size().height * 0.5;
            let (arr, done) = (arr.clone(), done.clone());
            let list = load::view(
                &library,
                window,
                cx,
                |cx| skeleton_rows(Some((px(40.), px(60.))), cx).into_any_element(),
                move |items: Arc<Vec<Item>>, _, cx| {
                    let found: Rc<Vec<usize>> = Rc::new(
                        items
                            .iter()
                            .enumerate()
                            .filter(|(_, item)| {
                                query
                                    .split_whitespace()
                                    .all(|word| item.haystack.contains(word))
                            })
                            .map(|(index, _)| index)
                            .collect(),
                    );
                    if found.is_empty() {
                        return empty(Icon::Search, "No match", cx).into_any_element();
                    }
                    uniform_list("pick", found.len(), move |range, _, _| {
                        range
                            .filter_map(|place| items.get(*found.get(place)?))
                            .map(|item| {
                                let (done, chosen) = (done.clone(), item.clone());
                                Row::new(("item", item.id as usize), item.title.clone())
                                    .single()
                                    .line(if item.year > 0 {
                                        item.year.to_string()
                                    } else {
                                        "\u{a0}".to_owned()
                                    })
                                    .leading(
                                        Poster::new(
                                            Some(arr.id.clone()),
                                            item.poster.clone(),
                                            item.title.clone(),
                                            item::shape(arr.app),
                                            px(36.),
                                        )
                                        .radius(px(4.)),
                                    )
                                    .on_click(move |_, _, cx| {
                                        shell::close(cx);
                                        done(chosen.clone(), cx);
                                    })
                            })
                            .collect()
                    })
                    .size_full()
                    .into_any_element()
                },
            );
            col()
                .child(div().px(px(16.)).pb(px(8.)).child(field.clone()))
                .child(div().h(height).child(list))
                .into_any_element()
        },
        cx,
    );
}

fn pick_one_part(
    title: &'static str,
    parts: Entity<Remote<Vec<Part>>>,
    done: impl Fn(Part, &mut App) + 'static,
    cx: &mut App,
) {
    let done = Rc::new(done);
    shell::sheet(
        move |window, cx| {
            let done = done.clone();
            let rows = load::view(
                &parts,
                window,
                cx,
                |cx| {
                    div()
                        .h(px(320.))
                        .child(skeleton_rows(None, cx))
                        .into_any_element()
                },
                move |parts, _, _| {
                    col()
                        .children(parts.iter().enumerate().map(|(index, part)| {
                            let (done, part) = (done.clone(), part.clone());
                            Row::new(("part", index), part.label.clone()).on_click(
                                move |_, _, cx| {
                                    shell::close(cx);
                                    done(part.clone(), cx);
                                },
                            )
                        }))
                        .into_any_element()
                },
            );
            col()
                .child(sheet_title(title, cx))
                .child(rows)
                .into_any_element()
        },
        cx,
    );
}

fn pick_parts(
    title: &'static str,
    parts: Entity<Remote<Vec<Part>>>,
    now: Vec<i64>,
    done: impl Fn(Vec<Part>, &mut App) + 'static,
    cx: &mut App,
) {
    let chosen = cx.new(|_| now);
    let done = Rc::new(done);
    shell::sheet(
        move |window, cx| {
            let ids = chosen.read(cx).clone();
            let picked = chosen.clone();
            let height = window.viewport_size().height * 0.5;
            let rows = load::view(
                &parts,
                window,
                cx,
                |cx| skeleton_rows(None, cx).into_any_element(),
                move |parts, _, _| {
                    uniform_list("parts", parts.len(), move |range, _, _| {
                        range
                            .filter_map(|place| parts.get(place))
                            .map(|part| {
                                let (picked, id) = (picked.clone(), part.id);
                                let label: SharedString = part.label.clone().into();
                                Row::new(("part", id as usize), label.clone())
                                    .single()
                                    .leading(div().m(px(-12.)).child(Checkbox::new(
                                        "check",
                                        ids.contains(&id),
                                        label,
                                    )))
                                    .on_click(move |_, _, cx| {
                                        picked.update(cx, |ids, cx| {
                                            match ids.iter().position(|held| *held == id) {
                                                Some(place) => {
                                                    ids.remove(place);
                                                }
                                                None => ids.push(id),
                                            }
                                            cx.notify();
                                        });
                                    })
                            })
                            .collect()
                    })
                    .size_full()
                    .into_any_element()
                },
            );
            let (parts, chosen, done) = (parts.clone(), chosen.clone(), done.clone());
            let none = chosen.read(cx).is_empty();
            col()
                .child(sheet_title(title, cx))
                .child(div().h(height).child(rows))
                .child(
                    div().px(px(16.)).pt(px(8.)).child(
                        Button::filled("done", "Done")
                            .wide()
                            .disabled(none)
                            .on_click(move |_, _, cx| {
                                let ids = chosen.read(cx).clone();
                                let all = parts.read(cx).value().cloned().unwrap_or_default();
                                let taken = all
                                    .iter()
                                    .filter(|part| ids.contains(&part.id))
                                    .cloned()
                                    .collect();
                                shell::close(cx);
                                done(taken, cx);
                            }),
                    ),
                )
                .into_any_element()
        },
        cx,
    );
}

impl Page for Import {}

impl Render for Import {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scheme = cx.scheme();
        let Some(remote) = self.remote.clone() else {
            return Scaffold::new("Import files").body(
                empty(Icon::FolderOpen, "Which folder holds the files?", cx).child(
                    Button::filled("folder", "Choose a folder")
                        .on_click(cx.listener(|this, _, _, cx| this.choose_folder(cx))),
                ),
            );
        };
        let app = self.arr.app;
        let picked = self.rows.iter().filter(|row| row.picked).count();
        let ready = self
            .rows
            .iter()
            .filter(|row| row.picked && row.ready(app))
            .count();
        let list = &self.list;
        let page = cx.entity();
        let none = self.rows.is_empty();
        let body = load::view(
            &remote,
            window,
            cx,
            |cx| skeleton_rows(Some((px(24.), px(24.))), cx).into_any_element(),
            |_, _, cx| {
                if none {
                    return empty(Icon::Inbox, "No files to import", cx).into_any_element();
                }
                SectionList::new(list, move |_, row, _, cx| {
                    page.update(cx, |this, cx| this.row(row, cx))
                })
                .into_any_element()
            },
        );
        let all = picked == self.rows.len();
        let from_folder = self.source.download_id.is_none() && self.source.item.is_none();
        let places: Vec<usize> = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.picked)
            .map(|(place, _)| place)
            .collect();
        let (assigned, corrected) = (places.clone(), places);
        let several = picked > 1;
        let mode = match self.mode {
            ImportMode::Auto => "Automatic",
            ImportMode::Move => "Move",
            ImportMode::Copy => "Copy",
        };
        let this = cx.weak_entity();
        let bottom = line()
            .flex_none()
            .w_full()
            .min_h(px(64.))
            .px(px(16.))
            .gap(px(8.))
            .bg(scheme.container)
            .justify_between()
            .child(
                Chip::new("mode", mode)
                    .trailing(Icon::ArrowDropDown)
                    .on_click(move |event, _, cx| {
                        let choice = |label: &'static str, mode: ImportMode| {
                            let this = this.clone();
                            MenuItem::new(label, move |_, cx| {
                                this.update(cx, |this, cx| {
                                    this.mode = mode;
                                    cx.notify();
                                })
                                .ok();
                            })
                        };
                        shell::menu(
                            event.position(),
                            vec![
                                choice("Automatic", ImportMode::Auto),
                                choice("Move the files", ImportMode::Move),
                                choice("Copy or link the files", ImportMode::Copy),
                            ],
                            cx,
                        );
                    }),
            )
            .child(
                Button::filled(
                    "import",
                    match ready {
                        0 => "Import".to_owned(),
                        count => format!("Import {count}"),
                    },
                )
                .busy(action::running("import", cx))
                .disabled(ready == 0)
                .on_click(cx.listener(|this, _, _, cx| this.run(cx))),
            );
        Scaffold::new("Import files")
            .subtitle(self.source.folder.clone().unwrap_or_default())
            .actions(from_folder.then(|| {
                IconButton::new("folder", Icon::FolderOpen, "Choose another folder")
                    .on_click(cx.listener(|this, _, _, cx| this.choose_folder(cx)))
                    .into_any_element()
            }))
            .actions(several.then(|| {
                IconButton::new(
                    "assign",
                    Icon::Search,
                    format!("Choose the {}", words(app).one),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.assign(assigned.clone(), cx);
                }))
                .into_any_element()
            }))
            .actions(several.then(|| {
                IconButton::new("correct", Icon::Edit, "Quality and language")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.correct(corrected.clone(), cx);
                    }))
                    .into_any_element()
            }))
            .actions((!none).then(|| {
                IconButton::new("all", Icon::SelectAll, "Select all")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        for row in &mut this.rows {
                            row.picked = !all;
                        }
                        cx.notify();
                    }))
                    .into_any_element()
            }))
            .body(body)
            .bottom(bottom)
    }
}
