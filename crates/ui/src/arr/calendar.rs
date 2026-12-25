//! What comes out when: a month with the chosen day below it, or a list of days.

use std::collections::BTreeMap;

use api::{Album, Arr, Episode, Movie, UiConfig};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, Entity, Role, ScrollHandle, SharedString, Subscription, Window, div,
    px, relative,
};
use jiff::ToSpan as _;
use jiff::civil::{Date, Weekday};
use jiff::tz::TimeZone;
use model::AppType;
use serde::{Deserialize, Serialize};

use super::item::{self, POSTER, name_or, picture, shape};
use super::{Page as ArrPage, open_item, open_page};
use crate::kit::{
    Chip, Foot, Icon, IconButton, Poster, Row, Scaffold, Section, SectionList, Sections, Type as _,
    col, content_width, empty, line, pull, ripple, skeleton_rows, stale_line,
};
use crate::load::{self, Remote};
use crate::shell::Page;
use crate::theme::{ActiveTheme as _, healthy};
use crate::{format, prefs};

/// How something on the calendar stands.
#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    There,
    Missing,
    Later,
    NotMonitored,
}

#[derive(Clone, Debug)]
struct Entry {
    key: String,
    /// The movie, series or artist.
    item: i64,
    album: Option<i64>,
    time: String,
    /// Orders the entries of a day.
    at: i64,
    title: SharedString,
    line: String,
    poster: Option<SharedString>,
    state: State,
}

type Days = BTreeMap<Date, Vec<Entry>>;

fn state(there: bool, monitored: bool, out: bool) -> State {
    match (there, monitored, out) {
        (true, ..) => State::There,
        (_, false, _) => State::NotMonitored,
        (_, _, true) => State::Missing,
        _ => State::Later,
    }
}

fn put(days: &mut Days, day: Date, entry: Entry) {
    days.entry(day).or_default().push(entry);
}

fn sorted(mut days: Days) -> Days {
    for entries in days.values_mut() {
        entries.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.title.cmp(&b.title)));
    }
    days
}

fn movies(all: Vec<Movie>, first: Date, last: Date, today: Date) -> Days {
    let mut days = Days::new();
    for movie in &all {
        let dates = [
            ("In cinemas", &movie.in_cinemas),
            ("Digital", &movie.digital_release),
            ("Physical", &movie.physical_release),
        ];
        for (kind, when) in dates {
            let Some(day) = item::day_of(when, false).filter(|day| (first..=last).contains(day))
            else {
                continue;
            };
            put(
                &mut days,
                day,
                Entry {
                    key: format!("{}-{kind}", movie.id),
                    item: movie.id,
                    album: None,
                    time: String::new(),
                    at: 0,
                    title: name_or(&movie.title, movie.id),
                    line: format::joined([kind.to_owned(), movie.studio.clone()]),
                    poster: picture(&movie.images, POSTER),
                    state: state(
                        movie.has_file,
                        movie.monitored,
                        day <= today && movie.is_available,
                    ),
                },
            );
        }
    }
    sorted(days)
}

fn episodes(all: Vec<Episode>, now: i64) -> Days {
    let mut days = Days::new();
    for episode in &all {
        // The day is the one here, which may be another than where it airs.
        let (Some(time), Some(at)) = (
            item::zoned(&episode.air_date_utc),
            episode.air_date_utc.seconds(),
        ) else {
            continue;
        };
        let series = episode.series.as_ref();
        let finale = match episode.finale_type.as_str() {
            "" => String::new(),
            kind => format!("{} finale", crate::form::words(kind)),
        };
        put(
            &mut days,
            time.date(),
            Entry {
                key: episode.id.to_string(),
                item: episode.series_id,
                album: None,
                time: format::clock(&time),
                at,
                title: series.map_or_else(
                    || name_or("", episode.series_id),
                    |series| name_or(&series.title, series.id),
                ),
                line: format::joined([format!("{} {}", episode.code(), episode.title), finale]),
                poster: series.and_then(|series| picture(&series.images, POSTER)),
                state: state(
                    episode.has_file,
                    episode.monitored && series.is_none_or(|series| series.monitored),
                    at <= now,
                ),
            },
        );
    }
    sorted(days)
}

fn albums(all: Vec<Album>, today: Date) -> Days {
    let mut days = Days::new();
    for album in &all {
        let Some(day) = item::day_of(&album.release_date, false) else {
            continue;
        };
        let statistics = album.statistics.clone().unwrap_or_default();
        let there =
            statistics.track_count > 0 && statistics.track_file_count >= statistics.track_count;
        put(
            &mut days,
            day,
            Entry {
                key: album.id.to_string(),
                item: album.artist_id,
                album: Some(album.id),
                time: String::new(),
                at: 0,
                title: name_or(&album.title, album.id),
                line: format::joined([
                    album
                        .artist
                        .as_ref()
                        .map(|artist| artist.artist_name.clone())
                        .unwrap_or_default(),
                    album.album_type.clone(),
                ]),
                poster: picture(&album.images, POSTER),
                state: state(there, album.monitored, day <= today),
            },
        );
    }
    sorted(days)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Look {
    agenda: bool,
    unmonitored: bool,
}

pub struct Calendar {
    arr: Arr,
    look: Look,
    /// The first day of the month on screen.
    month: Date,
    chosen: Date,
    days: Entity<Remote<Days>>,
    interface: Entity<Remote<UiConfig>>,
    list: Sections,
    scroll: ScrollHandle,
    _watch: Vec<Subscription>,
}

/// The weeks that show a month, from the first day of a week to the last.
fn weeks(month: Date, start: Weekday) -> (Date, Date) {
    let before = month.weekday().since(start) as i32;
    let last = month.last_of_month();
    let after = 6 - last.weekday().since(start) as i32;
    (
        month.saturating_sub(before.days()),
        last.saturating_add(after.days()),
    )
}

impl Calendar {
    pub fn new(arr: Arr, cx: &mut Context<Self>) -> Self {
        let today = format::now().date();
        let month = today.first_of_month();
        let look: Look = prefs::get(&format!("calendar/{}", arr.id.0), cx);
        let interface = Remote::new(arr.config::<UiConfig>(), cx);
        let days = Self::ask(&arr, month, look.unmonitored, cx);
        let watch = vec![
            cx.observe(&days, |this: &mut Self, _, cx| this.arrange(cx)),
            cx.observe(&interface, |_, _, cx| cx.notify()),
        ];
        Self {
            arr,
            look,
            month,
            chosen: today,
            days,
            interface,
            list: Sections::default(),
            scroll: ScrollHandle::new(),
            _watch: watch,
        }
    }

    fn ask(arr: &Arr, month: Date, unmonitored: bool, cx: &mut App) -> Entity<Remote<Days>> {
        // A week more on each side covers the grid whatever day a week starts with.
        let (first, last) = (
            month.saturating_sub(7.days()),
            month.last_of_month().saturating_add(7.days()),
        );
        let at = |day: Date| {
            day.to_zoned(TimeZone::UTC)
                .map_or(0, |time| time.timestamp().as_second())
        };
        // A day more, because the server counts in its own time zone.
        let (start, end) = (at(first) - 86400, at(last) + 2 * 86400);
        let now = format::now();
        let (today, now) = (now.date(), now.timestamp().as_second());
        match arr.app {
            AppType::Lidarr => Remote::map(
                api::lidarr::calendar(arr, start, end, unmonitored),
                move |list| albums(list.items, today),
                cx,
            ),
            AppType::Sonarr => Remote::map(
                api::sonarr::calendar(arr, start, end, unmonitored),
                move |list| episodes(list.items, now),
                cx,
            ),
            _ => Remote::map(
                api::radarr::calendar(arr, start, end, unmonitored),
                move |list| movies(list.items, first, last, today),
                cx,
            ),
        }
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.days = Self::ask(&self.arr, self.month, self.look.unmonitored, cx);
        self._watch[0] = cx.observe(&self.days, |this: &mut Self, _, cx| this.arrange(cx));
        self.arrange(cx);
    }

    fn go(&mut self, month: Date, cx: &mut Context<Self>) {
        let month = month.first_of_month();
        let today = format::now().date();
        self.chosen = match month == today.first_of_month() {
            true => today,
            false => month,
        };
        if month != self.month {
            self.month = month;
            self.list.scroll_to_top();
            self.load(cx);
        }
        cx.notify();
    }

    fn set_look(&mut self, change: impl FnOnce(&mut Look), cx: &mut Context<Self>) {
        let before = self.look;
        change(&mut self.look);
        prefs::set(&format!("calendar/{}", self.arr.id.0), &self.look, cx);
        if before.unmonitored != self.look.unmonitored {
            self.load(cx);
        }
        self.arrange(cx);
    }

    /// The days of the month that have something, from today on in this month.
    fn agenda(&self, cx: &App) -> Vec<(Date, Vec<Entry>)> {
        let today = format::now().date();
        let current = self.month == today.first_of_month();
        self.days
            .read(cx)
            .value()
            .into_iter()
            .flat_map(|days| days.iter())
            .filter(|(day, _)| day.first_of_month() == self.month && (!current || **day >= today))
            .map(|(day, entries)| (*day, entries.clone()))
            .collect()
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let sections = self
            .agenda(cx)
            .into_iter()
            .map(|(day, entries)| Section::new(format::day(day), entries.len()))
            .collect();
        self.list.set(sections);
        cx.notify();
    }

    fn row(arr: &Arr, entry: &Entry, cx: &App) -> AnyElement {
        let scheme = cx.scheme();
        let (color, says) = match entry.state {
            State::There => (healthy(), "On disk"),
            State::Missing => (scheme.error, "Missing"),
            State::Later => (scheme.primary, "Not out yet"),
            State::NotMonitored => (scheme.outline, "Not monitored"),
        };
        let (arr, item, album) = (arr.clone(), entry.item, entry.album);
        Row::new(SharedString::from(entry.key.clone()), entry.title.clone())
            .single()
            .line(format::joined([entry.time.clone(), entry.line.clone()]))
            .leading(
                Poster::new(
                    Some(arr.id.clone()),
                    entry.poster.clone(),
                    entry.title.clone(),
                    shape(arr.app),
                    px(40.),
                )
                .radius(px(4.)),
            )
            .trailing(
                div()
                    .id("state")
                    .role(Role::Image)
                    .aria_label(says)
                    .m(px(16.))
                    .size(px(10.))
                    .rounded_full()
                    .bg(color),
            )
            .on_click(move |_, _, cx| match album {
                Some(album) => open_page(
                    &arr,
                    ArrPage::Album {
                        artist: item,
                        album,
                    },
                    cx,
                ),
                None => open_item(&arr, item, cx),
            })
            .into_any_element()
    }

    fn header(day: Date, cx: &App) -> AnyElement {
        let scheme = cx.scheme();
        let today = day == format::now().date();
        line()
            .id(SharedString::from(day.to_string()))
            .role(Role::Heading)
            .aria_label(format::day(day))
            .w_full()
            .gap(px(8.))
            .px(px(16.))
            .pt(px(10.))
            .pb(px(6.))
            .bg(scheme.surface)
            .child(match today {
                true => div()
                    .px(px(8.))
                    .py(px(2.))
                    .rounded_full()
                    .bg(scheme.primary)
                    .text_color(scheme.on_primary)
                    .label_large()
                    .child(day.strftime("%b %-d").to_string()),
                false => div()
                    .label_large()
                    .text_color(scheme.on_surface)
                    .child(day.strftime("%b %-d").to_string()),
            })
            .child(
                div()
                    .label_medium()
                    .text_color(match today {
                        true => scheme.primary,
                        false => scheme.on_surface_variant,
                    })
                    .child(match today {
                        true => "TODAY".to_owned(),
                        false => day.strftime("%A").to_string().to_uppercase(),
                    }),
            )
            .into_any_element()
    }

    fn grid(&self, days: &Days, cx: &mut Context<Self>) -> AnyElement {
        let scheme = cx.scheme();
        // 0 is Sunday for the servers. Until they answer, a week starts on Monday.
        let start = self
            .interface
            .read(cx)
            .value()
            .and_then(|config| {
                Weekday::from_sunday_zero_offset(i8::try_from(config.first_day_of_week).ok()?).ok()
            })
            .unwrap_or(Weekday::Monday);
        let (first, last) = weeks(self.month, start);
        let today = format::now().date();
        let mut all = first
            .series(1.day())
            .take_while(|day| *day <= last)
            .collect::<Vec<_>>();
        let names = line().w_full().children(all.iter().take(7).map(|day| {
            div()
                .flex_1()
                .text_center()
                .label_small()
                .text_color(scheme.on_surface_variant)
                .child(day.strftime("%a").to_string())
        }));
        let mut rows = Vec::new();
        while !all.is_empty() {
            let rest = all.split_off(all.len().min(7));
            let week = std::mem::replace(&mut all, rest);
            rows.push(line().w_full().children(week.into_iter().map(|day| {
                let entries = days.get(&day);
                let count = entries.map_or(0, Vec::len);
                let missing = entries
                    .is_some_and(|all| all.iter().any(|entry| entry.state == State::Missing));
                let inside = day.first_of_month() == self.month;
                let now = day == today;
                let chosen = day == self.chosen;
                div().flex_1().p(px(1.)).child(
                    div()
                        .id(SharedString::from(day.to_string()))
                        .role(Role::Button)
                        .aria_label(match count {
                            0 => format::day(day),
                            count => format!(
                                "{}, {}",
                                format::day(day),
                                format::count(count, "release", "releases")
                            ),
                        })
                        .aria_selected(chosen)
                        .relative()
                        .w_full()
                        .h(px(52.))
                        .rounded(px(10.))
                        .cursor_pointer()
                        .when(now, |this| this.bg(scheme.secondary_container))
                        .border_2()
                        .border_color(match chosen {
                            true => scheme.primary,
                            false => gpui::transparent_black(),
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.chosen = day;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .absolute()
                                .top(px(4.))
                                .left(px(6.))
                                .label_medium()
                                .text_color(match (now, inside) {
                                    (true, _) => scheme.on_secondary_container,
                                    (false, true) => scheme.on_surface,
                                    _ => scheme.on_surface_variant.opacity(0.5),
                                })
                                .child(day.day().to_string()),
                        )
                        .when(count > 0, |this| {
                            let (back, front) = match (missing, inside) {
                                (true, _) => (scheme.error, scheme.on_error),
                                _ => (scheme.primary, scheme.on_primary),
                            };
                            this.child(
                                div()
                                    .absolute()
                                    .bottom(px(4.))
                                    .right(px(4.))
                                    .px(px(6.))
                                    .rounded_full()
                                    .label_small()
                                    .bg(back.opacity(if inside { 1. } else { 0.5 }))
                                    .text_color(front)
                                    .child(count.to_string()),
                            )
                        })
                        .child(ripple(scheme.on_surface, Some(px(10.)))),
                )
            })));
        }
        col()
            .w_full()
            .px(px(12.))
            .gap(px(2.))
            .child(names)
            .children(rows)
            .into_any_element()
    }
}

impl Page for Calendar {}

impl Render for Calendar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scheme = cx.scheme();
        let wide = content_width(window) >= px(640.);
        let remote = self.days.clone();
        let look = self.look;
        let month = self.month;
        let loading = |cx: &App| skeleton_rows(Some((px(40.), px(60.))), cx).into_any_element();
        let body = match load::shown(&remote, cx, loading) {
            Err(instead) => instead,
            Ok(_) if look.agenda && self.list.is_empty() => {
                empty(Icon::Event, "Nothing this month", cx).into_any_element()
            }
            Ok(_) if look.agenda => {
                let all = self.agenda(cx);
                let (arr, headers) = (
                    self.arr.clone(),
                    all.iter().map(|(day, _)| *day).collect::<Vec<_>>(),
                );
                SectionList::new(&self.list, move |section, row, _, cx| {
                    match all.get(section).and_then(|(_, entries)| entries.get(row)) {
                        Some(entry) => Self::row(&arr, entry, cx),
                        None => div().into_any_element(),
                    }
                })
                .header(move |section, _, cx| match headers.get(section) {
                    Some(day) => Self::header(*day, cx),
                    None => div().into_any_element(),
                })
                .into_any_element()
            }
            Ok(days) => {
                let grid = self.grid(&days, cx);
                let entries = days.get(&self.chosen).cloned().unwrap_or_default();
                let day = col()
                    .w_full()
                    .pt(px(8.))
                    .child(Self::header(self.chosen, cx))
                    .when(entries.is_empty(), |this| {
                        this.child(
                            div()
                                .px(px(16.))
                                .py(px(8.))
                                .body_medium()
                                .text_color(cx.scheme().on_surface_variant)
                                .child("Nothing"),
                        )
                    })
                    .children(entries.iter().map(|entry| Self::row(&self.arr, entry, cx)));
                match wide {
                    true => line()
                        .size_full()
                        .items_start()
                        .child(
                            div()
                                .id("grid")
                                .flex_1()
                                .h_full()
                                .overflow_y_scroll()
                                .child(grid),
                        )
                        .child(
                            div()
                                .id("day")
                                .flex_none()
                                .w(relative(0.42))
                                .h_full()
                                .overflow_y_scroll()
                                .track_scroll(&self.scroll)
                                .child(day)
                                .child(Foot),
                        )
                        .into_any_element(),
                    false => div()
                        .id("month")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .child(grid)
                        .child(day)
                        .child(Foot)
                        .into_any_element(),
                }
            }
        };
        let bar =
            col()
                .flex_none()
                .w_full()
                .child(
                    line()
                        .px(px(4.))
                        .child(
                            IconButton::new("before", Icon::ChevronLeft, "Previous month")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.go(month.saturating_sub(1.month()), cx);
                                })),
                        )
                        .child(
                            div()
                                .flex_1()
                                .text_center()
                                .title_medium()
                                .text_color(scheme.on_surface)
                                .child(month.strftime("%B %Y").to_string()),
                        )
                        .child(
                            IconButton::new("after", Icon::ChevronRight, "Next month").on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.go(month.saturating_add(1.month()), cx);
                                }),
                            ),
                        ),
                )
                .child(
                    line()
                        .gap(px(8.))
                        .px(px(16.))
                        .child(Chip::new("month", "Month").selected(!look.agenda).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.set_look(|look| look.agenda = false, cx);
                            }),
                        ))
                        .child(Chip::new("agenda", "List").selected(look.agenda).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.set_look(|look| look.agenda = true, cx);
                            }),
                        ))
                        .child(div().flex_1())
                        .child(
                            Chip::new("unmonitored", "Unmonitored")
                                .selected(look.unmonitored)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.set_look(|look| look.unmonitored = !look.unmonitored, cx);
                                })),
                        ),
                );
        let refreshing = remote.read(cx).refreshing();
        let stale = remote.read(cx).stale();
        let (scroll, at_top) = (self.scroll.clone(), self.list.at_top());
        Scaffold::new("Calendar")
            .action(
                IconButton::new("today", Icon::Today, "Today")
                    .on_click(cx.listener(|this, _, _, cx| this.go(format::now().date(), cx))),
            )
            .below_bar(bar)
            .body(
                col()
                    .size_full()
                    .children(stale.map(|text| stale_line(text, cx).flex_none()))
                    .child(div().flex_1().min_h_0().child(pull::refreshable(
                        "calendar",
                        refreshing,
                        move || match look.agenda {
                            true => at_top(),
                            false => scroll.offset().y >= px(0.),
                        },
                        move |_, cx| load::refresh(&remote, cx),
                        body,
                    ))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;
    use serde_json::json;

    #[test]
    fn a_month_fills_whole_weeks() {
        let (first, last) = weeks(date(2026, 12, 1), Weekday::Monday);
        assert_eq!((first, last), (date(2026, 11, 30), date(2027, 1, 3)));
        let (first, last) = weeks(date(2026, 2, 1), Weekday::Sunday);
        assert_eq!((first, last), (date(2026, 2, 1), date(2026, 2, 28)));
    }

    #[test]
    fn a_movie_is_there_once_for_each_release() {
        let all: Vec<Movie> = vec![
            serde_json::from_value(json!({
                "id": 1, "title": "A", "monitored": true, "isAvailable": true,
                "inCinemas": "2026-12-02T00:00:00Z",
                "digitalRelease": "2026-12-30T00:00:00Z",
                "physicalRelease": "2027-05-01T00:00:00Z"
            }))
            .unwrap_or_default(),
        ];
        let days = movies(
            all,
            date(2026, 11, 24),
            date(2027, 1, 7),
            date(2026, 12, 25),
        );
        let shown: Vec<_> = days
            .iter()
            .map(|(day, entries)| (day.day(), entries[0].state))
            .collect();
        assert_eq!(shown, [(2, State::Missing), (30, State::Later)]);
    }

    #[test]
    fn an_episode_without_a_date_is_left_out() {
        let all: Vec<Episode> =
            vec![serde_json::from_value(json!({ "id": 1, "seriesId": 2 })).unwrap_or_default()];
        assert!(episodes(all, 0).is_empty());
    }
}
