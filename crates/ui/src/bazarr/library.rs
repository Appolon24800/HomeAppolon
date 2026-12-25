//! Series and movies with what is missing, filters, and one profile for several at once.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use api::bazarr::{SubtitleProfile, SubtitledMovie, SubtitledSeries};
use api::{Arr, List, bazarr};
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, Subscription, WeakEntity, Window, div, px};
use model::ServerId;

use super::listing::{Arrange, Listing};
use super::{Page, mark, pill, short};
use crate::action::Action;
use crate::kit::{
    Button, Checkbox, Chip, FieldEvent, Icon, IconButton, Keyboard, Poster, Radio, Row, Scaffold,
    Shape, TextField, Type as _, col, line, tabs,
};
use crate::load::Remote;
use crate::route::Route;
use crate::shell::{self, MenuItem};
use crate::theme::{ActiveTheme as _, healthy};
use crate::{format, load};

/// A series or a movie, as a row needs it.
struct Title {
    id: i64,
    title: String,
    folded: String,
    year: String,
    poster: Option<String>,
    monitored: bool,
    /// Languages missing, or episodes with something missing.
    missing: i64,
    files: i64,
    profile: i64,
    /// Codes of the subtitles of a movie, or of the sound of a series.
    codes: Vec<(String, String)>,
    /// Has a subtitle for the hearing impaired. Only movies say so.
    hi: bool,
    tags: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Missing,
    Complete,
    /// Bazarr looks for nothing without a profile.
    NoProfile,
    /// There is no file yet.
    NoFile,
}

impl State {
    const ALL: [(Self, &'static str); 4] = [
        (Self::Missing, "Missing subtitles"),
        (Self::Complete, "Complete"),
        (Self::NoProfile, "No profile"),
        (Self::NoFile, "No files"),
    ];
}

impl Title {
    fn state(&self) -> State {
        match self {
            Self { missing: 1.., .. } => State::Missing,
            Self { profile: 0, .. } => State::NoProfile,
            Self { files: 0, .. } => State::NoFile,
            _ => State::Complete,
        }
    }
}

fn picture(path: &str) -> Option<String> {
    (!path.is_empty()).then(|| path.to_owned())
}

fn sorted(mut titles: Vec<Title>) -> Vec<Title> {
    titles.sort_by(|a, b| a.folded.cmp(&b.folded));
    titles
}

/// What a title is sorted under: without its article, accents and case.
fn sort_key(title: &str) -> String {
    let folded = format::folded(title);
    ["the ", "a ", "an "]
        .iter()
        .find_map(|article| folded.strip_prefix(article))
        .map(str::to_owned)
        .unwrap_or(folded)
}

fn from_series(all: List<SubtitledSeries>) -> Vec<Title> {
    sorted(
        all.into_iter()
            .map(|series| Title {
                id: series.sonarr_series_id,
                folded: sort_key(&series.title),
                poster: picture(&series.poster),
                monitored: series.monitored,
                missing: series.episode_missing_count,
                files: series.episode_file_count,
                profile: series.profile_id,
                codes: series
                    .audio_language
                    .into_iter()
                    .map(|language| (language.code2, language.name))
                    .collect(),
                hi: false,
                tags: series.tags,
                year: series.year,
                title: series.title,
            })
            .collect(),
    )
}

fn from_movies(all: List<SubtitledMovie>) -> Vec<Title> {
    sorted(
        all.into_iter()
            .map(|movie| Title {
                id: movie.radarr_id,
                folded: sort_key(&movie.title),
                poster: picture(&movie.poster),
                monitored: movie.monitored,
                missing: movie.missing_subtitles.len() as i64,
                files: 1,
                profile: movie.profile_id,
                hi: movie.subtitles.iter().any(|subtitle| subtitle.hi),
                codes: movie
                    .subtitles
                    .into_iter()
                    .map(|subtitle| (subtitle.code2, subtitle.name))
                    .chain(
                        movie
                            .missing_subtitles
                            .into_iter()
                            .map(|language| (language.code2, language.name)),
                    )
                    .collect(),
                tags: movie.tags,
                year: movie.year,
                title: movie.title,
            })
            .collect(),
    )
}

#[derive(Clone, Default, PartialEq)]
struct Filter {
    text: String,
    state: Option<State>,
    language: Option<String>,
    tag: Option<String>,
    monitored: bool,
    hi: bool,
    /// Only titles whose profile wants one language.
    single: bool,
    blacklisted: bool,
    /// Most missing first, in place of the title.
    by_missing: bool,
}

impl Filter {
    /// Whether anything is hidden, apart from the search.
    fn active(&self) -> bool {
        let mut plain = self.clone();
        plain.text = String::new();
        plain.by_missing = false;
        plain != Self::default()
    }

    fn arrange(self, single: HashSet<i64>, blacklisted: HashSet<i64>) -> Arrange<Title> {
        let text = format::folded(self.text.trim());
        Arc::new(move |titles| {
            let mut places: Vec<usize> = titles
                .iter()
                .enumerate()
                .filter(|(_, title)| {
                    (text.is_empty() || format::folded(&title.title).contains(&text))
                        && self.state.is_none_or(|state| title.state() == state)
                        && self
                            .language
                            .as_ref()
                            .is_none_or(|wanted| title.codes.iter().any(|(code, _)| code == wanted))
                        && self.tag.as_ref().is_none_or(|tag| title.tags.contains(tag))
                        && (!self.monitored || title.monitored)
                        && (!self.hi || title.hi)
                        && (!self.single || single.contains(&title.profile))
                        && (!self.blacklisted || blacklisted.contains(&title.id))
                })
                .map(|(place, _)| place)
                .collect();
            if self.by_missing {
                places.sort_by_key(|place| {
                    titles
                        .get(*place)
                        .map(|title| std::cmp::Reverse(title.missing))
                });
            }
            vec![(String::new(), places)]
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Series,
    Movies,
}

pub(super) struct Library {
    arr: Arr,
    kind: Kind,
    series: Entity<Listing<Title>>,
    /// Loaded when its tab first opens.
    movies: Option<Entity<Listing<Title>>>,
    profiles: Entity<Remote<List<SubtitleProfile>>>,
    blacklist: Option<Entity<Remote<HashSet<i64>>>>,
    filter: Filter,
    search: Option<Entity<TextField>>,
    selected: BTreeSet<i64>,
    watch: Vec<Subscription>,
}

impl Library {
    pub fn new(arr: Arr, cx: &mut Context<Self>) -> Self {
        let profiles = Remote::new(bazarr::profiles(&arr), cx);
        let this = cx.weak_entity();
        let series = Listing::whole(
            "bazarr-series",
            bazarr::all_series(&arr),
            from_series,
            (Icon::Tv, "No series"),
            row(this, Kind::Series, arr.id.clone()),
            cx,
        );
        series.update(cx, |list, _| list.picture(48., 72.));
        let watch = vec![cx.observe(&profiles, |this: &mut Self, _, cx| {
            this.apply(cx);
            this.redraw(cx);
        })];
        Self {
            series,
            movies: None,
            kind: Kind::Series,
            profiles,
            blacklist: None,
            filter: Filter::default(),
            search: None,
            selected: BTreeSet::new(),
            watch,
            arr,
        }
    }

    fn listing(&self) -> &Entity<Listing<Title>> {
        match (self.kind, &self.movies) {
            (Kind::Movies, Some(movies)) => movies,
            _ => &self.series,
        }
    }

    /// The rows read this page, so they draw again when it changed.
    fn redraw(&self, cx: &mut Context<Self>) {
        self.listing().update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    fn show(&mut self, kind: Kind, cx: &mut Context<Self>) {
        if self.kind == kind {
            return self.listing().read(cx).to_top();
        }
        self.kind = kind;
        self.selected.clear();
        self.blacklist = None;
        // The languages and tags of the other half mean nothing here.
        self.filter = Filter {
            text: std::mem::take(&mut self.filter.text),
            by_missing: self.filter.by_missing,
            ..Filter::default()
        };
        if kind == Kind::Movies && self.movies.is_none() {
            let movies = Listing::whole(
                "bazarr-movies",
                bazarr::movies(&self.arr),
                from_movies,
                (Icon::Movie, "No movies"),
                row(cx.weak_entity(), Kind::Movies, self.arr.id.clone()),
                cx,
            );
            movies.update(cx, |list, _| list.picture(48., 72.));
            self.movies = Some(movies);
        }
        self.apply(cx);
        cx.notify();
    }

    fn change(&mut self, change: impl FnOnce(&mut Filter), cx: &mut Context<Self>) {
        change(&mut self.filter);
        if self.filter.blacklisted && self.blacklist.is_none() {
            let movies = self.kind == Kind::Movies;
            let get = match movies {
                true => bazarr::movie_blacklist(&self.arr),
                false => bazarr::episode_blacklist(&self.arr),
            };
            let ids = Remote::map(
                get,
                move |events| {
                    events
                        .into_iter()
                        .map(|event| match movies {
                            true => event.radarr_id,
                            false => event.sonarr_series_id,
                        })
                        .collect()
                },
                cx,
            );
            self.watch
                .push(cx.observe(&ids, |this: &mut Self, _, cx| this.apply(cx)));
            self.blacklist = Some(ids);
        }
        self.apply(cx);
        cx.notify();
    }

    fn apply(&mut self, cx: &mut Context<Self>) {
        let single = self
            .profiles
            .read(cx)
            .value()
            .map(|profiles| {
                profiles
                    .iter()
                    .filter(|profile| {
                        let languages: HashSet<_> =
                            profile.items.iter().map(|rule| &rule.language).collect();
                        languages.len() == 1
                    })
                    .map(|profile| profile.profile_id)
                    .collect()
            })
            .unwrap_or_default();
        let blacklisted = self
            .blacklist
            .as_ref()
            .and_then(|ids| ids.read(cx).value().map(|ids| (**ids).clone()))
            .unwrap_or_default();
        let arrange = self.filter.clone().arrange(single, blacklisted);
        self.listing()
            .update(cx, |listing, cx| listing.arrange(arrange, cx));
    }

    fn profile_name(&self, id: i64, cx: &App) -> Option<String> {
        let profiles = self.profiles.read(cx).value()?;
        let profile = profiles.iter().find(|profile| profile.profile_id == id)?;
        Some(profile.name.clone())
    }

    fn toggle(&mut self, id: i64, cx: &mut Context<Self>) {
        if !self.selected.remove(&id) {
            self.selected.insert(id);
        }
        self.redraw(cx);
    }

    fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = cx.new(|cx| {
            TextField::new("Search", cx)
                .placeholder("Search")
                .keyboard(Keyboard::Search)
                .bare()
                .autofocus()
        });
        self.watch.push(
            cx.subscribe(&field, |this: &mut Self, field, event: &FieldEvent, cx| {
                if *event == FieldEvent::Changed {
                    let text = field.read(cx).text().to_owned();
                    this.change(|filter| filter.text = text, cx);
                }
            }),
        );
        self.search = Some(field);
        window.refresh();
        cx.notify();
    }

    fn close_search(&mut self, cx: &mut Context<Self>) {
        self.search = None;
        self.change(|filter| filter.text.clear(), cx);
    }

    /// Asks for a profile and gives it to every selected title.
    fn choose_profile(&self, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let (arr, kind) = (self.arr.clone(), self.kind);
        let ids: Vec<i64> = self.selected.iter().copied().collect();
        choose_profile(
            self.profiles.clone(),
            None,
            move |profile, cx| {
                let write = match kind {
                    Kind::Series => bazarr::set_series_profile(&arr, &ids, profile),
                    Kind::Movies => bazarr::set_movie_profile(&arr, &ids, profile),
                };
                Action::new(write).done("Profile set").run(cx);
                this.update(cx, |this, cx| {
                    this.selected.clear();
                    this.redraw(cx);
                })
                .ok();
            },
            cx,
        );
    }

    fn open_filters(&self, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        shell::sheet(move |_, cx| filters(&this, cx), cx);
    }
}

/// A sheet with every language profile, and none.
pub(super) fn choose_profile(
    profiles: Entity<Remote<List<SubtitleProfile>>>,
    current: Option<i64>,
    chosen: impl Fn(Option<i64>, &mut App) + 'static,
    cx: &mut App,
) {
    let chosen = std::rc::Rc::new(chosen);
    shell::sheet(
        move |window, cx| {
            let chosen = chosen.clone();
            let list = load::view(
                &profiles,
                window,
                cx,
                |cx| {
                    div()
                        .p(px(24.))
                        .child(crate::kit::linear_progress(None, cx))
                        .into_any_element()
                },
                move |profiles, _, _| {
                    let choices = profiles
                        .iter()
                        .map(|profile| (profile.profile_id, profile.name.clone()))
                        .chain([(0, "None".to_owned())]);
                    col()
                        .children(choices.map(|(id, name)| {
                            let chosen = chosen.clone();
                            Row::new(("profile", id as usize), name)
                                .leading(Radio(current == Some(id)))
                                .on_click(move |_, _, cx| {
                                    shell::close(cx);
                                    chosen((id != 0).then_some(id), cx);
                                })
                        }))
                        .into_any_element()
                },
            );
            sheet_frame("Language profile", list, cx)
        },
        cx,
    );
}

pub(crate) fn sheet_frame(title: &'static str, body: impl IntoElement, cx: &App) -> AnyElement {
    col()
        .min_h_0()
        .pb(px(8.))
        .child(
            div()
                .flex_none()
                .px(px(16.))
                .pb(px(8.))
                .title_large()
                .text_color(cx.scheme().on_surface)
                .child(crate::kit::said("title", title)),
        )
        .child(body)
        .into_any_element()
}

/// The filters of the open half.
fn filters(this: &WeakEntity<Library>, cx: &mut App) -> AnyElement {
    let Some(page) = this.upgrade() else {
        return gpui::Empty.into_any_element();
    };
    let (filter, kind, languages, tags) = {
        let page = page.read(cx);
        let (mut languages, mut tags) = (BTreeMap::new(), BTreeSet::new());
        for title in page.listing().read(cx).items(cx) {
            for (code, name) in &title.codes {
                languages
                    .entry(code.clone())
                    .or_insert_with(|| name.clone());
            }
            tags.extend(title.tags.iter().cloned());
        }
        (page.filter.clone(), page.kind, languages, tags)
    };
    let set = move |page: &Entity<Library>, change: Box<dyn Fn(&mut Filter)>| {
        let page = page.clone();
        move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
            page.update(cx, |page, cx| page.change(&*change, cx));
        }
    };
    let color = cx.scheme().on_surface_variant;
    let group = |title: &'static str, chips: Vec<Chip>| {
        (!chips.is_empty()).then(|| {
            col()
                .px(px(16.))
                .pb(px(8.))
                .child(div().title_small().text_color(color).child(title))
                .child(line().flex_wrap().gap(px(8.)).children(chips))
        })
    };
    let states = State::ALL
        .into_iter()
        .filter(|(state, _)| kind == Kind::Series || *state != State::NoFile)
        .map(|(state, name)| {
            let on = filter.state == Some(state);
            Chip::new(name, name).selected(on).on_click(set(
                &page,
                Box::new(move |filter| filter.state = (!on).then_some(state)),
            ))
        })
        .collect();
    let languages = languages
        .into_iter()
        .map(|(code, name)| {
            let on = filter.language.as_ref() == Some(&code);
            let id = gpui::ElementId::Name(format!("language {code}").into());
            let label = if name.is_empty() { code.clone() } else { name };
            Chip::new(id, label).selected(on).on_click(set(
                &page,
                Box::new(move |filter| filter.language = (!on).then(|| code.clone())),
            ))
        })
        .collect();
    let tags = tags
        .into_iter()
        .map(|tag| {
            let on = filter.tag.as_ref() == Some(&tag);
            let id = gpui::ElementId::Name(format!("tag {tag}").into());
            Chip::new(id, tag.clone()).selected(on).on_click(set(
                &page,
                Box::new(move |filter| filter.tag = (!on).then(|| tag.clone())),
            ))
        })
        .collect();
    type Flag = fn(&mut Filter) -> &mut bool;
    let mut flags: Vec<(&'static str, bool, Flag)> = vec![
        ("Monitored", filter.monitored, |filter| {
            &mut filter.monitored
        }),
        ("One language", filter.single, |filter| &mut filter.single),
        ("Blacklisted", filter.blacklisted, |filter| {
            &mut filter.blacklisted
        }),
    ];
    if kind == Kind::Movies {
        flags.push(("Hearing impaired", filter.hi, |filter| &mut filter.hi));
    }
    let only = flags
        .into_iter()
        .map(|(name, on, flag)| {
            Chip::new(name, name)
                .selected(on)
                .on_click(set(&page, Box::new(move |filter| *flag(filter) = !on)))
        })
        .collect();
    let clear = page.clone();
    let body = div()
        .id("filters")
        .min_h_0()
        .overflow_y_scroll()
        .children(group("Status", states))
        .children(group("Only", only))
        .children(group(
            match kind {
                Kind::Series => "Audio",
                Kind::Movies => "Subtitles",
            },
            languages,
        ))
        .children(group("Tags", tags))
        .child(
            line().justify_end().px(px(16.)).child(
                Button::text("clear", "Clear")
                    .disabled(!filter.active())
                    .on_click(move |_, _, cx| {
                        clear.update(cx, |page, cx| {
                            page.change(
                                |filter| {
                                    *filter = Filter {
                                        text: std::mem::take(&mut filter.text),
                                        by_missing: filter.by_missing,
                                        ..Filter::default()
                                    }
                                },
                                cx,
                            );
                        });
                    }),
            ),
        );
    sheet_frame("Filter", body, cx)
}

/// Draws a title. A tap opens it, or selects it once one is selected.
fn row(
    page: WeakEntity<Library>,
    kind: Kind,
    server: ServerId,
) -> impl Fn(&Title, &mut Window, &mut App) -> AnyElement {
    move |title, _, cx| {
        let Some(library) = page.upgrade() else {
            return gpui::Empty.into_any_element();
        };
        let (selecting, selected, profile) = {
            let library = library.read(cx);
            (
                !library.selected.is_empty(),
                library.selected.contains(&title.id),
                library.profile_name(title.profile, cx),
            )
        };
        let scheme = cx.scheme();
        let badge = match title.state() {
            State::Missing => pill(
                format!("{} missing", title.missing),
                scheme.error_container,
                scheme.on_error_container,
            )
            .into_any_element(),
            State::Complete => Icon::CheckCircle
                .sized(px(20.), healthy())
                .into_any_element(),
            State::NoProfile => pill(
                "No profile",
                scheme.container_highest,
                scheme.on_surface_variant,
            )
            .into_any_element(),
            State::NoFile => pill(
                "No files",
                scheme.container_highest,
                scheme.on_surface_variant,
            )
            .into_any_element(),
        };
        let (id, server, hold, click) = (title.id, server.clone(), page.clone(), page.clone());
        let check = page.clone();
        let leading = match selecting {
            true => line()
                .w(px(48.))
                .h(px(72.))
                .justify_center()
                .child(
                    Checkbox::new("select", selected, title.title.clone()).on_change(
                        move |_, _, cx| {
                            check.update(cx, |page, cx| page.toggle(id, cx)).ok();
                        },
                    ),
                )
                .into_any_element(),
            false => Poster::new(
                Some(server.clone()),
                title.poster.clone(),
                title.title.clone(),
                Shape::Poster,
                px(48.),
            )
            .into_any_element(),
        };
        Row::new(("title", id as usize), title.title.clone())
            .line(format::joined([
                title.year.clone(),
                profile.unwrap_or_default(),
                match (kind, title.files) {
                    (Kind::Movies, _) | (_, 0) => String::new(),
                    (_, files) => format::count(files as usize, "episode", "episodes"),
                },
            ]))
            .leading(leading)
            .trailing(mark(badge))
            .selected(selected)
            .on_hold(move |_, _, cx| {
                hold.update(cx, |page, cx| page.toggle(id, cx)).ok();
            })
            .on_click(move |_, _, cx| {
                if selecting {
                    click.update(cx, |page, cx| page.toggle(id, cx)).ok();
                    return;
                }
                let page = match kind {
                    Kind::Series => Page::Series { id },
                    Kind::Movies => Page::Movie { id },
                };
                shell::open(
                    Route::Bazarr {
                        server: server.clone(),
                        page,
                    },
                    cx,
                );
            })
            .into_any_element()
    }
}

impl shell::Page for Library {
    fn back(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.selected.is_empty() {
            self.selected.clear();
            self.redraw(cx);
            return true;
        }
        if self.search.is_some() {
            self.close_search(cx);
            return true;
        }
        false
    }

    fn holds_back(&self, _: &App) -> bool {
        !self.selected.is_empty() || self.search.is_some()
    }
}

impl Render for Library {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let listing = self.listing().clone();
        let mut page = match (self.selected.len(), &self.search) {
            (0, Some(field)) => Scaffold::new("Search").title_view(field.clone()),
            (0, None) => Scaffold::new("Library"),
            (count, _) => Scaffold::new(format!("{count} selected")).closes(),
        };
        if self.selected.is_empty() {
            let by_missing = self.filter.by_missing;
            let sort = cx.weak_entity();
            let pick = move |by: bool| {
                let sort = sort.clone();
                move |_: &mut Window, cx: &mut App| {
                    sort.update(cx, |this, cx| {
                        this.change(|filter| filter.by_missing = by, cx);
                    })
                    .ok();
                }
            };
            page = page
                .actions(self.search.is_none().then(|| {
                    IconButton::new("search", Icon::Search, "Search")
                        .on_click(cx.listener(|this, _, window, cx| this.open_search(window, cx)))
                        .into_any_element()
                }))
                .action(
                    IconButton::new("filter", Icon::FilterList, "Filter")
                        .selected(self.filter.active())
                        .on_click(cx.listener(|this, _, _, cx| this.open_filters(cx))),
                )
                .action(IconButton::new("sort", Icon::Sort, "Sort").on_click(
                    move |event: &gpui::ClickEvent, _, cx| {
                        let items = vec![
                            MenuItem::new("Title", pick(false)).checked(!by_missing),
                            MenuItem::new("Most missing", pick(true)).checked(by_missing),
                        ];
                        shell::menu(event.position(), items, cx);
                    },
                ));
        } else {
            page = page
                .action(
                    IconButton::new("all", Icon::SelectAll, "Select all").on_click(cx.listener(
                        |this, _, _, cx| {
                            let ids: BTreeSet<i64> = this
                                .listing()
                                .read(cx)
                                .visible()
                                .iter()
                                .map(|title| title.id)
                                .collect();
                            this.selected = ids;
                            this.redraw(cx);
                        },
                    )),
                )
                .action(
                    IconButton::new("profile", Icon::Translate, "Language profile")
                        .on_click(cx.listener(|this, _, _, cx| this.choose_profile(cx))),
                );
        }
        let bar = tabs(
            "kind",
            ["Series", "Movies"],
            usize::from(self.kind == Kind::Movies),
            cx.listener(|this, index: &usize, _, cx| {
                this.show(
                    match index {
                        0 => Kind::Series,
                        _ => Kind::Movies,
                    },
                    cx,
                );
            }),
            cx,
        );
        page.below_bar(bar).body(listing)
    }
}

/// Codes of several languages, for one line. A language can be in the video and beside it.
pub(super) fn codes<'a>(languages: impl IntoIterator<Item = (&'a str, bool, bool)>) -> String {
    let mut codes: Vec<String> = Vec::new();
    for (code, hi, forced) in languages {
        let code = short(code, hi, forced);
        if !codes.contains(&code) {
            codes.push(code);
        }
    }
    codes.join(", ")
}
