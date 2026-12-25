//! One search over all servers: what the libraries hold, and what could be added.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use api::Arr;
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, Subscription, Task, Window, div, px};
use model::Server;

use crate::Services;
use crate::arr::add::{Hit, hit_row, lookup};
use crate::arr::item::{self, Item, Refs};
use crate::arr::{covers, open_item};
use crate::format;
use crate::hub::EventHub;
use crate::kit::{
    Chip, FieldEvent, Icon, Keyboard, Poster, Row, Scaffold, Section, SectionList, Sections,
    TextField, Type as _, empty, line, spinner,
};
use crate::load::{self, Remote};
use crate::shell::Page;
use crate::theme::ActiveTheme as _;

/// How many of one library show before the list of what could be added.
const MOST: usize = 30;

/// What to look for in a text another app shared: the title of a page, or the id in a link.
pub(crate) fn shared_query(text: &str) -> String {
    let text = text.trim();
    let link = text
        .split_whitespace()
        .find(|word| word.starts_with("http://") || word.starts_with("https://"));
    if let Some(url) = link.and_then(|link| url::Url::parse(link).ok()) {
        let host = url
            .host_str()
            .unwrap_or_default()
            .trim_start_matches("www.")
            .to_owned();
        let mut parts = url
            .path_segments()
            .into_iter()
            .flatten()
            .filter(|part| !part.is_empty());
        let id = |part: &str| {
            let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
            (!digits.is_empty()).then_some(digits)
        };
        if host.ends_with("imdb.com")
            && let Some(id) = parts.clone().find(|part| part.starts_with("tt"))
        {
            return format!("imdb:{id}");
        }
        if host.ends_with("themoviedb.org")
            && parts.next() == Some("movie")
            && let Some(id) = parts.next().and_then(id)
        {
            return format!("tmdb:{id}");
        }
        // What stands beside the link is the title the other app gave.
        let rest: Vec<_> = text
            .split_whitespace()
            .filter(|word| !word.starts_with("http"))
            .collect();
        if !rest.is_empty() {
            return rest.join(" ");
        }
        return url
            .path_segments()
            .into_iter()
            .flatten()
            .rfind(|part| !part.is_empty())
            .map(|part| part.replace(['-', '_', '+'], " "))
            .unwrap_or_default();
    }
    text.to_owned()
}

/// One server's part of the answer.
struct Part {
    server: Server,
    arr: Arr,
    library: Entity<Remote<Vec<Item>>>,
    refs: Entity<Refs>,
    new: Option<Entity<Remote<Vec<Hit>>>>,
    /// The items that fit, and the library they count in.
    found: Option<(Arc<Vec<Item>>, Vec<usize>)>,
    _watch: Vec<Subscription>,
}

enum Line {
    Known(Arc<Vec<Item>>, usize),
    New(Arc<Vec<Hit>>, usize),
    /// The server still looks.
    Waiting,
    Failed(String),
}

pub struct Search {
    field: Entity<TextField>,
    parts: Vec<Part>,
    /// Servers left out, by place.
    off: HashMap<usize, bool>,
    term: String,
    groups: Rc<Vec<(usize, Vec<Line>)>>,
    list: Sections,
    waiting: Option<Task<()>>,
    finding: Option<Task<()>>,
    _watch: Subscription,
}

impl Search {
    pub fn new(query: String, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| {
            TextField::new("", cx)
                .placeholder("Search all servers")
                .keyboard(Keyboard::Search)
                .value(query)
                .bare()
                .autofocus()
        });
        let watch = cx.subscribe(&field, |this: &mut Self, _, event, cx| match event {
            FieldEvent::Changed => {
                this.find(cx);
                this.ask(Duration::from_millis(450), cx);
            }
            FieldEvent::Submit => this.ask(Duration::ZERO, cx),
        });
        let servers: Vec<Server> = EventHub::entity(cx)
            .read(cx)
            .servers()
            .filter(|server| covers(server.app))
            .cloned()
            .collect();
        let parts = servers
            .into_iter()
            .map(|server| {
                let arr = Arr::from(&server);
                let library = item::library(&arr, cx);
                Part {
                    _watch: vec![cx.observe(&library, |this: &mut Self, _, cx| this.find(cx))],
                    refs: cx.new(|cx| Refs::new(&arr, cx)),
                    server,
                    arr,
                    library,
                    new: None,
                    found: None,
                }
            })
            .collect();
        let mut this = Self {
            field,
            parts,
            off: HashMap::new(),
            term: String::new(),
            groups: Rc::default(),
            list: Sections::default(),
            waiting: None,
            finding: None,
            _watch: watch,
        };
        this.ask(Duration::ZERO, cx);
        this.find(cx);
        this
    }

    /// Looks through the libraries, off GPUI's thread.
    fn find(&mut self, cx: &mut Context<Self>) {
        let query = format::folded(self.field.read(cx).text());
        let libraries: Vec<_> = self
            .parts
            .iter()
            .map(|part| part.library.read(cx).value().cloned())
            .collect();
        let client = cx.global::<Services>().client.clone();
        let found = load::offload(&client, move || {
            let words: Vec<&str> = query.split_whitespace().collect();
            let fits = |item: &Item| words.iter().all(|word| item.haystack.contains(word));
            let search = |items: Arc<Vec<Item>>| {
                let places = items.iter().enumerate().filter(|(_, item)| fits(item));
                let places = match words.is_empty() {
                    true => Vec::new(),
                    false => places.map(|(place, _)| place).take(MOST).collect(),
                };
                (items, places)
            };
            libraries
                .into_iter()
                .map(|items| items.map(search))
                .collect::<Vec<_>>()
        });
        // A newer search drops this one.
        self.finding = Some(cx.spawn(async move |this, cx| {
            let Ok(found) = found.await else { return };
            this.update(cx, |this, cx| {
                for (part, found) in this.parts.iter_mut().zip(found) {
                    part.found = found;
                }
                this.arrange(cx);
            })
            .ok();
        }));
    }

    /// Asks the servers for what they could add, once the typing pauses.
    fn ask(&mut self, after: Duration, cx: &mut Context<Self>) {
        self.waiting = Some(cx.spawn(async move |this, cx| {
            if !after.is_zero() {
                cx.background_executor().timer(after).await;
            }
            this.update(cx, |this, cx| {
                let term = this.field.read(cx).trimmed().to_owned();
                if term == this.term {
                    return;
                }
                this.term = term.clone();
                for part in &mut this.parts {
                    part._watch.truncate(1);
                    part.new = (term.chars().count() >= 2).then(|| lookup(&part.arr, &term, cx));
                    if let Some(new) = &part.new {
                        part._watch
                            .push(cx.observe(new, |this: &mut Self, _, cx| this.arrange(cx)));
                    }
                }
                this.list.scroll_to_top();
                this.arrange(cx);
            })
            .ok();
        }));
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let blank = self.field.read(cx).is_empty();
        let mut groups = Vec::new();
        for (place, part) in self.parts.iter().enumerate() {
            if self.off.get(&place) == Some(&true) || blank {
                continue;
            }
            let mut lines = Vec::new();
            if let Some((items, places)) = &part.found {
                lines.extend(
                    places
                        .iter()
                        .map(|place| Line::Known(items.clone(), *place)),
                );
            }
            if let Some(new) = &part.new {
                let new = new.read(cx);
                match (new.value(), new.error()) {
                    (Some(hits), _) => lines.extend(
                        hits.iter()
                            .enumerate()
                            // What is in the library is above already.
                            .filter(|(_, hit)| !hit.known())
                            .map(|(index, _)| Line::New(hits.clone(), index)),
                    ),
                    (None, Some(error)) => lines.push(Line::Failed(error.to_string())),
                    (None, None) => lines.push(Line::Waiting),
                }
            }
            if !lines.is_empty() {
                groups.push((place, lines));
            }
        }
        self.list.set(
            groups
                .iter()
                .map(|(place, lines)| {
                    Section::new(self.parts[*place].server.name.clone(), lines.len())
                })
                .collect(),
        );
        self.groups = Rc::new(groups);
        cx.notify();
    }

    fn line(&self, group: usize, row: usize, cx: &App) -> Option<AnyElement> {
        let (place, lines) = self.groups.get(group)?;
        let part = self.parts.get(*place)?;
        let scheme = cx.scheme();
        Some(match lines.get(row)? {
            Line::Known(items, index) => {
                let item = items.get(*index)?;
                let (arr, id) = (part.arr.clone(), item.id);
                let year = if item.year > 0 {
                    item.year.to_string()
                } else {
                    String::new()
                };
                let have = match item.total {
                    0 | 1 => String::new(),
                    total => format!("{} / {total}", item.have),
                };
                Row::new(("known", id as usize), item.title.clone())
                    .line(format::joined([year, have]))
                    .when(item.missing, |row| {
                        row.colored_line("Missing", scheme.error)
                    })
                    .leading(
                        Poster::new(
                            Some(part.arr.id.clone()),
                            item.poster.clone(),
                            item.title.clone(),
                            item::shape(part.arr.app),
                            px(44.),
                        )
                        .radius(px(6.)),
                    )
                    .on_click(move |_, _, cx| open_item(&arr, id, cx))
                    .into_any_element()
            }
            Line::New(hits, index) => hit_row(&part.arr, *index, hits.get(*index)?, &part.refs, cx),
            Line::Waiting => line()
                .gap(px(16.))
                .p(px(16.))
                .child(spinner(px(24.), scheme.primary))
                .child(
                    div()
                        .body_medium()
                        .text_color(scheme.on_surface_variant)
                        .child("Looking for more"),
                )
                .into_any_element(),
            Line::Failed(error) => div()
                .px(px(16.))
                .py(px(8.))
                .body_medium()
                .text_color(scheme.error)
                .child(error.clone())
                .into_any_element(),
        })
    }
}

impl Page for Search {}

impl Render for Search {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let blank = self.field.read(cx).is_empty();
        let body = if self.parts.is_empty() {
            empty(Icon::Dns, "No server to search", cx).into_any_element()
        } else if blank {
            empty(Icon::Search, "Movies, series and music", cx).into_any_element()
        } else if self.groups.is_empty() {
            empty(Icon::Search, "Nothing found", cx).into_any_element()
        } else {
            let page = cx.entity();
            SectionList::new(&self.list, move |section, row, _, cx| {
                page.read(cx)
                    .line(section, row, cx)
                    .unwrap_or_else(|| div().into_any_element())
            })
            .into_any_element()
        };
        let several = self.parts.len() > 1;
        let chips = line()
            .id("servers")
            .flex_none()
            .overflow_x_scroll()
            .gap(px(8.))
            .px(px(16.))
            .children(self.parts.iter().enumerate().map(|(place, part)| {
                let on = self.off.get(&place) != Some(&true);
                Chip::new(place, part.server.name.clone())
                    .selected(on)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.off.insert(place, on);
                        this.arrange(cx);
                    }))
            }));
        Scaffold::new("Search")
            .title_view(self.field.clone())
            .when(several, |page| page.below_bar(chips))
            .body(body)
    }
}

#[cfg(test)]
mod tests {
    use super::shared_query;

    #[test]
    fn what_another_app_shares_becomes_a_search() {
        assert_eq!(shared_query("  Dune (2021) "), "Dune (2021)");
        assert_eq!(
            shared_query("https://www.imdb.com/title/tt1160419/?ref=x"),
            "imdb:tt1160419"
        );
        assert_eq!(
            shared_query("https://www.themoviedb.org/movie/438631-dune"),
            "tmdb:438631"
        );
        assert_eq!(shared_query("Dune https://example.org/x"), "Dune");
        assert_eq!(
            shared_query("https://example.org/film/the-thing"),
            "the thing"
        );
        assert_eq!(shared_query(""), "");
    }
}
