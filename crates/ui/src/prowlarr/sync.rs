//! Which indexers each application gets from Prowlarr, and why it does not get the others.

use std::collections::BTreeSet;

use api::{AppProfile, Application, Arr, Indexer, IndexerCategory, List, SyncLevel, prowlarr};
use gpui::prelude::*;
use gpui::{Context, Entity, Subscription, Window, div, px};

use crate::action::{self, Action};
use crate::form::words;
use crate::format;
use crate::kit::{
    Icon, IconButton, Row, Scaffold, Section, SectionList, Sections, col, empty, pull,
    skeleton_rows, stale_line,
};
use crate::load::{self, Remote};
use crate::shell;
use crate::theme::ActiveTheme as _;

const SYNC: &str = "sync-applications";

/// Why an application does not get an indexer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Refusal {
    Off,
    Tags,
    Categories,
}

fn ids(categories: &[IndexerCategory], into: &mut BTreeSet<i64>) {
    for category in categories {
        into.insert(category.id);
        ids(&category.sub_categories, into);
    }
}

/// Prowlarr's own rule for a sync: the indexer is on, shares a tag with an application that has
/// tags, and has one of the categories the application asks for.
fn refusal(application: &Application, indexer: &Indexer) -> Option<Refusal> {
    if !indexer.enable {
        return Some(Refusal::Off);
    }
    let shares = |tag| indexer.tags.contains(tag);
    if !application.tags.is_empty() && !application.tags.iter().any(shares) {
        return Some(Refusal::Tags);
    }
    let wanted: BTreeSet<i64> = application
        .fields
        .iter()
        .filter(|field| field.name.to_ascii_lowercase().ends_with("synccategories"))
        .filter_map(|field| field.value.as_array())
        .flatten()
        .filter_map(|id| id.as_i64())
        .collect();
    let mut has = BTreeSet::new();
    if let Some(capabilities) = &indexer.capabilities {
        ids(&capabilities.categories, &mut has);
    }
    let known = !wanted.is_empty() && !has.is_empty();
    (known && wanted.is_disjoint(&has)).then_some(Refusal::Categories)
}

#[derive(Clone)]
struct Line {
    name: String,
    detail: String,
    goes: bool,
}

pub(super) struct Sync {
    arr: Arr,
    applications: Entity<Remote<List<Application>>>,
    indexers: Entity<Remote<List<Indexer>>>,
    profiles: Entity<Remote<List<AppProfile>>>,
    lines: Vec<Vec<Line>>,
    list: Sections,
    _watch: [Subscription; 3],
}

impl Sync {
    pub fn new(arr: Arr, cx: &mut Context<Self>) -> Self {
        let applications = Remote::new(arr.list::<Application>(), cx);
        let indexers = Remote::new(arr.list::<Indexer>(), cx);
        let profiles = Remote::new(arr.list::<AppProfile>(), cx);
        let watch = [
            cx.observe(&applications, |this: &mut Self, _, cx| this.arrange(cx)),
            cx.observe(&indexers, |this: &mut Self, _, cx| this.arrange(cx)),
            cx.observe(&profiles, |this: &mut Self, _, cx| this.arrange(cx)),
        ];
        let mut this = Self {
            arr,
            applications,
            indexers,
            profiles,
            lines: Vec::new(),
            list: Sections::default(),
            _watch: watch,
        };
        this.arrange(cx);
        this
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let (applications, indexers, profiles) = (
            self.applications.read(cx).value().cloned(),
            self.indexers.read(cx).value().cloned(),
            self.profiles.read(cx).value().cloned(),
        );
        let (Some(applications), Some(indexers)) = (applications, indexers) else {
            return cx.notify();
        };
        let profile = |id: i64| {
            let all = profiles.as_ref()?;
            let found = all.iter().find(|profile| profile.id == id)?;
            Some(found.name.clone())
        };
        let mut sections = Vec::new();
        self.lines = applications
            .iter()
            .map(|application| {
                let mut lines: Vec<Line> = indexers
                    .iter()
                    .map(|indexer| {
                        let refusal = refusal(application, indexer);
                        Line {
                            name: indexer.name.clone(),
                            goes: refusal.is_none(),
                            detail: match refusal {
                                None => profile(indexer.app_profile_id).unwrap_or_default(),
                                Some(Refusal::Off) => "Off".to_owned(),
                                Some(Refusal::Tags) => "No tag in common".to_owned(),
                                Some(Refusal::Categories) => "No category in common".to_owned(),
                            },
                        }
                    })
                    .collect();
                lines.sort_by_cached_key(|line| (!line.goes, format::folded(&line.name)));
                if application.sync_level == SyncLevel::Disabled {
                    lines.clear();
                }
                let title = format::joined([
                    application.name.clone(),
                    words(application.sync_level.as_str()),
                ]);
                sections.push(Section::new(title, lines.len()));
                lines
            })
            .collect();
        self.list.set(sections);
        cx.notify();
    }
}

impl shell::Page for Sync {}

impl Render for Sync {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (applications, indexers) = (self.applications.clone(), self.indexers.clone());
        let list = &self.list;
        let lines = &self.lines;
        let rows = load::view(
            &indexers,
            window,
            cx,
            |cx| skeleton_rows(None, cx).into_any_element(),
            |_, _, _| {
                let lines = lines.clone();
                SectionList::new(list, move |section, row, _, cx| {
                    let Some(line) = lines.get(section).and_then(|lines| lines.get(row)) else {
                        return div().into_any_element();
                    };
                    let (icon, color) = match line.goes {
                        true => (Icon::Check, cx.scheme().primary),
                        false => (Icon::Close, cx.scheme().on_surface_variant),
                    };
                    Row::new(("sync", section * 10_000 + row), line.name.clone())
                        .line(line.detail.clone())
                        .trailing(div().p(px(12.)).child(icon.sized(px(24.), color)))
                        .into_any_element()
                })
                .into_any_element()
            },
        );
        let body = load::view(
            &applications,
            window,
            cx,
            |cx| skeleton_rows(None, cx).into_any_element(),
            |all, _, cx| match all.is_empty() {
                true => empty(Icon::Dns, "No applications", cx).into_any_element(),
                false => rows,
            },
        );
        let refreshing = applications.read(cx).refreshing() || indexers.read(cx).refreshing();
        let stale = applications.read(cx).stale();
        let arr = self.arr.clone();
        Scaffold::new("Applications")
            .action(
                IconButton::new("sync", Icon::Sync, "Sync now")
                    .disabled(action::running(SYNC, cx))
                    .on_click(move |_, _, cx| {
                        Action::new(prowlarr::sync_applications(&arr))
                            .key(SYNC)
                            .done("Sync started")
                            .run(cx);
                    }),
            )
            .body(
                col()
                    .size_full()
                    .children(stale.map(|text| stale_line(text, cx).flex_none()))
                    .child(div().flex_1().min_h_0().child(pull::refreshable(
                        "applications",
                        refreshing,
                        self.list.at_top(),
                        move |_, cx| {
                            load::refresh(&applications, cx);
                            load::refresh(&indexers, cx);
                        },
                        body,
                    ))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, from_value, json};

    fn application(tags: Value) -> Application {
        from_value(json!({ "name": "Sonarr", "tags": tags, "fields": [
            { "name": "syncCategories", "value": [5030, 5040] },
            { "name": "animeSyncCategories", "value": [5070] },
            { "name": "baseUrl", "value": "http://sonarr:8989" }
        ]}))
        .unwrap_or_default()
    }

    fn indexer(enable: bool, tags: Value, category: i64) -> Indexer {
        from_value(
            json!({ "enable": enable, "tags": tags, "capabilities": { "categories": [
                { "id": category / 1000 * 1000, "subCategories": [{ "id": category }] }
            ]}}),
        )
        .unwrap_or_default()
    }

    #[test]
    fn an_application_gets_what_shares_its_tags_and_categories() {
        let any = application(json!([]));
        assert_eq!(refusal(&any, &indexer(true, json!([]), 5040)), None);
        assert_eq!(refusal(&any, &indexer(true, json!([7]), 5070)), None);
        assert_eq!(
            refusal(&any, &indexer(true, json!([]), 2040)),
            Some(Refusal::Categories)
        );
        assert_eq!(
            refusal(&any, &indexer(false, json!([]), 5040)),
            Some(Refusal::Off)
        );
        let tagged = application(json!([1, 2]));
        assert_eq!(refusal(&tagged, &indexer(true, json!([2]), 5040)), None);
        assert_eq!(
            refusal(&tagged, &indexer(true, json!([3]), 5040)),
            Some(Refusal::Tags)
        );
    }
}
