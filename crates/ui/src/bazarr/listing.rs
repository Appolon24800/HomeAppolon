//! A list of one kind of record, from one answer or from page after page. Filters, orders and
//! groups are worked out off GPUI's thread.

use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, Pixels, Subscription, Task, Window, div, px};
use model::Get;
use serde::de::DeserializeOwned;

use crate::kit::{
    Button, Icon, Section, SectionList, Sections, empty, pull, skeleton_rows, spinner, stale_line,
};
use crate::load::{self, Remote};
use crate::theme::ActiveTheme as _;
use crate::{Services, shell};

/// Some records, and whether more follow.
pub(crate) struct Chunk<T> {
    pub items: Vec<T>,
    pub more: bool,
}

/// Titles, each with the places of its records.
pub(crate) type Groups = Vec<(String, Vec<usize>)>;
pub(crate) type Arrange<T> = Arc<dyn Fn(&[&T]) -> Groups + Send + Sync>;
type Load<T> = Rc<dyn Fn(usize, &mut App) -> Entity<Remote<Chunk<T>>>>;
type DrawRow<T> = Rc<dyn Fn(&T, &mut Window, &mut App) -> AnyElement>;

/// What the rows show: the records as they were when `groups` was worked out.
struct Shown<T> {
    chunks: Vec<Arc<Chunk<T>>>,
    groups: Groups,
}

impl<T> Shown<T> {
    fn get(&self, group: usize, row: usize) -> Option<&T> {
        let mut place = *self.groups.get(group)?.1.get(row)?;
        for chunk in &self.chunks {
            match chunk.items.get(place) {
                Some(item) => return Some(item),
                None => place -= chunk.items.len(),
            }
        }
        None
    }
}

pub(crate) struct Listing<T: Send + Sync + 'static> {
    id: &'static str,
    pages: Vec<Entity<Remote<Chunk<T>>>>,
    load: Load<T>,
    list: Sections,
    shown: Option<Rc<Shown<T>>>,
    arrange: Option<Arrange<T>>,
    arranging: Option<Task<()>>,
    row: DrawRow<T>,
    nothing: (Icon, &'static str),
    picture: Option<(Pixels, Pixels)>,
    watch: Vec<Subscription>,
}

impl<T: Send + Sync + 'static> Listing<T> {
    /// A list whose records come from `load`, which gets the number of the page, from 0.
    pub fn new(
        id: &'static str,
        load: impl Fn(usize, &mut App) -> Entity<Remote<Chunk<T>>> + 'static,
        nothing: (Icon, &'static str),
        row: impl Fn(&T, &mut Window, &mut App) -> AnyElement + 'static,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx: &mut Context<Self>| {
            let mut this = Self {
                id,
                pages: Vec::new(),
                load: Rc::new(load),
                list: Sections::default(),
                shown: None,
                arrange: None,
                arranging: None,
                row: Rc::new(row),
                nothing,
                picture: None,
                watch: Vec::new(),
            };
            let near = cx.weak_entity();
            this.list.on_scroll_near_end(move |_, cx| {
                // The list is being drawn, so it can only change afterwards.
                let near = near.clone();
                cx.defer(move |cx| {
                    near.update(cx, |this, cx| this.next(cx)).ok();
                });
            });
            this.append(cx);
            this
        })
    }

    /// A list that one answer holds completely. `map` turns it into the records to show.
    pub fn whole<A: DeserializeOwned + Send + 'static>(
        id: &'static str,
        get: Get<A>,
        map: impl Fn(A) -> Vec<T> + Send + Sync + 'static,
        nothing: (Icon, &'static str),
        row: impl Fn(&T, &mut Window, &mut App) -> AnyElement + 'static,
        cx: &mut App,
    ) -> Entity<Self> {
        let map = Arc::new(map);
        Self::new(
            id,
            move |_, cx| {
                let map = map.clone();
                Remote::map(
                    get.clone(),
                    move |answer| Chunk {
                        items: map(answer),
                        more: false,
                    },
                    cx,
                )
            },
            nothing,
            row,
            cx,
        )
    }

    /// How large the picture of a row is, for the rows drawn while the list loads.
    pub fn picture(&mut self, width: f32, height: f32) {
        self.picture = Some((px(width), px(height)));
    }

    /// Chooses the records, their order and their groups.
    pub fn arrange(&mut self, arrange: Arrange<T>, cx: &mut Context<Self>) {
        self.arrange = Some(arrange);
        self.work_out(cx);
    }

    /// Starts again with other questions, such as after a filter that the server applies.
    pub fn replace(
        &mut self,
        load: impl Fn(usize, &mut App) -> Entity<Remote<Chunk<T>>> + 'static,
        cx: &mut Context<Self>,
    ) {
        self.load = Rc::new(load);
        self.pages.clear();
        self.watch.clear();
        self.shown = None;
        self.arranging = None;
        self.list.scroll_to_top();
        self.append(cx);
    }

    fn append(&mut self, cx: &mut Context<Self>) {
        let page = (self.load.clone())(self.pages.len(), cx);
        self.watch
            .push(cx.observe(&page, |this: &mut Self, _, cx| this.work_out(cx)));
        self.pages.push(page);
        self.work_out(cx);
    }

    /// Loads the next page once the last one is there and says that more follows.
    fn next(&mut self, cx: &mut Context<Self>) {
        let more = self
            .pages
            .last()
            .and_then(|page| page.read(cx).value().map(|chunk| chunk.more));
        if more == Some(true) {
            self.append(cx);
        }
    }

    fn work_out(&mut self, cx: &mut Context<Self>) {
        let chunks: Vec<_> = self
            .pages
            .iter()
            .map_while(|page| page.read(cx).value().cloned())
            .collect();
        cx.notify();
        if chunks.is_empty() {
            return;
        }
        let arrange = self.arrange.clone();
        let client = cx.global::<Services>().client.clone();
        let work = load::offload(&client, move || {
            let items: Vec<&T> = chunks.iter().flat_map(|chunk| &chunk.items).collect();
            let groups = match &arrange {
                Some(arrange) => arrange(&items),
                None => vec![(String::new(), (0..items.len()).collect())],
            };
            Shown { chunks, groups }
        });
        // A newer request replaces this task, so an older order cannot come after it.
        self.arranging = Some(cx.spawn(async move |this, cx| {
            let Ok(shown) = work.await else { return };
            this.update(cx, |this, cx| {
                this.shown = Some(Rc::new(shown));
                cx.notify();
            })
            .ok();
        }));
    }

    pub fn to_top(&self) {
        self.list.scroll_to_top();
    }

    pub fn refresh(&self, cx: &mut App) {
        for page in &self.pages {
            load::refresh(page, cx);
        }
    }

    /// The records the server sent so far, before any filter.
    pub fn items<'a>(&'a self, cx: &'a App) -> impl Iterator<Item = &'a T> {
        self.pages
            .iter()
            .filter_map(|page| page.read(cx).value())
            .flat_map(|chunk| &chunk.items)
    }

    /// How many records the filters leave.
    pub fn count(&self) -> usize {
        self.shown.as_ref().map_or(0, |shown| {
            shown.groups.iter().map(|(_, places)| places.len()).sum()
        })
    }

    /// The records the filters leave, in their order.
    pub fn visible(&self) -> Vec<&T> {
        let Some(shown) = &self.shown else {
            return Vec::new();
        };
        (0..shown.groups.len())
            .flat_map(|group| {
                let rows = shown.groups.get(group).map_or(0, |group| group.1.len());
                (0..rows).filter_map(move |row| shown.get(group, row))
            })
            .collect()
    }

    /// The row below the others: more is loading, or the next page failed.
    fn foot(&self, cx: &App) -> Option<AnyElement> {
        let last = self.pages.get(1..)?.last()?;
        let page = last.read(cx);
        if page.value().is_some() {
            return None;
        }
        let line = div().flex().justify_center().py(px(12.));
        let retry = last.clone();
        Some(match page.error() {
            Some(_) => line
                .child(
                    Button::text("more", "Load more")
                        .on_click(move |_, _, cx| load::refresh(&retry, cx)),
                )
                .into_any_element(),
            None => line
                .child(spinner(px(24.), cx.scheme().primary))
                .into_any_element(),
        })
    }
}

impl<T: Send + Sync + 'static> Render for Listing<T> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(first) = self.pages.first().cloned() else {
            return div().into_any_element();
        };
        let refreshing = self.pages.iter().any(|page| page.read(cx).refreshing());
        let stale = first.read(cx).stale();
        let foot = self.foot(cx).is_some();
        let body = match self.shown.clone() {
            Some(shown) if first.read(cx).value().is_some() => {
                // The line above and the row below are groups of their own.
                let mut sections = vec![Section::new("", usize::from(stale.is_some()))];
                sections.extend(
                    shown
                        .groups
                        .iter()
                        .map(|(title, places)| Section::new(title.clone(), places.len())),
                );
                sections.push(Section::new("", usize::from(foot)));
                let last = sections.len() - 1;
                self.list.set(sections);
                if self.count() == 0 && !foot {
                    let page = empty(self.nothing.0, self.nothing.1, cx);
                    div()
                        .id("nothing")
                        .size_full()
                        .flex()
                        .flex_col()
                        .children(stale.map(|text| stale_line(text, cx)))
                        .child(page)
                        .into_any_element()
                } else {
                    let row = self.row.clone();
                    let this = cx.weak_entity();
                    SectionList::new(&self.list, move |group, place, window, cx| {
                        if group == 0 {
                            return stale_line(stale.clone().unwrap_or_default(), cx)
                                .into_any_element();
                        }
                        if group == last {
                            return this
                                .upgrade()
                                .and_then(|this| this.read(cx).foot(cx))
                                .unwrap_or_else(|| gpui::Empty.into_any_element());
                        }
                        match shown.get(group - 1, place) {
                            Some(item) => row(item, window, cx),
                            None => gpui::Empty.into_any_element(),
                        }
                    })
                    .into_any_element()
                }
            }
            _ => {
                let picture = self.picture;
                load::view(
                    &first,
                    window,
                    cx,
                    |cx| skeleton_rows(picture, cx).into_any_element(),
                    // The order is being worked out, which takes less than a frame.
                    |_, _, _| div().size_full().into_any_element(),
                )
            }
        };
        let this = cx.weak_entity();
        pull::refreshable(
            self.id,
            refreshing,
            self.list.at_top(),
            move |_, cx| {
                this.update(cx, |this, cx| this.refresh(cx)).ok();
            },
            body,
        )
        .into_any_element()
    }
}

type Actions<T> = Rc<dyn Fn(&Entity<Listing<T>>, &mut App) -> Vec<AnyElement>>;

/// A page that is one [`Listing`] under a title.
pub(crate) struct ListPage<T: Send + Sync + 'static> {
    title: &'static str,
    listing: Entity<Listing<T>>,
    actions: Option<Actions<T>>,
    _watch: Subscription,
}

impl<T: Send + Sync + 'static> ListPage<T> {
    pub fn new(title: &'static str, listing: Entity<Listing<T>>, cx: &mut Context<Self>) -> Self {
        Self {
            title,
            _watch: cx.observe(&listing, |_, _, cx| cx.notify()),
            listing,
            actions: None,
        }
    }

    /// The buttons of the bar.
    pub fn actions(
        mut self,
        actions: impl Fn(&Entity<Listing<T>>, &mut App) -> Vec<AnyElement> + 'static,
    ) -> Self {
        self.actions = Some(Rc::new(actions));
        self
    }
}

impl<T: Send + Sync + 'static> shell::Page for ListPage<T> {}

impl<T: Send + Sync + 'static> Render for ListPage<T> {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let actions = self
            .actions
            .clone()
            .map(|actions| actions(&self.listing, cx))
            .unwrap_or_default();
        crate::kit::Scaffold::new(self.title)
            .actions(actions)
            .body(self.listing.clone())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use api::prowlarr;
    use api::{Arr, HistoryItem, Paging};
    use gpui::TestAppContext;
    use model::{AppType, ServerId};

    use super::*;
    use crate::demo::{Demo, Options};

    fn start(cx: &mut TestAppContext, options: Options) -> Demo {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let folder = format!(
            "homelab-listing-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let demo = Demo::new(Options {
            inline: true,
            files: std::env::temp_dir().join(folder),
            ..options
        });
        let services = demo.services();
        cx.update(|cx| crate::init(services, cx));
        demo
    }

    /// The history of the demo's Prowlarr, in pages of 50.
    fn history(cx: &mut TestAppContext, kind: Option<i64>) -> Entity<Listing<HistoryItem>> {
        cx.update(|cx| {
            Listing::new(
                "history",
                pages(kind),
                (Icon::History, "Nothing"),
                |_, _, _| gpui::Empty.into_any_element(),
                cx,
            )
        })
    }

    fn pages(kind: Option<i64>) -> impl Fn(usize, &mut App) -> Entity<Remote<Chunk<HistoryItem>>> {
        let arr = Arr::new(&ServerId("prowlarr".into()), AppType::Prowlarr);
        move |page, cx| {
            let paging = Paging::first(50).page(page as i64 + 1);
            Remote::map(
                prowlarr::history(&arr, &paging, kind, &[], None),
                |answer| Chunk {
                    more: answer.has_more(),
                    items: answer.records,
                },
                cx,
            )
        }
    }

    #[gpui::test]
    fn loads_page_after_page_and_stops_at_the_end(cx: &mut TestAppContext) {
        start(cx, Options::default());
        let list = history(cx, None);
        cx.run_until_parked();
        assert_eq!(list.read_with(cx, |list, _| list.count()), 50);
        for _ in 0..6 {
            list.update(cx, |list, cx| list.next(cx));
            cx.run_until_parked();
        }
        // The demo has three events for each of its 60 titles.
        assert_eq!(list.read_with(cx, |list, _| list.count()), 180);
        assert_eq!(list.read_with(cx, |list, _| list.pages.len()), 4);
        let ids: Vec<i64> = list.read_with(cx, |list, _| {
            list.visible().iter().map(|item| item.id).collect()
        });
        assert_eq!(ids, (1..=180).collect::<Vec<_>>());
    }

    #[gpui::test]
    fn filters_keep_rows_and_records_together(cx: &mut TestAppContext) {
        start(cx, Options::default());
        let list = history(cx, None);
        list.update(cx, |list, cx| list.next(cx));
        cx.run_until_parked();
        list.update(cx, |list, cx| {
            list.arrange(
                Arc::new(|items| {
                    let bad = (0..items.len()).filter(|place| !items[*place].successful);
                    vec![("Failed".to_owned(), bad.rev().collect())]
                }),
                cx,
            );
        });
        cx.run_until_parked();
        list.update(cx, |list, cx| list.next(cx));
        cx.run_until_parked();
        list.read_with(cx, |list, _| {
            let rows = list.visible();
            assert!(rows.len() > 7 && rows.iter().all(|item| !item.successful));
            assert!(rows.is_sorted_by_key(|item| std::cmp::Reverse(item.id)));
        });
    }

    #[gpui::test]
    fn another_question_drops_the_answers_of_the_last(cx: &mut TestAppContext) {
        let demo = start(cx, Options::default());
        demo.hold();
        let list = history(cx, None);
        cx.run_until_parked();
        list.update(cx, |list, cx| list.replace(pages(Some(1)), cx));
        cx.run_until_parked();
        demo.release("history");
        cx.run_until_parked();
        assert_eq!(list.read_with(cx, |list, _| list.pages.len()), 1);
        assert_eq!(list.read_with(cx, |list, _| list.count()), 50);
    }

    #[gpui::test]
    fn an_empty_answer_shows_no_rows(cx: &mut TestAppContext) {
        start(
            cx,
            Options {
                items: 0,
                ..Options::default()
            },
        );
        let list = history(cx, None);
        cx.run_until_parked();
        list.update(cx, |list, cx| list.next(cx));
        assert_eq!(list.read_with(cx, |list, _| list.count()), 0);
        assert_eq!(list.read_with(cx, |list, _| list.pages.len()), 1);
    }
}
