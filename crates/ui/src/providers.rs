//! Indexers, download clients, import lists, connections, metadata, and what Prowlarr has of the
//! same kind. The server describes the form of each, so one list and one editor serve them all.

use std::rc::Rc;

use api::{
    Application, Arr, DownloadClient, DownloadProtocol, ImportList, Indexer, IndexerPrivacy,
    IndexerProxy, Metadata, Notification, Provider, ProviderField, SyncLevel,
};
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, SharedString, Subscription, Window, div, px};
use model::AppType;
use serde_json::Value;

use crate::action::{self, Action};
use crate::arr::item::{Refs, availability, monitor};
use crate::form::{Kind, Spec, names, schema};
use crate::format;
use crate::kit::{
    FieldEvent, Icon, IconButton, Keyboard, Row, Scaffold, Section, SectionList, Sections, Switch,
    TextField, empty, pull, skeleton_rows, stale_line,
};
use crate::load::{self, Remote};
use crate::record::{Record, RecordPage, json_of, plain, typed};
use crate::shell::Page;

/// What the list and the editor need to know about a kind of provider.
pub trait Shown: Provider + Clone + Send + Sync + 'static {
    /// "Indexers"
    const TITLE: &'static str;
    /// "indexer"
    const ONE: &'static str;
    const ICON: Icon;

    fn fields(&self) -> &[ProviderField];
    fn implementation(&self) -> &str;
    fn implementation_name(&self) -> &str;
    fn presets(&self) -> &[Self];
    fn protocol(&self) -> Option<&DownloadProtocol> {
        None
    }
    /// What a row says below the name.
    fn summary(&self) -> String;
    /// Whether it is on, when that is one switch.
    fn enabled(&self) -> Option<bool> {
        None
    }
    fn set_enabled(&mut self, _: bool) {}
    /// What the list of those to add says below the name.
    fn offered(&self) -> String {
        String::new()
    }
    /// The lines that are not in the schema, before and after it.
    fn specs(value: &Value, app: AppType, refs: &Refs, cx: &App) -> (Vec<Spec>, Vec<Spec>);
}

macro_rules! provider_fields {
    () => {
        fn fields(&self) -> &[ProviderField] {
            &self.fields
        }
        fn implementation(&self) -> &str {
            &self.implementation
        }
        fn implementation_name(&self) -> &str {
            &self.implementation_name
        }
        fn presets(&self) -> &[Self] {
            &self.presets
        }
    };
}

fn has(value: &Value, name: &str) -> bool {
    value.get(name).is_some_and(|value| !value.is_null())
}

fn on(value: &Value, name: &str) -> bool {
    value.get(name).and_then(Value::as_bool).unwrap_or(false)
}

fn name() -> Spec {
    Spec::new("/name", "Name", Kind::Text(Keyboard::Text))
}

impl Shown for Indexer {
    const TITLE: &'static str = "Indexers";
    const ONE: &'static str = "indexer";
    const ICON: Icon = Icon::RssFeed;
    provider_fields!();

    fn protocol(&self) -> Option<&DownloadProtocol> {
        Some(&self.protocol)
    }

    fn summary(&self) -> String {
        let mut uses = Vec::new();
        for (on, name) in [
            (self.enable_rss, "RSS"),
            (self.enable_automatic_search, "Automatic"),
            (self.enable_interactive_search, "By hand"),
        ] {
            if on {
                uses.push(name);
            }
        }
        format::joined([
            self.implementation_name.clone(),
            crate::form::words(self.protocol.as_str()),
            match uses.is_empty() {
                true => "Off".to_owned(),
                false => uses.join(", "),
            },
        ])
    }

    fn offered(&self) -> String {
        let access = match self.privacy {
            IndexerPrivacy::Private => "Private",
            IndexerPrivacy::SemiPrivate => "Semi-private",
            _ if self.definition_name.is_empty() => "",
            _ => "Public",
        };
        format::joined([access.to_owned(), self.description.clone()])
    }

    fn specs(value: &Value, app: AppType, refs: &Refs, cx: &App) -> (Vec<Spec>, Vec<Spec>) {
        if app == AppType::Prowlarr {
            return prowlarr_indexer(value, refs, cx);
        }
        let mut first = vec![name()];
        if on(value, "supportsRss") {
            first.push(Spec::toggle("/enableRss", "RSS"));
        }
        if on(value, "supportsSearch") {
            first.push(Spec::toggle("/enableAutomaticSearch", "Automatic search"));
            first.push(Spec::toggle("/enableInteractiveSearch", "Search by hand"));
        }
        (
            first,
            vec![
                Spec::number("/priority", "Priority")
                    .help("1 is asked first, 50 last")
                    .advanced(),
                Spec::number("/downloadClientId", "Download client")
                    .help("Its number. 0 takes any.")
                    .advanced(),
                Spec::tags("/tags"),
            ],
        )
    }
}

fn prowlarr_indexer(value: &Value, refs: &Refs, cx: &App) -> (Vec<Spec>, Vec<Spec>) {
    let mut first = vec![name(), Spec::toggle("/enable", "Enabled")];
    if on(value, "supportsRedirect") {
        first.push(
            Spec::toggle("/redirect", "Redirect")
                .help("The applications download from the indexer itself, not through Prowlarr"),
        );
    }
    first.push(Spec::choice(
        "/appProfileId",
        "Sync profile",
        refs.sync_choices(cx),
    ));
    let protocol = value["protocol"].as_str().unwrap_or_default();
    (
        first,
        vec![
            Spec::number("/priority", "Priority")
                .help("1 is asked first, 50 last")
                .advanced(),
            Spec::choice(
                "/downloadClientId",
                "Download client",
                refs.client_choices(protocol, cx),
            )
            .advanced(),
            Spec::tags("/tags"),
        ],
    )
}

impl Shown for DownloadClient {
    const TITLE: &'static str = "Download clients";
    const ONE: &'static str = "download client";
    const ICON: Icon = Icon::Download;
    provider_fields!();

    fn protocol(&self) -> Option<&DownloadProtocol> {
        Some(&self.protocol)
    }
    fn summary(&self) -> String {
        format::joined([
            self.implementation_name.clone(),
            crate::form::words(self.protocol.as_str()),
            format!("Priority {}", self.priority),
        ])
    }
    fn enabled(&self) -> Option<bool> {
        Some(self.enable)
    }
    fn set_enabled(&mut self, on: bool) {
        self.enable = on;
    }

    fn specs(value: &Value, _: AppType, _: &Refs, _: &App) -> (Vec<Spec>, Vec<Spec>) {
        let mut last = vec![Spec::number("/priority", "Priority").advanced()];
        if has(value, "removeCompletedDownloads") {
            last.push(Spec::toggle(
                "/removeCompletedDownloads",
                "Remove completed downloads",
            ));
            last.push(Spec::toggle(
                "/removeFailedDownloads",
                "Remove failed downloads",
            ));
        }
        last.push(Spec::tags("/tags"));
        (vec![name(), Spec::toggle("/enable", "Enabled")], last)
    }
}

impl Shown for ImportList {
    const TITLE: &'static str = "Import lists";
    const ONE: &'static str = "import list";
    const ICON: Icon = Icon::ViewList;
    provider_fields!();

    fn summary(&self) -> String {
        format::joined([
            self.implementation_name.clone(),
            self.root_folder_path.clone(),
            match self.enabled || self.enable_automatic_add {
                true => match self.enable_auto || self.enable_automatic_add {
                    true => "Adds by itself".to_owned(),
                    false => "On".to_owned(),
                },
                false => "Off".to_owned(),
            },
        ])
    }

    fn specs(_: &Value, app: AppType, refs: &Refs, cx: &App) -> (Vec<Spec>, Vec<Spec>) {
        let mut last = Vec::new();
        let first = match app {
            AppType::Radarr => vec![
                name(),
                Spec::toggle("/enabled", "Enabled"),
                Spec::toggle("/enableAuto", "Add movies by itself"),
                Spec::choice("/monitor", "Monitor", monitor(app)),
                Spec::toggle("/searchOnAdd", "Search right away"),
                Spec::choice(
                    "/minimumAvailability",
                    "Minimum availability",
                    availability(),
                ),
            ],
            AppType::Lidarr => vec![
                name(),
                Spec::toggle("/enableAutomaticAdd", "Add by itself"),
                Spec::choice(
                    "/shouldMonitor",
                    "Monitor",
                    names(&[
                        api::Monitor::EntireArtist,
                        api::Monitor::SpecificAlbum,
                        api::Monitor::None,
                    ]),
                ),
                Spec::toggle("/shouldSearch", "Search right away"),
            ],
            _ => vec![
                name(),
                Spec::toggle("/enableAutomaticAdd", "Add by itself"),
                Spec::choice("/shouldMonitor", "Monitor", monitor(app)),
                Spec::toggle("/searchForMissingEpisodes", "Search right away"),
                Spec::choice("/seriesType", "Series type", names(api::SeriesType::ALL)),
                Spec::toggle("/seasonFolder", "Season folders"),
            ],
        };
        last.push(Spec::choice(
            "/rootFolderPath",
            "Root folder",
            refs.root_choices(cx),
        ));
        last.push(Spec::choice(
            "/qualityProfileId",
            "Quality profile",
            refs.profile_choices(cx),
        ));
        if app == AppType::Lidarr {
            last.push(Spec::choice(
                "/metadataProfileId",
                "Metadata profile",
                refs.metadata_choices(cx),
            ));
        }
        last.push(Spec::tags("/tags"));
        (first, last)
    }
}

/// The events of a connection, from what the record says it supports.
fn events(value: &Value) -> Vec<Spec> {
    let label = |name: &str| -> Option<&'static str> {
        Some(match name {
            "onGrab" => "Release grabbed",
            "onDownload" => "File imported",
            "onUpgrade" => "File upgraded",
            "onImportComplete" => "Import complete",
            "onReleaseImport" => "Album imported",
            "onRename" => "Files renamed",
            "onMovieAdded" => "Movie added",
            "onSeriesAdd" => "Series added",
            "onArtistAdd" => "Artist added",
            "onMovieDelete" => "Movie deleted",
            "onSeriesDelete" => "Series deleted",
            "onArtistDelete" => "Artist deleted",
            "onAlbumDelete" => "Album deleted",
            "onMovieFileDelete" | "onEpisodeFileDelete" => "File deleted",
            "onMovieFileDeleteForUpgrade" | "onEpisodeFileDeleteForUpgrade" => {
                "File deleted for an upgrade"
            }
            "onHealthIssue" => "Health issue",
            "onHealthRestored" => "Health restored",
            "onApplicationUpdate" => "Application updated",
            "onManualInteractionRequired" => "Needs the user",
            "onDownloadFailure" => "Download failed",
            "onImportFailure" => "Import failed",
            "onTrackRetag" => "Tags written",
            _ => return None,
        })
    };
    let mut found: Vec<Spec> = value
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(key, supported)| {
            let event = key.strip_prefix("supportsOn")?;
            if supported != true {
                return None;
            }
            let name = format!("on{event}");
            Some(Spec::toggle(format!("/{name}"), label(&name)?))
        })
        .collect();
    if on(value, "supportsOnHealthIssue") {
        found.push(
            Spec::toggle("/includeHealthWarnings", "Warnings count as health issues")
                .when("/onHealthIssue", true),
        );
    }
    found
}

impl Shown for Notification {
    const TITLE: &'static str = "Connections";
    const ONE: &'static str = "connection";
    const ICON: Icon = Icon::Notifications;
    provider_fields!();

    fn summary(&self) -> String {
        let value = serde_json::to_value(self).unwrap_or_default();
        let count = value
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(key, value)| key.starts_with("on") && **value == true)
            .count();
        format::joined([
            self.implementation_name.clone(),
            format::count(count, "event", "events"),
        ])
    }

    fn specs(value: &Value, _: AppType, _: &Refs, _: &App) -> (Vec<Spec>, Vec<Spec>) {
        let mut first = vec![name(), Spec::header("Events")];
        first.extend(events(value));
        first.push(Spec::header("Settings"));
        (first, vec![Spec::tags("/tags")])
    }
}

impl Shown for Metadata {
    const TITLE: &'static str = "Metadata";
    const ONE: &'static str = "metadata";
    const ICON: Icon = Icon::Description;
    provider_fields!();

    fn summary(&self) -> String {
        self.implementation_name.clone()
    }
    fn enabled(&self) -> Option<bool> {
        Some(self.enable)
    }
    fn set_enabled(&mut self, on: bool) {
        self.enable = on;
    }
    fn specs(_: &Value, _: AppType, _: &Refs, _: &App) -> (Vec<Spec>, Vec<Spec>) {
        (vec![Spec::toggle("/enable", "Enabled")], Vec::new())
    }
}

impl Shown for Application {
    const TITLE: &'static str = "Applications";
    const ONE: &'static str = "application";
    const ICON: Icon = Icon::Dns;
    provider_fields!();

    fn summary(&self) -> String {
        format::joined([
            self.implementation_name.clone(),
            crate::form::words(self.sync_level.as_str()),
        ])
    }
    fn specs(_: &Value, _: AppType, _: &Refs, _: &App) -> (Vec<Spec>, Vec<Spec>) {
        (
            vec![
                name(),
                Spec::choice("/syncLevel", "Sync", names(SyncLevel::ALL)),
            ],
            vec![Spec::tags("/tags")],
        )
    }
}

impl Shown for IndexerProxy {
    const TITLE: &'static str = "Indexer proxies";
    const ONE: &'static str = "proxy";
    const ICON: Icon = Icon::VpnLock;
    provider_fields!();

    fn summary(&self) -> String {
        self.implementation_name.clone()
    }
    fn specs(_: &Value, _: AppType, _: &Refs, _: &App) -> (Vec<Spec>, Vec<Spec>) {
        (vec![name()], vec![Spec::tags("/tags")])
    }
}

/// Where a list leads: the editor of one that exists, or of a new one of an implementation and,
/// when it is not empty, one of its presets.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Open {
    Existing(i64),
    New {
        implementation: String,
        preset: String,
    },
    /// The implementations to choose from.
    Choose,
}

type Go = Rc<dyn Fn(Open, &mut App)>;

/// The configured providers of a kind.
pub struct Providers<T: Shown> {
    arr: Arr,
    all: Entity<Remote<Vec<T>>>,
    go: Go,
    actions: Rc<dyn Fn(&mut App) -> Vec<AnyElement>>,
    list: Sections,
    _watch: Subscription,
}

impl<T: Shown> Providers<T> {
    pub fn new(arr: Arr, go: impl Fn(Open, &mut App) + 'static, cx: &mut Context<Self>) -> Self {
        let all = Remote::map(
            arr.list::<T>(),
            |list| {
                let mut all = list.items;
                all.sort_by_key(|item| format::folded(item.label()));
                all
            },
            cx,
        );
        let watch = cx.observe(&all, |this: &mut Self, all, cx| {
            let count = all.read(cx).value().map_or(0, |all| all.len());
            this.list.set(vec![Section::new("", count)]);
            cx.notify();
        });
        Self {
            arr,
            all,
            go: Rc::new(go),
            actions: Rc::new(|_| Vec::new()),
            list: Sections::default(),
            _watch: watch,
        }
    }

    /// More buttons for the top bar.
    pub fn actions(mut self, actions: impl Fn(&mut App) -> Vec<AnyElement> + 'static) -> Self {
        self.actions = Rc::new(actions);
        self
    }

    fn test_all(&mut self, cx: &mut Context<Self>) {
        let all = self.all.clone();
        Action::new(self.arr.test_all::<T>())
            .key(T::TITLE)
            .then(move |answer, cx| {
                let failed: Vec<_> = answer
                    .flatten()
                    .into_iter()
                    .flatten()
                    .filter(|result| !result.is_valid)
                    .collect();
                if failed.is_empty() {
                    return crate::shell::toast("All of them work", cx);
                }
                let known = all.read(cx).value().cloned().unwrap_or_default();
                let lines: Vec<_> = failed
                    .iter()
                    .map(|result| {
                        let name = known
                            .iter()
                            .find(|item| item.id() == result.id)
                            .map(|item| item.label().to_owned())
                            .unwrap_or_default();
                        let why: Vec<_> = result
                            .validation_failures
                            .iter()
                            .map(|failure| failure.error_message.clone())
                            .collect();
                        format!("{name}: {}", why.join(". "))
                    })
                    .collect();
                let text = SharedString::from(lines.join("\n\n"));
                crate::shell::dialog(
                    move |_, cx| {
                        crate::shell::dialog_frame(
                            "These do not work",
                            div().child(crate::kit::said("text", text.clone())),
                            [crate::kit::Button::text("ok", "Close")
                                .on_click(|_, _, cx| crate::shell::close(cx))],
                            cx,
                        )
                    },
                    cx,
                );
            })
            .run(cx);
    }
}

impl<T: Shown> Page for Providers<T> {}

impl<T: Shown> Render for Providers<T> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let remote = self.all.clone();
        let (list, arr, go) = (&self.list, self.arr.clone(), self.go.clone());
        let body = load::view(
            &remote,
            window,
            cx,
            |cx| skeleton_rows(None, cx).into_any_element(),
            |all, _, cx| {
                if all.is_empty() {
                    return empty(T::ICON, format!("No {}s", T::ONE), cx).into_any_element();
                }
                SectionList::new(list, move |_, row, _, _| {
                    let Some(item) = all.get(row) else {
                        return div().into_any_element();
                    };
                    let (go, id) = (go.clone(), item.id());
                    let line_of = Row::new(("provider", id as usize), item.label().to_owned())
                        .line(item.summary())
                        .on_click(move |_, _, cx| go(Open::Existing(id), cx));
                    match item.enabled() {
                        Some(on) => {
                            let (arr, item) = (arr.clone(), item.clone());
                            line_of.trailing(
                                Switch::new("enabled", on, format!("Use {}", item.label()))
                                    .on_change(move |on: &bool, _, cx| {
                                        let mut item = item.clone();
                                        item.set_enabled(*on);
                                        // Switching one on must not fail over its own test.
                                        Action::new(arr.save(&item, true)).run(cx);
                                    }),
                            )
                        }
                        None => line_of,
                    }
                    .into_any_element()
                })
                .into_any_element()
            },
        );
        let any = remote.read(cx).value().is_some_and(|all| !all.is_empty());
        let testing = action::running(T::TITLE, cx);
        let refreshing = remote.read(cx).refreshing();
        let stale = remote.read(cx).stale();
        let add = self.go.clone();
        let actions = (self.actions.clone())(cx);
        // Metadata has one entry for each kind, which the server makes itself.
        let can_add = T::TITLE != "Metadata";
        Scaffold::new(T::TITLE)
            .actions(actions)
            .actions((any && can_add).then(|| {
                IconButton::new("test", Icon::Science, "Test all")
                    .disabled(testing)
                    .on_click(cx.listener(|this, _, _, cx| this.test_all(cx)))
                    .into_any_element()
            }))
            .actions(can_add.then(|| {
                IconButton::new("add", Icon::Add, format!("Add {}", T::ONE))
                    .on_click(move |_, _, cx| add(Open::Choose, cx))
                    .into_any_element()
            }))
            .body(
                crate::kit::col()
                    .size_full()
                    .children(stale.map(|text| stale_line(text, cx).flex_none()))
                    .child(div().flex_1().min_h_0().child(pull::refreshable(
                        "providers",
                        refreshing,
                        self.list.at_top(),
                        move |_, cx| load::refresh(&remote, cx),
                        body,
                    ))),
            )
    }
}

/// One line of the page that offers the implementations.
#[derive(Clone)]
struct Offer {
    name: String,
    detail: String,
    implementation: String,
    preset: String,
    group: String,
    haystack: String,
}

/// The implementations a new provider can be.
pub struct Choose<T: Shown> {
    offers: Entity<Remote<Vec<Offer>>>,
    go: Go,
    field: Entity<TextField>,
    rows: Rc<Vec<Offer>>,
    sections: Rc<Vec<Section>>,
    list: Sections,
    _watch: Vec<Subscription>,
    _kind: std::marker::PhantomData<T>,
}

fn offers<T: Shown>(all: Vec<T>) -> Vec<Offer> {
    let mut offers = Vec::new();
    for item in &all {
        let group = item
            .protocol()
            .map(|protocol| crate::form::words(protocol.as_str()))
            .unwrap_or_default();
        let name = item.implementation_name().to_owned();
        let mut offer = |name: String, detail: String, preset: String| {
            offers.push(Offer {
                haystack: format::folded(&format!("{name} {detail}")),
                name,
                detail,
                implementation: item.implementation().to_owned(),
                preset,
                group: group.clone(),
            });
        };
        // Prowlarr offers each definition as one of its own, all of one implementation.
        match item.label() {
            "" => offer(name.clone(), item.offered(), String::new()),
            own => offer(own.to_owned(), item.offered(), own.to_owned()),
        }
        for preset in item.presets() {
            offer(
                preset.label().to_owned(),
                name.clone(),
                preset.label().to_owned(),
            );
        }
    }
    offers.sort_by(|a, b| {
        (&a.group, format::folded(&a.name)).cmp(&(&b.group, format::folded(&b.name)))
    });
    offers
}

impl<T: Shown> Choose<T> {
    pub fn new(arr: Arr, go: impl Fn(Open, &mut App) + 'static, cx: &mut Context<Self>) -> Self {
        let offers = Remote::map(arr.schemas::<T>(), |list| offers(list.items), cx);
        let field = cx.new(|cx| {
            TextField::new("", cx)
                .placeholder(format!("Add {}", T::ONE))
                .keyboard(Keyboard::Search)
                .bare()
        });
        let watch = vec![
            cx.observe(&offers, |this: &mut Self, _, cx| this.arrange(cx)),
            cx.subscribe(&field, |this: &mut Self, _, event, cx| {
                if *event == FieldEvent::Changed {
                    this.list.scroll_to_top();
                    this.arrange(cx);
                }
            }),
        ];
        Self {
            offers,
            go: Rc::new(go),
            field,
            rows: Rc::default(),
            sections: Rc::default(),
            list: Sections::default(),
            _watch: watch,
            _kind: std::marker::PhantomData,
        }
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let query = format::folded(self.field.read(cx).text());
        let all = self.offers.read(cx).value().cloned().unwrap_or_default();
        let rows: Vec<_> = all
            .iter()
            .filter(|offer| {
                query
                    .split_whitespace()
                    .all(|word| offer.haystack.contains(word))
            })
            .cloned()
            .collect();
        let mut sections: Vec<Section> = Vec::new();
        for offer in &rows {
            match sections.last_mut() {
                Some(last) if last.title == offer.group => last.rows += 1,
                _ => sections.push(Section::new(offer.group.clone(), 1)),
            }
        }
        self.rows = Rc::new(rows);
        self.sections = Rc::new(sections.clone());
        self.list.set(sections);
        cx.notify();
    }
}

impl<T: Shown> Page for Choose<T> {}

impl<T: Shown> Render for Choose<T> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (rows, sections, go, list) = (
            self.rows.clone(),
            self.sections.clone(),
            self.go.clone(),
            &self.list,
        );
        let body = load::view(
            &self.offers.clone(),
            window,
            cx,
            |cx| skeleton_rows(None, cx).into_any_element(),
            |_, _, cx| {
                if rows.is_empty() {
                    return empty(Icon::Search, "No match", cx).into_any_element();
                }
                SectionList::new(list, move |section, row, _, cx| {
                    let place = crate::arr::place(&sections, section, row);
                    let Some(offer) = rows.get(place) else {
                        return div().into_any_element();
                    };
                    let (go, chosen) = (go.clone(), offer.clone());
                    Row::new(("offer", place), offer.name.clone())
                        .line(offer.detail.clone())
                        .trailing(div().p(px(12.)).child(Icon::ChevronRight.view(cx)))
                        .on_click(move |_, _, cx| {
                            go(
                                Open::New {
                                    implementation: chosen.implementation.clone(),
                                    preset: chosen.preset.clone(),
                                },
                                cx,
                            );
                        })
                        .into_any_element()
                })
                .into_any_element()
            },
        );
        Scaffold::new("Add")
            .title_view(self.field.clone())
            .body(body)
    }
}

/// The editor of a provider.
pub fn editor<T: Shown>(arr: Arr, open: Open, cx: &mut Context<RecordPage>) -> RecordPage {
    let refs = cx.new(|cx| Refs::new(&arr, cx));
    let new = matches!(open, Open::New { .. });
    let remote = match &open {
        Open::Existing(id) => json_of(arr.one::<T>(*id), cx),
        Open::New {
            implementation,
            preset,
        } => {
            let (implementation, preset) = (implementation.clone(), preset.clone());
            Remote::map(
                arr.schemas::<T>(),
                move |list| {
                    let of_kind = |item: &&T| item.implementation() == implementation;
                    let named = list
                        .items
                        .iter()
                        .filter(of_kind)
                        .flat_map(|item| std::iter::once(item).chain(item.presets()))
                        .find(|item| !preset.is_empty() && item.label() == preset);
                    match named.or_else(|| list.items.iter().find(of_kind)) {
                        Some(chosen) => fresh(chosen),
                        None => Value::Null,
                    }
                },
                cx,
            )
        }
        Open::Choose => json_of(arr.one::<T>(0), cx),
    };
    let (app, lines) = (arr.app, refs.clone());
    let (saved, tested, deleted, asked) = (arr.clone(), arr.clone(), arr.clone(), arr.clone());
    let record = Record::new(
        match new {
            true => format!("Add {}", T::ONE),
            false => format!("Edit {}", T::ONE),
        },
        remote,
        move |value, cx| {
            let fields: Vec<ProviderField> = typed(&value["fields"]).unwrap_or_default();
            let (mut specs, last) = T::specs(value, app, lines.read(cx), cx);
            if let Some(message) = value["message"]["message"].as_str() {
                specs.insert(0, Spec::new("", "", Kind::Note).help(message.to_owned()));
            }
            specs.extend(schema(&fields, ""));
            specs.extend(last);
            specs
        },
        move |value, force| {
            let item: T = typed(value)?;
            Some(plain(match new {
                true => saved.add(&item, force),
                false => saved.save(&item, force),
            }))
        },
    )
    .asks(move |value, action| Some(asked.action(&typed::<T>(&value)?, action)))
    .watch(&refs)
    .forces();
    let record = match T::TITLE {
        "Metadata" => record,
        _ => record
            .test(move |value, force| Some(plain(tested.test(&typed::<T>(value)?, force))))
            .delete(format!("Delete this {}?", T::ONE), move |value| {
                Some(plain(deleted.delete(&typed::<T>(value)?)))
            }),
    };
    RecordPage::new(
        arr,
        match new {
            true => record.is_new(),
            false => record,
        },
        cx,
    )
}

/// A schema as the start of a new provider: named, and on.
fn fresh<T: Shown>(schema: &T) -> Value {
    let mut value = serde_json::to_value(schema).unwrap_or_default();
    let Some(object) = value.as_object_mut() else {
        return value;
    };
    object.remove("presets");
    object.insert("id".into(), 0.into());
    let named = object
        .get("name")
        .and_then(Value::as_str)
        .is_some_and(|name| !name.is_empty());
    if !named {
        let name = schema.implementation_name().to_owned();
        object.insert("name".into(), name.into());
    }
    for (name, needs) in [
        ("enable", None),
        ("enabled", None),
        ("enableRss", Some("supportsRss")),
        ("enableAutomaticSearch", Some("supportsSearch")),
        ("enableInteractiveSearch", Some("supportsSearch")),
    ] {
        let able = needs.is_none_or(|needs| object.get(needs) == Some(&Value::Bool(true)));
        if object.contains_key(name) && able {
            object.insert(name.into(), true.into());
        }
    }
    // Prowlarr asks the first address of a site when none is chosen, so the form shows that one.
    let address = object
        .get("indexerUrls")
        .and_then(|urls| urls.get(0))
        .filter(|url| url.as_str().is_some_and(|url| !url.is_empty()))
        .cloned();
    let fields = object.get_mut("fields").and_then(Value::as_array_mut);
    if let (Some(address), Some(fields)) = (address, fields) {
        for field in fields {
            if field["name"] == "baseUrl" && field["value"].as_str().is_none_or(str::is_empty) {
                field["value"] = address.clone();
            }
        }
    }
    // Prowlarr takes no indexer without a sync profile, and makes the first one itself.
    if object.get("appProfileId") == Some(&0.into()) {
        object.insert("appProfileId".into(), 1.into());
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_new_provider_starts_on_and_named() {
        let schema: Indexer = typed(&json!({
            "implementation": "Newznab", "implementationName": "Newznab", "name": "",
            "supportsRss": true, "supportsSearch": true, "enableRss": false,
            "enableAutomaticSearch": false, "enableInteractiveSearch": false,
            "fields": [{ "order": 0, "name": "baseUrl", "label": "URL", "type": "textbox" }]
        }))
        .unwrap_or_default();
        let value = fresh(&schema);
        assert_eq!(value["name"], "Newznab");
        assert_eq!(value["enableRss"], true);
        assert_eq!(value["fields"][0]["name"], "baseUrl");
        assert!(value["fields"][0]["value"].is_null());

        let schema: Indexer = typed(&json!({
            "implementation": "Cardigann", "name": "Site", "enable": false, "appProfileId": 0,
            "indexerUrls": ["https://one.example/", "https://two.example/"],
            "fields": [{ "order": 0, "name": "baseUrl", "type": "select" }]
        }))
        .unwrap_or_default();
        let value = fresh(&schema);
        assert_eq!(value["fields"][0]["value"], "https://one.example/");
        assert_eq!(
            (&value["enable"], &value["appProfileId"]),
            (&true.into(), &1.into())
        );
    }

    #[test]
    fn each_definition_of_prowlarr_is_offered_by_its_name() {
        let all: Vec<Indexer> = typed(&json!([
            { "implementation": "Cardigann", "implementationName": "Cardigann", "name": "One",
              "definitionName": "one", "privacy": "private", "protocol": "torrent" },
            { "implementation": "Cardigann", "implementationName": "Cardigann", "name": "Two",
              "definitionName": "two", "privacy": "public", "protocol": "torrent" },
            { "implementation": "Newznab", "implementationName": "Newznab", "name": "",
              "protocol": "usenet", "presets": [{ "name": "Preset", "implementation": "Newznab" }] }
        ]))
        .unwrap_or_default();
        let offers: Vec<_> = offers(all)
            .into_iter()
            .map(|offer| (offer.name, offer.detail, offer.preset))
            .collect();
        let line = |name: &str, detail: &str, preset: &str| {
            (name.to_owned(), detail.to_owned(), preset.to_owned())
        };
        assert_eq!(
            offers,
            [
                line("One", "Private", "One"),
                line("Two", "Public", "Two"),
                line("Newznab", "", ""),
                line("Preset", "Newznab", "Preset"),
            ]
        );
    }

    #[test]
    fn a_connection_offers_only_the_events_it_supports() {
        let value = json!({ "supportsOnGrab": true, "supportsOnRename": false,
            "supportsOnHealthIssue": true, "supportsOnSomethingNew": true });
        let at: Vec<_> = events(&value).into_iter().map(|spec| spec.at).collect();
        assert_eq!(at, ["/onGrab", "/onHealthIssue", "/includeHealthWarnings"]);
    }
}
