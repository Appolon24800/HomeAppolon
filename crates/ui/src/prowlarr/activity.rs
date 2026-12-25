//! What the indexers were asked, and how they did.

use api::{
    Arr, EventKind, HistoryItem, Indexer, IndexerStat, IndexerStats, List, Paging, prowlarr,
};
use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, Div, Entity, Hsla, ScrollHandle, Subscription, Window, div, px,
    relative,
};

use crate::action::Action;
use crate::bazarr::library::sheet_frame;
use crate::bazarr::listing::{Chunk, Listing};
use crate::bazarr::{mark, when};
use crate::format;
use crate::kit::{
    Chip, Icon, IconButton, Row, Scaffold, Type as _, col, empty, form, group_header, line, pull,
    skeleton_rows, stale_line,
};
use crate::load::{self, Remote};
use crate::shell;
use crate::theme::{ActiveTheme as _, healthy};

const PAGE: i64 = 50;

/// The kinds of event as Prowlarr numbers them in a question.
const KINDS: [(i64, &str); 4] = [(2, "Searches"), (1, "Grabs"), (3, "RSS"), (4, "Sign-ins")];

pub(super) struct History {
    arr: Arr,
    list: Entity<Listing<HistoryItem>>,
    indexers: Entity<Remote<List<Indexer>>>,
    kind: Option<i64>,
    failed: bool,
    indexer: Option<i64>,
    _watch: [Subscription; 2],
}

impl History {
    pub fn new(arr: Arr, cx: &mut Context<Self>) -> Self {
        let indexers = Remote::new(arr.list::<Indexer>(), cx);
        let names = indexers.clone();
        let list = Listing::new(
            "prowlarr-history",
            source(&arr, None, false, None),
            (Icon::History, "Nothing happened yet"),
            move |item, _, cx| {
                let name = names
                    .read(cx)
                    .value()
                    .and_then(|all| all.iter().find(|indexer| indexer.id == item.indexer_id))
                    .map(|indexer| indexer.name.clone())
                    .unwrap_or_default();
                history_row(item, name, cx)
            },
            cx,
        );
        let rows = list.clone();
        Self {
            _watch: [
                cx.observe(&list, |_, _, cx| cx.notify()),
                // The rows show the names, which can come after the history.
                cx.observe(&indexers, move |_, _, cx| {
                    rows.update(cx, |_, cx| cx.notify());
                    cx.notify();
                }),
            ],
            arr,
            list,
            indexers,
            kind: None,
            failed: false,
            indexer: None,
        }
    }

    fn change(&mut self, change: impl FnOnce(&mut Self), cx: &mut Context<Self>) {
        change(self);
        let load = source(&self.arr, self.kind, self.failed, self.indexer);
        self.list.update(cx, |list, cx| list.replace(load, cx));
        cx.notify();
    }

    fn clear(&self, cx: &mut Context<Self>) {
        let arr = self.arr.clone();
        shell::confirm(
            "Clear the history?",
            "Prowlarr forgets every search and grab.",
            "Clear",
            move |_, cx| {
                Action::new(prowlarr::clear_history(&arr))
                    .done("Clearing")
                    .run(cx);
            },
            cx,
        );
    }

    fn choose_indexer(&self, cx: &mut Context<Self>) {
        let (this, indexers) = (cx.weak_entity(), self.indexers.clone());
        shell::sheet(
            move |window, cx| {
                let this = this.clone();
                let chosen = this.upgrade().and_then(|this| this.read(cx).indexer);
                let body = load::view(
                    &indexers,
                    window,
                    cx,
                    |cx| skeleton_rows(None, cx).h(px(240.)).into_any_element(),
                    move |all, _, _| {
                        let choices = std::iter::once((None, "All indexers".to_owned()))
                            .chain(all.iter().map(|item| (Some(item.id), item.name.clone())));
                        col()
                            .id("indexers")
                            .min_h_0()
                            .overflow_y_scroll()
                            .children(choices.map(|(id, name)| {
                                let this = this.clone();
                                Row::new(("indexer", id.unwrap_or(0) as usize), name)
                                    .leading(crate::kit::Radio(chosen == id))
                                    .on_click(move |_, _, cx| {
                                        shell::close(cx);
                                        this.update(cx, |this, cx| {
                                            this.change(|this| this.indexer = id, cx);
                                        })
                                        .ok();
                                    })
                            }))
                            .into_any_element()
                    },
                );
                sheet_frame("Indexer", body, cx)
            },
            cx,
        );
    }
}

fn source(
    arr: &Arr,
    kind: Option<i64>,
    failed: bool,
    indexer: Option<i64>,
) -> impl Fn(usize, &mut App) -> Entity<Remote<Chunk<HistoryItem>>> + 'static {
    let arr = arr.clone();
    move |page, cx| {
        let paging = Paging::first(PAGE).page(page as i64 + 1).sort("date", true);
        let indexers: Vec<i64> = indexer.into_iter().collect();
        Remote::map(
            prowlarr::history(&arr, &paging, kind, &indexers, failed.then_some(false)),
            |answer| Chunk {
                more: answer.has_more(),
                items: answer.records,
            },
            cx,
        )
    }
}

fn data<'a>(item: &'a HistoryItem, name: &str) -> &'a str {
    item.data.get(name).map_or("", String::as_str)
}

fn history_row(item: &HistoryItem, indexer: String, cx: &App) -> AnyElement {
    let (name, icon) = match item.event_type {
        EventKind::ReleaseGrabbed => ("Grab", Icon::Download),
        EventKind::IndexerRss => ("RSS", Icon::RssFeed),
        EventKind::IndexerAuth => ("Sign-in", Icon::Lock),
        EventKind::IndexerInfo => ("Information", Icon::Info),
        _ => ("Search", Icon::Search),
    };
    let query = [
        data(item, "query"),
        data(item, "grabTitle"),
        data(item, "title"),
    ]
    .into_iter()
    .find(|text| !text.is_empty())
    .unwrap_or_default()
    .to_owned();
    // An RSS check or a sign-in has no text, so the indexer names the row.
    let (title, below) = match query.is_empty() {
        true => (indexer.clone(), String::new()),
        false => (query, indexer.clone()),
    };
    let elapsed = match data(item, "elapsedTime") {
        "" => String::new(),
        time => format!("{time} ms"),
    };
    let results = data(item, "queryResults")
        .parse::<usize>()
        .map(|count| format::count(count, "result", "results"))
        .unwrap_or_default();
    let shown = item.clone();
    let mut row = Row::new(("history", item.id as usize), title)
        .icon(icon, cx)
        .line(format::joined([below, name.to_owned(), results]))
        .line(format::joined([
            when(&item.date),
            elapsed,
            data(item, "source").to_owned(),
        ]))
        .on_click(move |_, _, cx| open_event(&shown, &indexer, cx));
    if !item.successful {
        row = row.trailing(mark(Icon::ErrorOutline.sized(px(20.), cx.scheme().error)));
    }
    row.into_any_element()
}

/// Everything Prowlarr noted. An address can hold the key of an indexer and stays out.
fn open_event(item: &HistoryItem, indexer: &str, cx: &mut App) {
    let mut facts = vec![
        ("Indexer".to_owned(), indexer.to_owned()),
        ("Time".to_owned(), when(&item.date)),
    ];
    facts.extend(
        item.data
            .iter()
            .filter(|(name, value)| {
                let name = name.to_lowercase();
                !value.is_empty() && !name.contains("url") && !name.contains("key")
            })
            .map(|(name, value)| (words(name), value.clone())),
    );
    shell::sheet(
        move |_, cx| {
            let rows = facts
                .iter()
                .enumerate()
                .filter(|(_, (_, value))| !value.is_empty())
                .map(|(place, (name, value))| {
                    Row::new(("fact", place), name.clone()).line(value.clone())
                });
            let body = col()
                .id("event")
                .min_h_0()
                .overflow_y_scroll()
                .children(rows);
            sheet_frame("Details", body, cx)
        },
        cx,
    );
}

/// `queryResults` as "Query results".
fn words(name: &str) -> String {
    let mut text = String::with_capacity(name.len() + 4);
    for (place, letter) in name.chars().enumerate() {
        match (place, letter.is_uppercase()) {
            (0, _) => text.extend(letter.to_uppercase()),
            (_, true) => {
                text.push(' ');
                text.extend(letter.to_lowercase());
            }
            (_, false) => text.push(letter),
        }
    }
    text
}

impl shell::Page for History {}

impl Render for History {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let any = self.list.read(cx).items(cx).next().is_some();
        let chips = KINDS
            .into_iter()
            .map(|(kind, name)| {
                let on = self.kind == Some(kind);
                Chip::new(name, name)
                    .selected(on)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change(|this| this.kind = (!on).then_some(kind), cx);
                    }))
            })
            .chain([Chip::new("failed", "Failed")
                .selected(self.failed)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.change(|this| this.failed = !this.failed, cx);
                }))])
            .collect::<Vec<_>>();
        Scaffold::new("History")
            .action(
                IconButton::new("indexer", Icon::FilterList, "Indexer")
                    .selected(self.indexer.is_some())
                    .on_click(cx.listener(|this, _, _, cx| this.choose_indexer(cx))),
            )
            .actions(any.then(|| {
                IconButton::new("clear", Icon::DeleteSweep, "Clear the history")
                    .on_click(cx.listener(|this, _, _, cx| this.clear(cx)))
                    .into_any_element()
            }))
            .below_bar(
                line()
                    .id("kinds")
                    .flex_none()
                    .overflow_x_scroll()
                    .gap(px(8.))
                    .px(px(16.))
                    .children(chips),
            )
            .body(self.list.clone())
    }
}

/// How far back the statistics go.
const SPANS: [(i64, &str); 4] = [(1, "Day"), (7, "Week"), (30, "Month"), (365, "Year")];

pub(super) struct Stats {
    arr: Arr,
    days: i64,
    stats: Entity<Remote<IndexerStats>>,
    scroll: ScrollHandle,
    _watch: Subscription,
}

impl Stats {
    pub fn new(arr: Arr, cx: &mut Context<Self>) -> Self {
        let stats = Self::ask(&arr, 7, cx);
        Self {
            _watch: cx.observe(&stats, |_, _, cx| cx.notify()),
            arr,
            days: 7,
            stats,
            scroll: ScrollHandle::new(),
        }
    }

    fn ask(arr: &Arr, days: i64, cx: &mut App) -> Entity<Remote<IndexerStats>> {
        // Whole hours, so that opening the page again finds the stored answer.
        let now = format::now().timestamp().as_second() / 3600 * 3600;
        Remote::map(
            prowlarr::stats(arr, Some(now - days * 86400), None),
            |mut stats| {
                stats
                    .indexers
                    .sort_by_key(|stat| std::cmp::Reverse(queries(stat)));
                stats
                    .user_agents
                    .sort_by_key(|agent| std::cmp::Reverse(agent.number_of_queries));
                stats
                    .hosts
                    .sort_by_key(|host| std::cmp::Reverse(host.number_of_queries));
                stats
            },
            cx,
        )
    }

    fn show(&mut self, days: i64, cx: &mut Context<Self>) {
        self.days = days;
        self.stats = Self::ask(&self.arr, days, cx);
        self._watch = cx.observe(&self.stats, |_, _, cx| cx.notify());
        cx.notify();
    }
}

fn queries(stat: &IndexerStat) -> i64 {
    stat.number_of_queries + stat.number_of_rss_queries + stat.number_of_auth_queries
}

fn failures(stat: &IndexerStat) -> i64 {
    stat.number_of_failed_queries
        + stat.number_of_failed_rss_queries
        + stat.number_of_failed_auth_queries
        + stat.number_of_failed_grabs
}

/// Grabs for each hundred searches.
fn ratio(grabs: i64, queries: i64) -> String {
    match queries {
        ..=0 => "0%".to_owned(),
        _ => format!("{:.1}%", grabs as f64 * 100. / queries as f64),
    }
}

/// A bar whose length compares it with the largest of its group.
fn bar(value: i64, largest: i64, color: Hsla, cx: &App) -> Div {
    let share = (value as f32 / largest.max(1) as f32).clamp(0., 1.);
    div()
        .w_full()
        .h(px(6.))
        .my(px(3.))
        .rounded(px(3.))
        .bg(cx.scheme().container_highest)
        .child(
            div()
                .h_full()
                .w(relative(share))
                .when(value > 0, |this| this.min_w(px(4.)))
                .rounded(px(3.))
                .bg(color),
        )
}

fn figure(name: &'static str, value: String, cx: &App) -> Div {
    let scheme = cx.scheme();
    col()
        .flex_1()
        .min_w(px(140.))
        .p(px(16.))
        .rounded(px(12.))
        .bg(scheme.container_high)
        .child(
            div()
                .headline_small()
                .text_color(scheme.on_surface)
                .child(value),
        )
        .child(
            div()
                .body_medium()
                .text_color(scheme.on_surface_variant)
                .child(name),
        )
}

fn figures(stats: &IndexerStats, cx: &App) -> AnyElement {
    let sum = |of: fn(&IndexerStat) -> i64| stats.indexers.iter().map(of).sum::<i64>();
    let (asked, grabs) = (sum(queries), sum(|stat| stat.number_of_grabs));
    // Each indexer counts by how often it was asked.
    let weighted: i64 = sum(|stat| stat.average_response_time * queries(stat));
    let average = if asked > 0 { weighted / asked } else { 0 };
    line()
        .flex_wrap()
        .gap(px(12.))
        .p(px(16.))
        .child(figure("Queries", format::grouped(asked), cx))
        .child(figure("Grabs", format::grouped(grabs), cx))
        .child(figure("Grab ratio", ratio(grabs, asked), cx))
        .child(figure(
            "Average answer",
            format!("{} ms", format::grouped(average)),
            cx,
        ))
        .into_any_element()
}

fn content(
    stats: &IndexerStats,
    stale: Option<String>,
    scroll: &ScrollHandle,
    cx: &App,
) -> AnyElement {
    let asked = |stat: &&IndexerStat| queries(stat) > 0 || stat.number_of_grabs > 0;
    if !stats.indexers.iter().any(|stat| asked(&stat)) {
        return empty(Icon::BarChart, "No searches in this time", cx).into_any_element();
    }
    let scheme = cx.scheme();
    let mut rows: Vec<AnyElement> = Vec::new();
    rows.extend(stale.map(|text| stale_line(text, cx).into_any_element()));
    rows.push(figures(stats, cx));
    rows.push(group_header("Queries and grabs", cx).into_any_element());
    let most = stats.indexers.iter().map(queries).max().unwrap_or(0);
    for stat in stats.indexers.iter().filter(asked) {
        let failed = failures(stat);
        let mut row = Row::new(
            ("queries", stat.indexer_id as usize),
            stat.indexer_name.clone(),
        )
        .line(format::joined([
            format::count(queries(stat) as usize, "query", "queries"),
            format::count(stat.number_of_grabs as usize, "grab", "grabs"),
            ratio(stat.number_of_grabs, queries(stat)),
        ]));
        if failed > 0 {
            row = row.colored_line(format!("{} failed", format::grouped(failed)), scheme.error);
        }
        rows.push(
            row.below(
                col()
                    .w_full()
                    .child(bar(queries(stat), most, scheme.primary, cx))
                    .child(bar(stat.number_of_grabs, most, scheme.tertiary, cx)),
            )
            .into_any_element(),
        );
    }
    rows.push(group_header("Average answer", cx).into_any_element());
    let mut slow: Vec<&IndexerStat> = stats.indexers.iter().filter(asked).collect();
    slow.sort_by_key(|stat| std::cmp::Reverse(stat.average_response_time));
    let slowest = slow.first().map_or(0, |stat| stat.average_response_time);
    for stat in slow {
        let time = stat.average_response_time;
        let color = match time {
            ..=1000 => healthy(),
            1001..=4000 => scheme.tertiary,
            _ => scheme.error,
        };
        rows.push(
            Row::new(
                ("answers", stat.indexer_id as usize),
                stat.indexer_name.clone(),
            )
            .line(format!("{} ms", format::grouped(time)))
            .below(bar(time, slowest, color, cx))
            .into_any_element(),
        );
    }
    let agents = stats.user_agents.iter().map(|agent| {
        (
            &agent.user_agent,
            agent.number_of_queries,
            agent.number_of_grabs,
        )
    });
    let hosts = stats
        .hosts
        .iter()
        .map(|host| (&host.host, host.number_of_queries, host.number_of_grabs));
    for (title, list) in [
        ("Applications", agents.collect::<Vec<_>>()),
        ("Hosts", hosts.collect()),
    ] {
        if list.is_empty() {
            continue;
        }
        rows.push(group_header(title, cx).into_any_element());
        let most = list
            .iter()
            .map(|(_, queries, _)| *queries)
            .max()
            .unwrap_or(0);
        for (place, (name, queries, grabs)) in list.into_iter().enumerate() {
            let name = match name.as_str() {
                "" => "Unknown".to_owned(),
                name => name.to_owned(),
            };
            rows.push(
                Row::new((title, place), name)
                    .line(format::joined([
                        format::count(queries as usize, "query", "queries"),
                        format::count(grabs as usize, "grab", "grabs"),
                    ]))
                    .below(bar(queries, most, scheme.primary, cx))
                    .into_any_element(),
            );
        }
    }
    form("stats", scroll, rows).into_any_element()
}

impl shell::Page for Stats {}

impl Render for Stats {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (remote, scroll) = (self.stats.clone(), self.scroll.clone());
        let stale = remote.read(cx).stale();
        let body = load::view(
            &remote,
            window,
            cx,
            |cx| skeleton_rows(None, cx).into_any_element(),
            move |stats, _, cx| content(&stats, stale, &scroll, cx),
        );
        let refreshing = remote.read(cx).refreshing();
        let top = self.scroll.clone();
        let spans = line()
            .id("spans")
            .flex_none()
            .gap(px(8.))
            .px(px(16.))
            .children(SPANS.into_iter().map(|(days, name)| {
                Chip::new(name, name)
                    .selected(self.days == days)
                    .on_click(cx.listener(move |this, _, _, cx| this.show(days, cx)))
            }));
        Scaffold::new("Statistics")
            .below_bar(spans)
            .body(pull::refreshable(
                "stats-pull",
                refreshing,
                move || top.offset().y >= px(0.),
                move |_, cx| load::refresh(&remote, cx),
                body,
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::{ratio, words};

    #[test]
    fn names_and_ratios_read_well() {
        assert_eq!(words("queryResults"), "Query results");
        assert_eq!(words("elapsedTime"), "Elapsed time");
        assert_eq!(ratio(1, 8), "12.5%");
        assert_eq!(ratio(3, 0), "0%");
    }
}
