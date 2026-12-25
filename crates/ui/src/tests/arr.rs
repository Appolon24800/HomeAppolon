use gpui::TestAppContext;
use model::ServerId;

use super::shell::{open, start};
use crate::action::Action;
use crate::arr::settings::{Page as Setting, Which};
use crate::arr::{Page, Target, item};
use crate::demo::Options;
use crate::providers::Open;
use crate::route::Route;
use crate::{hub, prowlarr, shell};

fn page(server: &str, page: Page) -> Route {
    Route::Arr {
        server: ServerId(server.to_owned()),
        page,
    }
}

fn pages() -> Vec<Route> {
    let import = Page::Import {
        folder: "/downloads".to_owned(),
        download: String::new(),
        item: None,
        season: None,
    };
    let mut all = Vec::new();
    for server in ["radarr", "sonarr", "lidarr"] {
        all.extend(
            [
                Page::Library,
                Page::Item(1),
                Page::Add {
                    query: "the".to_owned(),
                },
                Page::Wanted,
                Page::Queue,
                Page::History,
                Page::Blocklist,
                Page::Calendar,
                Page::Settings,
                import.clone(),
                Page::Rename {
                    item: 1,
                    part: None,
                    tags: false,
                },
            ]
            .map(|it| page(server, it)),
        );
    }
    all.push(Route::Search {
        query: "the".to_owned(),
    });
    all.push(page("prowlarr", Page::Settings));
    let chosen = Open::New {
        implementation: "Cardigann".to_owned(),
        preset: "Nyaa".to_owned(),
    };
    for page in [
        prowlarr::Page::Search,
        prowlarr::Page::Indexers,
        prowlarr::Page::Indexer(Open::Choose),
        prowlarr::Page::Indexer(Open::Existing(3)),
        prowlarr::Page::Indexer(chosen),
        prowlarr::Page::Sync,
        prowlarr::Page::History,
        prowlarr::Page::Stats,
    ] {
        let server = ServerId("prowlarr".to_owned());
        all.push(Route::Prowlarr { server, page });
    }
    all.push(page("radarr", Page::Discover));
    all.push(page("radarr", Page::Collections));
    all.push(page("radarr", Page::Collection(1)));
    all.push(page(
        "lidarr",
        Page::Album {
            artist: 1,
            album: 101,
        },
    ));
    all.push(page(
        "radarr",
        Page::Releases {
            target: Target::Movie(1),
            title: "Dune".to_owned(),
        },
    ));
    for server in ["radarr", "sonarr", "lidarr", "prowlarr"] {
        all.extend(
            settings(server)
                .into_iter()
                .map(|it| page(server, Page::Setting(it))),
        );
    }
    all
}

fn settings(server: &str) -> Vec<Setting> {
    use Setting::*;
    let mut all = vec![
        General,
        Tags,
        Status,
        Tasks,
        Logs,
        LogFile {
            name: "radarr.txt".to_owned(),
            update: false,
        },
        Backups,
        Updates,
    ];
    let mut kinds = vec![
        (Which::Clients, "qBittorrent"),
        (Which::Connections, "Ntfy"),
    ];
    if server == "prowlarr" {
        all.extend([SyncProfiles, SyncProfile(0), SyncProfile(1)]);
        kinds.extend([
            (Which::Applications, "Radarr"),
            (Which::Proxies, "FlareSolverr"),
        ]);
    } else {
        all.extend([
            MediaManagement,
            Naming,
            RootFolders,
            RootFolder(0),
            Sizes,
            QualityProfiles,
            QualityProfile(0),
            QualityProfile(1),
            MetadataProfiles,
            MetadataProfile(0),
            MetadataProfile(1),
            CustomFormats,
            CustomFormat(0),
            CustomFormat(1),
            DelayProfiles,
            DelayProfile(0),
            DelayProfile(1),
            ReleaseProfiles,
            ReleaseProfile(0),
            ReleaseProfile(1),
            Languages,
            IndexerOptions,
            ClientOptions,
            ListOptions,
            MetadataOptions,
            Mappings,
            Mapping(0),
            Mapping(1),
            Exclusions,
            AutoTagging,
            AutoTag(0),
            AutoTag(1),
        ]);
        kinds.extend([
            (Which::Indexers, "Torznab"),
            (Which::Lists, "TMDbPopularImport"),
            (Which::Metadata, "XbmcMetadata"),
        ]);
    }
    for (which, implementation) in kinds {
        all.extend([
            Providers(which),
            Provider(which, Open::Choose),
            Provider(which, Open::Existing(1)),
            Provider(
                which,
                Open::New {
                    implementation: implementation.to_owned(),
                    preset: String::new(),
                },
            ),
        ]);
    }
    all
}

fn draw_all(options: Options, cx: &mut TestAppContext) {
    let demo = start(options, cx);
    for route in pages() {
        open(route.clone(), cx);
        let window = cx.windows()[0];
        window
            .update(cx, |_, window, cx| {
                window.draw(cx).clear(cx);
            })
            .ok();
        cx.run_until_parked();
        assert_eq!(cx.update(shell::routes).last(), Some(&route));
        cx.update(crate::back);
        cx.run_until_parked();
    }
    std::fs::remove_dir_all(model::Platform::files_dir(&demo)).ok();
}

#[gpui::test]
fn every_page_draws(cx: &mut TestAppContext) {
    draw_all(Options::default(), cx);
}

#[gpui::test]
fn every_page_draws_without_content(cx: &mut TestAppContext) {
    draw_all(
        Options {
            empty: true,
            ..Options::default()
        },
        cx,
    );
}

#[gpui::test]
fn every_page_draws_offline(cx: &mut TestAppContext) {
    draw_all(
        Options {
            offline: true,
            ..Options::default()
        },
        cx,
    );
}

#[gpui::test]
fn every_page_draws_with_nothing_stored(cx: &mut TestAppContext) {
    draw_all(
        Options {
            offline: true,
            nothing_stored: true,
            ..Options::default()
        },
        cx,
    );
}

#[gpui::test]
fn routes_survive_being_saved(_: &mut TestAppContext) {
    for route in pages() {
        let text = serde_json::to_string(&route).unwrap_or_default();
        assert_eq!(serde_json::from_str::<Route>(&text).ok(), Some(route));
    }
}

#[gpui::test]
fn an_item_is_marked_while_its_change_waits(cx: &mut TestAppContext) {
    let demo = start(Options::default(), cx);
    let server = ServerId("radarr".to_owned());
    let arr = api::Arr::new(&server, model::AppType::Radarr);
    let marked = |cx: &mut TestAppContext| {
        cx.update(|cx| hub::waiting(&ServerId("radarr".to_owned()), "movie", cx))
    };
    assert!(marked(cx).is_empty());
    demo.set(|options| options.offline = true);
    let edit = item::bulk_edit(&arr, &[3, 4], &serde_json::json!({ "monitored": false }));
    cx.update(|cx| edit.map(|edit| Action::new(edit).run(cx)));
    cx.run_until_parked();
    let mut ids: Vec<_> = marked(cx).into_iter().collect();
    ids.sort_unstable();
    assert_eq!(ids, [3, 4]);
    // Once it is sent the mark goes.
    demo.set_online(true);
    let sent = model::Backend::retry(&demo, None);
    cx.update(|cx| cx.spawn(async move |_| sent.await).detach());
    cx.run_until_parked();
    assert!(marked(cx).is_empty());
    std::fs::remove_dir_all(model::Platform::files_dir(&demo)).ok();
}

#[gpui::test]
fn a_link_with_a_key_asks_first(cx: &mut TestAppContext) {
    let demo = start(
        Options {
            no_servers: true,
            ..Options::default()
        },
        cx,
    );
    cx.update(|cx| {
        crate::open_link(
            "homelab://arr?app=radarr&url=http%3A%2F%2Fradarr.example.org&apikey=k",
            cx,
        );
    });
    cx.run_until_parked();
    assert!(model::Backend::servers(&demo).is_empty());
    // Back says no.
    assert!(cx.update(crate::back));
    cx.run_until_parked();
    assert!(model::Backend::servers(&demo).is_empty());
    std::fs::remove_dir_all(model::Platform::files_dir(&demo)).ok();
}

/// Run by hand: `cargo test --release -p ui -- --ignored --nocapture frames`.
#[gpui::test]
#[ignore = "measures time"]
fn frames_of_a_large_library(cx: &mut TestAppContext) {
    let demo = start(
        Options {
            items: 5000,
            ..Options::default()
        },
        cx,
    );
    open(page("radarr", Page::Library), cx);
    cx.run_until_parked();
    let mut screen = gpui::VisualTestContext::from_window(cx.windows()[0], cx);
    screen.simulate_resize(gpui::size(gpui::px(412.), gpui::px(915.)));
    let mut times = Vec::new();
    for _ in 0..600 {
        screen.simulate_event(gpui::ScrollEvent {
            position: gpui::point(gpui::px(200.), gpui::px(500.)),
            delta: gpui::ScrollDelta::Pixels(gpui::point(gpui::px(0.), gpui::px(-70.))),
            ..Default::default()
        });
        let start = std::time::Instant::now();
        screen.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        times.push(start.elapsed().as_micros());
    }
    let depth = screen.update(|_, cx| {
        let page = shell::top::<crate::arr::library::Library>(cx);
        page.map(|page| page.read(cx).depth())
    });
    assert!(
        depth > Some(gpui::px(30_000.)),
        "it scrolled only {depth:?}"
    );
    times.sort_unstable();
    println!(
        "frame: median {} us, 99 % {} us, worst {} us",
        times[300], times[594], times[599]
    );
    std::fs::remove_dir_all(model::Platform::files_dir(&demo)).ok();
}
