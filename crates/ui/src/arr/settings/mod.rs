//! The settings of the four Servarr apps. Prowlarr has the last part and its own connections.

mod config;
mod lists;
mod quality;
mod system;

use api::Arr;
use gpui::prelude::*;
use gpui::{App, Context, ScrollHandle, Subscription, Window, div, px};
use model::AppType;
use serde::{Deserialize, Serialize};

use crate::hub::{self, EventHub};
use crate::kit::{Icon, IconButton, Row, Scaffold, col, form, group_header};
use crate::providers::{self, Choose, Open, Providers, Shown};
use crate::shell::{self, PageHandle};

/// A kind of provider.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Which {
    Indexers,
    Clients,
    Lists,
    Connections,
    Metadata,
    Applications,
    Proxies,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Page {
    MediaManagement,
    Naming,
    RootFolders,
    /// Lidarr keeps defaults with each root folder. 0 is a new one.
    RootFolder(i64),
    Sizes,
    QualityProfiles,
    /// 0 is a new one, here and below.
    QualityProfile(i64),
    MetadataProfiles,
    MetadataProfile(i64),
    CustomFormats,
    CustomFormat(i64),
    DelayProfiles,
    DelayProfile(i64),
    ReleaseProfiles,
    ReleaseProfile(i64),
    /// How Prowlarr's indexers are used by its applications.
    SyncProfiles,
    SyncProfile(i64),
    Languages,
    Providers(Which),
    Provider(Which, Open),
    IndexerOptions,
    ClientOptions,
    ListOptions,
    /// How Lidarr writes tags, and in Radarr whose certifications count.
    MetadataOptions,
    Mappings,
    Mapping(i64),
    Exclusions,
    General,
    Tags,
    AutoTagging,
    AutoTag(i64),
    Status,
    Tasks,
    Logs,
    LogFile {
        name: String,
        update: bool,
    },
    Backups,
    Updates,
}

/// Opens a settings page.
pub(super) fn open(arr: &Arr, page: Page, cx: &mut App) {
    super::open_page(arr, super::Page::Setting(page), cx);
}

type Entry = (&'static str, Icon, Page);

fn sections(app: AppType) -> Vec<(&'static str, Vec<Entry>)> {
    let lidarr = app == AppType::Lidarr;
    let mut system = vec![
        ("General", Icon::Settings, Page::General),
        ("Tags", Icon::Bookmark, Page::Tags),
        ("Status", Icon::Info, Page::Status),
        ("Tasks", Icon::TaskAlt, Page::Tasks),
        ("Logs", Icon::Description, Page::Logs),
        ("Backups", Icon::CloudUpload, Page::Backups),
        ("Updates", Icon::SystemUpdateAlt, Page::Updates),
    ];
    if app == AppType::Prowlarr {
        let connections = vec![
            (
                "Applications",
                Icon::Dns,
                Page::Providers(Which::Applications),
            ),
            ("Sync profiles", Icon::Tune, Page::SyncProfiles),
            (
                "Indexer proxies",
                Icon::VpnLock,
                Page::Providers(Which::Proxies),
            ),
            (
                "Download clients",
                Icon::Download,
                Page::Providers(Which::Clients),
            ),
            (
                "Connections",
                Icon::Notifications,
                Page::Providers(Which::Connections),
            ),
        ];
        return vec![("Connections", connections), ("System", system)];
    }
    system.insert(2, ("Auto tagging", Icon::AutoAwesome, Page::AutoTagging));
    let mut quality = vec![
        ("Quality profiles", Icon::Tune, Page::QualityProfiles),
        ("Quality sizes", Icon::Storage, Page::Sizes),
    ];
    if lidarr {
        quality.push(("Metadata profiles", Icon::Album, Page::MetadataProfiles));
    }
    quality.extend([
        ("Custom formats", Icon::Category, Page::CustomFormats),
        ("Delay profiles", Icon::Schedule, Page::DelayProfiles),
        ("Release profiles", Icon::FilterList, Page::ReleaseProfiles),
        ("Languages", Icon::Language, Page::Languages),
    ]);
    let mut connections = vec![
        ("Indexers", Icon::RssFeed, Page::Providers(Which::Indexers)),
        (
            "Download clients",
            Icon::Download,
            Page::Providers(Which::Clients),
        ),
        ("Remote path mappings", Icon::Folder, Page::Mappings),
        (
            "Import lists",
            Icon::ViewList,
            Page::Providers(Which::Lists),
        ),
        ("Exclusions", Icon::Block, Page::Exclusions),
        (
            "Connections",
            Icon::Notifications,
            Page::Providers(Which::Connections),
        ),
        (
            "Metadata",
            Icon::Description,
            Page::Providers(Which::Metadata),
        ),
    ];
    if app != AppType::Sonarr {
        connections.push((
            if lidarr {
                "Tags in files"
            } else {
                "Certifications"
            },
            Icon::Label,
            Page::MetadataOptions,
        ));
    }
    vec![
        (
            "Library",
            vec![
                (
                    "Media management",
                    Icon::VideoLibrary,
                    Page::MediaManagement,
                ),
                ("Naming", Icon::DriveFileRenameOutline, Page::Naming),
                ("Root folders", Icon::FolderOpen, Page::RootFolders),
            ],
        ),
        ("Quality", quality),
        ("Connections", connections),
        ("System", system),
    ]
}

/// The page behind the gear of the row of servers.
pub struct Settings {
    arr: Arr,
    scroll: ScrollHandle,
    _watch: Subscription,
}

impl Settings {
    pub fn new(arr: Arr, cx: &mut Context<Self>) -> Self {
        Self {
            arr,
            scroll: ScrollHandle::new(),
            _watch: cx.observe(&EventHub::entity(cx), |_, _, cx| cx.notify()),
        }
    }
}

impl shell::Page for Settings {}

impl Render for Settings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = hub::server(&self.arr.id, cx).map(|server| server.name);
        let edited = self.arr.id.clone();
        let rows = sections(self.arr.app).into_iter().map(|(title, entries)| {
            col()
                .child(group_header(title, cx))
                .children(entries.into_iter().map(|(label, icon, page)| {
                    let arr = self.arr.clone();
                    Row::new(label, label)
                        .icon(icon, cx)
                        .trailing(div().p(px(12.)).child(Icon::ChevronRight.view(cx)))
                        .on_click(move |_, _, cx| open(&arr, page.clone(), cx))
                }))
                .into_any_element()
        });
        Scaffold::new("Settings")
            .subtitle(name.unwrap_or_default())
            .action(
                IconButton::new("server", Icon::Edit, "Edit the server").on_click(
                    move |_, _, cx| {
                        shell::open(
                            crate::route::Route::ServerEdit {
                                id: Some(edited.clone()),
                                app: None,
                                url: String::new(),
                            },
                            cx,
                        );
                    },
                ),
            )
            .body(form("settings", &self.scroll, rows))
    }
}

fn provider<T: Shown>(arr: Arr, which: Which, open: Open, cx: &mut App) -> PageHandle {
    match open {
        Open::Choose => {
            let to = arr.clone();
            PageHandle::new(
                move |cx| {
                    Choose::<T>::new(
                        arr,
                        move |open, cx| self::open(&to, Page::Provider(which, open), cx),
                        cx,
                    )
                },
                cx,
            )
        }
        other => PageHandle::new(move |cx| providers::editor::<T>(arr, other, cx), cx),
    }
}

fn provider_list<T: Shown>(arr: Arr, which: Which, cx: &mut App) -> PageHandle {
    let (to, buttons) = (arr.clone(), arr.clone());
    PageHandle::new(
        move |cx| {
            Providers::<T>::new(
                arr,
                move |open, cx| self::open(&to, Page::Provider(which, open), cx),
                cx,
            )
            .actions(move |_| {
                let options = match which {
                    Which::Applications => {
                        let arr = buttons.clone();
                        return vec![
                            IconButton::new("sync", Icon::Sync, "Sync now")
                                .on_click(move |_, _, cx| {
                                    crate::action::Action::new(api::prowlarr::sync_applications(
                                        &arr,
                                    ))
                                    .done("Sync started")
                                    .run(cx);
                                })
                                .into_any_element(),
                        ];
                    }
                    _ if buttons.app == AppType::Prowlarr => return Vec::new(),
                    Which::Indexers => Page::IndexerOptions,
                    Which::Clients => Page::ClientOptions,
                    Which::Lists => Page::ListOptions,
                    _ => return Vec::new(),
                };
                let mut actions = Vec::new();
                if which == Which::Lists {
                    let arr = buttons.clone();
                    actions.push(
                        IconButton::new("sync", Icon::Sync, "Sync now")
                            .on_click(move |_, _, cx| {
                                crate::action::Action::new(arr.sync_import_lists())
                                    .done("Sync started")
                                    .run(cx);
                            })
                            .into_any_element(),
                    );
                }
                let arr = buttons.clone();
                actions.push(
                    IconButton::new("options", Icon::Tune, "Options")
                        .on_click(move |_, _, cx| self::open(&arr, options.clone(), cx))
                        .into_any_element(),
                );
                actions
            })
        },
        cx,
    )
}

pub(super) fn build(arr: Arr, page: Page, cx: &mut App) -> PageHandle {
    use api::{
        Application, DownloadClient, ImportList, Indexer, IndexerProxy, Metadata, Notification,
    };
    match page {
        Page::MediaManagement => PageHandle::new(|cx| config::media_management(arr, cx), cx),
        Page::Naming => PageHandle::new(|cx| config::naming(arr, cx), cx),
        Page::IndexerOptions => PageHandle::new(|cx| config::indexers(arr, cx), cx),
        Page::ClientOptions => PageHandle::new(|cx| config::clients(arr, cx), cx),
        Page::ListOptions => PageHandle::new(|cx| config::lists(arr, cx), cx),
        Page::MetadataOptions => PageHandle::new(|cx| config::metadata(arr, cx), cx),
        Page::General => PageHandle::new(|cx| config::general(arr, cx), cx),
        Page::RootFolders => PageHandle::new(|cx| lists::RootFolders::new(arr, cx), cx),
        Page::RootFolder(id) => PageHandle::new(|cx| lists::root_folder(arr, id, cx), cx),
        Page::Mappings => PageHandle::new(|cx| lists::mappings(arr, cx), cx),
        Page::Mapping(id) => PageHandle::new(|cx| lists::mapping(arr, id, cx), cx),
        Page::Exclusions => PageHandle::new(|cx| lists::Exclusions::new(arr, cx), cx),
        Page::Tags => PageHandle::new(|cx| lists::Tags::new(arr, cx), cx),
        Page::Languages => PageHandle::new(|cx| lists::Languages::new(arr, cx), cx),
        Page::Sizes => PageHandle::new(|cx| quality::Sizes::new(arr, cx), cx),
        Page::QualityProfiles => PageHandle::new(|cx| quality::profiles(arr, cx), cx),
        Page::QualityProfile(id) => PageHandle::new(|cx| quality::profile(arr, id, cx), cx),
        Page::MetadataProfiles => PageHandle::new(|cx| quality::metadata_profiles(arr, cx), cx),
        Page::MetadataProfile(id) => {
            PageHandle::new(|cx| quality::metadata_profile(arr, id, cx), cx)
        }
        Page::CustomFormats => PageHandle::new(|cx| quality::formats(arr, cx), cx),
        Page::CustomFormat(id) => PageHandle::new(|cx| quality::format(arr, id, cx), cx),
        Page::AutoTagging => PageHandle::new(|cx| quality::auto_tags(arr, cx), cx),
        Page::AutoTag(id) => PageHandle::new(|cx| quality::auto_tag(arr, id, cx), cx),
        Page::DelayProfiles => PageHandle::new(|cx| quality::DelayProfiles::new(arr, cx), cx),
        Page::DelayProfile(id) => PageHandle::new(|cx| quality::delay_profile(arr, id, cx), cx),
        Page::ReleaseProfiles => PageHandle::new(|cx| quality::release_profiles(arr, cx), cx),
        Page::ReleaseProfile(id) => PageHandle::new(|cx| quality::release_profile(arr, id, cx), cx),
        Page::SyncProfiles => PageHandle::new(|cx| quality::sync_profiles(arr, cx), cx),
        Page::SyncProfile(id) => PageHandle::new(|cx| quality::sync_profile(arr, id, cx), cx),
        Page::Status => PageHandle::new(|cx| system::Status::new(arr, cx), cx),
        Page::Tasks => PageHandle::new(|cx| system::Tasks::new(arr, cx), cx),
        Page::Logs => PageHandle::new(|cx| system::Logs::new(arr, cx), cx),
        Page::LogFile { name, update } => {
            PageHandle::new(|cx| system::LogText::new(arr, name, update, cx), cx)
        }
        Page::Backups => PageHandle::new(|cx| system::Backups::new(arr, cx), cx),
        Page::Updates => PageHandle::new(|cx| system::Updates::new(arr, cx), cx),
        Page::Providers(which) => match which {
            Which::Indexers => provider_list::<Indexer>(arr, which, cx),
            Which::Clients => provider_list::<DownloadClient>(arr, which, cx),
            Which::Lists => provider_list::<ImportList>(arr, which, cx),
            Which::Connections => provider_list::<Notification>(arr, which, cx),
            Which::Metadata => provider_list::<Metadata>(arr, which, cx),
            Which::Applications => provider_list::<Application>(arr, which, cx),
            Which::Proxies => provider_list::<IndexerProxy>(arr, which, cx),
        },
        Page::Provider(which, open) => match which {
            Which::Indexers => provider::<Indexer>(arr, which, open, cx),
            Which::Clients => provider::<DownloadClient>(arr, which, open, cx),
            Which::Lists => provider::<ImportList>(arr, which, open, cx),
            Which::Connections => provider::<Notification>(arr, which, open, cx),
            Which::Metadata => provider::<Metadata>(arr, which, open, cx),
            Which::Applications => provider::<Application>(arr, which, open, cx),
            Which::Proxies => provider::<IndexerProxy>(arr, which, open, cx),
        },
    }
}
