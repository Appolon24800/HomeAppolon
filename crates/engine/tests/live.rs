//! The engine against the real servers. It only reads, and reports counts and kinds of errors.
//!
//! `ARR_TEST=~/Projects/HomeAppolon/local.arr-test.properties cargo test -p engine --test live -- --ignored --nocapture`
#![allow(clippy::unwrap_used)]

mod common;

use std::time::{Duration, Instant};

use api::Arr;
use common::*;
use futures::executor::block_on;
use model::*;

fn servers() -> Vec<(AppType, String, String)> {
    let path = std::env::var("ARR_TEST").expect("ARR_TEST names the properties file");
    let text = std::fs::read_to_string(path).expect("the properties file is readable");
    let find = |name: String| {
        let mut lines = text.lines();
        let line = lines.find_map(|line| line.trim().strip_prefix(&name)?.strip_prefix('='));
        line.map(|value| value.trim().replace("\\:", ":"))
    };
    let of = |app: AppType| {
        let slug = app.slug();
        Some((
            app,
            find(format!("{slug}.url"))?,
            find(format!("{slug}.apikey"))?,
        ))
    };
    AppType::ALL.into_iter().filter_map(of).collect()
}

/// The kind of an error, because its text may name an address.
fn kind(error: &Error) -> String {
    let text = format!("{error:?}");
    text.split([' ', '(', '{'])
        .next()
        .unwrap_or_default()
        .to_owned()
}

#[test]
#[ignore = "reads the real servers"]
fn the_engine_reads_every_server() {
    let setup = Setup::with(Phone::new(), |options| {
        options.wait = Duration::from_secs(30);
        options.pause = Duration::from_millis(400);
        options.dashboard_url = engine::Options::default().dashboard_url;
    });
    let engine = &setup.engine;
    let mut events = engine.events();
    let mut bad = 0;
    let mut say = |good: bool, line: String| {
        bad += usize::from(!good);
        println!("{} {line}", if good { "ok " } else { "BAD" });
    };
    let mut ids = Vec::new();
    for (app, url, key) in servers() {
        let mut draft = draft(app, &url);
        draft.api_key = Secret::Set(key);
        let probed = block_on(engine.probe(draft.clone()));
        say(
            probed.is_ok(),
            format!("{} probe {:?}", app.name(), probed.err().map(|e| kind(&e))),
        );
        ids.push((app, block_on(engine.save_server(draft)).unwrap().id));
    }
    assert_eq!(ids.len(), 5);

    let library = |app: AppType, id: &ServerId, policy| {
        let arr = Arr::new(id, app);
        let start = Instant::now();
        let client = &setup.client;
        let count =
            match app {
                AppType::Radarr => {
                    block_on(client.load(&api::radarr::movies(&arr), policy)).map(|l| l.value.len())
                }
                AppType::Sonarr => block_on(client.load(&api::sonarr::all_series(&arr), policy))
                    .map(|l| l.value.len()),
                AppType::Lidarr => block_on(client.load(&api::lidarr::artists(&arr), policy))
                    .map(|l| l.value.len()),
                AppType::Prowlarr => block_on(client.load(&arr.list::<api::Indexer>(), policy))
                    .map(|l| l.value.len()),
                AppType::Bazarr => {
                    block_on(client.load(&api::bazarr::movies(&arr), policy)).map(|l| l.value.len())
                }
            };
        (count, start.elapsed().as_millis())
    };
    for (app, id) in &ids {
        let (fresh, first) = library(*app, id, Policy::Refresh);
        let (stored, second) = library(*app, id, Policy::Stored);
        let good = fresh.is_ok() && fresh == stored;
        let count = fresh.map_err(|error| kind(&error));
        say(
            good,
            format!(
                "{} library {count:?}, {first} ms, stored {second} ms",
                app.name()
            ),
        );
    }

    let radarr = Arr::new(&ids[0].1, AppType::Radarr);
    let movies = block_on(
        setup
            .client
            .load(&api::radarr::movies(&radarr), Policy::Fresh),
    )
    .unwrap();
    let covers: Vec<_> = movies
        .value
        .iter()
        .filter_map(|movie| movie.images.first())
        .take(12)
        .collect();
    let loads = covers
        .iter()
        .map(|cover| engine.image(Some(&ids[0].1), &cover.url));
    let loaded = block_on(futures::future::join_all(loads));
    let good = loaded.iter().filter(|image| image.is_ok()).count();
    say(
        good == covers.len(),
        format!("Radarr covers {good} of {}", covers.len()),
    );
    for (app, id) in &ids[1..] {
        let arr = Arr::new(id, *app);
        let url = match app {
            AppType::Sonarr => block_on(
                setup
                    .client
                    .load(&api::sonarr::all_series(&arr), Policy::Fresh),
            )
            .ok()
            .and_then(|all| Some(all.value.first()?.images.first()?.url.clone())),
            AppType::Lidarr => block_on(
                setup
                    .client
                    .load(&api::lidarr::artists(&arr), Policy::Fresh),
            )
            .ok()
            .and_then(|all| {
                all.value
                    .iter()
                    .find_map(|a| Some(a.images.first()?.url.clone()))
            }),
            AppType::Bazarr => {
                block_on(setup.client.load(&api::bazarr::movies(&arr), Policy::Fresh))
                    .ok()
                    .and_then(|all| Some(all.value.first()?.poster.clone()))
            }
            _ => continue,
        };
        let image = block_on(engine.image(Some(id), &url.unwrap_or_default()));
        say(
            image.is_ok(),
            format!("{} cover {:?}", app.name(), image.err().map(|e| kind(&e))),
        );
    }

    // Bazarr stays out: its live connection starts with a POST, and this test only reads.
    let watched: Vec<_> = ids
        .iter()
        .filter(|(app, _)| *app != AppType::Bazarr)
        .collect();
    engine.watch(watched.iter().map(|(_, id)| id.clone()).collect());
    let mut live = Vec::new();
    let mut changes = 0;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(12)
        && (live.len() < watched.len() || start.elapsed() < Duration::from_secs(4))
    {
        while let Ok(event) = events.try_recv() {
            match event {
                Event::Live {
                    server,
                    connected: true,
                } if !live.contains(&server) => live.push(server),
                Event::Changed { .. } => changes += 1,
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    for (app, id) in watched {
        say(live.contains(id), format!("{} live connection", app.name()));
    }
    println!("    {changes} live changes");

    let checked = block_on(engine.background_check());
    let second = block_on(engine.background_check());
    say(
        checked.is_ok() && second.is_ok(),
        "background check, twice".into(),
    );
    until("the home screen", || {
        !setup.phone.glances.lock().unwrap().is_empty()
    });
    std::thread::sleep(Duration::from_millis(300));
    let glance = setup.phone.glances.lock().unwrap().last().cloned().unwrap();
    println!(
        "    {} notices, {} upcoming, {} downloads, {} problems",
        setup.phone.notices().len(),
        glance.upcoming.len(),
        glance.downloads.len(),
        glance.problems
    );

    let dashboard = block_on(engine.refresh_dashboard());
    let count = dashboard.map(|shown| {
        shown
            .groups
            .iter()
            .map(|group| group.services.len())
            .sum::<usize>()
    });
    say(
        count.is_ok(),
        format!(
            "dashboard {:?} services",
            count.map_err(|error| kind(&error))
        ),
    );
    let logos: Vec<String> = engine
        .dashboard()
        .iter()
        .flat_map(|d| d.groups.clone())
        .flat_map(|group| group.services)
        .filter_map(|service| service.logo)
        .collect();
    let icons = block_on(futures::future::join_all(
        logos.iter().map(|url| engine.image(None, url)),
    ));
    let good = icons.iter().filter(|icon| icon.is_ok()).count();
    say(
        good == logos.len(),
        format!("dashboard icons {good} of {}", logos.len()),
    );
    // This folder holds real keys behind a stand-in for the Keystore.
    let phone = setup.stop();
    std::fs::remove_dir_all(&phone.folder).unwrap();
    assert_eq!(bad, 0);
}
