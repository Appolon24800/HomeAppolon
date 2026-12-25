//! The dashboard, accounts and the background check.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use futures::executor::block_on;
use model::*;
use serde_json::{Value, json};

const CONFIG: &str = "
title: Home
message: { url: /message, refreshInterval: 5000 }
services:
  - name: Media
    items:
      - { name: Radarr, subtitle: Films, url: 'https://x.dev/radarr' }
";

#[test]
fn the_dashboard_survives_an_outage() {
    let up = Arc::new(AtomicBool::new(true));
    let served = up.clone();
    let fake = Fake::new(move |asked| match asked.path.as_str() {
        _ if !served.load(Ordering::SeqCst) => answer(502, ""),
        "/assets/config.yml" => ok(CONFIG),
        "/message" => ok("{\"title\":\"Hello\",\"value\":\"World\"}"),
        _ => answer(404, ""),
    });
    let place = format!("{}/assets/config.yml", fake.url());
    let phone = Phone::new();
    let start = |phone| Setup::with(phone, |options| options.dashboard_url = place.clone());
    let setup = start(phone);
    assert_eq!(setup.engine.dashboard(), None);
    let shown = block_on(setup.engine.refresh_dashboard()).unwrap();
    assert_eq!((shown.title.as_str(), shown.offline), ("Home", false));
    // The banner is asked for only while someone looks.
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!((setup.engine.banner(), fake.count()), (None, 1));
    setup.engine.set_visible(true);
    until("the banner", || setup.engine.banner().is_some());
    assert_eq!(
        setup.engine.banner().unwrap().title.as_deref(),
        Some("Hello")
    );
    let id = &shown.groups[0].services[0].id;
    block_on(setup.engine.toggle_favorite(id)).unwrap();
    assert_eq!(&setup.engine.favorites()[..], std::slice::from_ref(id));
    up.store(false, Ordering::SeqCst);
    assert!(block_on(setup.engine.refresh_dashboard()).unwrap().offline);
    let setup = start(setup.stop());
    assert_eq!(setup.engine.dashboard().unwrap().groups.len(), 1);
    assert_eq!(setup.engine.favorites().len(), 1);
    block_on(setup.engine.toggle_favorite(id)).unwrap();
    assert!(setup.engine.favorites().is_empty());
}

fn user(name: &str) -> String {
    json!({ "id": name, "username": name, "displayName": name, "isAdmin": false }).to_string()
}

/// A Pocket ID server where the code `42` signs `ann` in, and `ann` or `bob` have sessions.
fn pocket(approved: Arc<AtomicUsize>) -> Fake {
    Fake::new(move |asked| {
        let cookie = asked.header("cookie").unwrap_or_default();
        match (asked.method.as_str(), asked.path.as_str()) {
            ("POST", "/api/one-time-access-email") => {
                answer(204, "").header("set-cookie", "device_token=d1; Path=/; HttpOnly")
            }
            ("POST", "/api/one-time-access-token/42") if cookie == "device_token=d1" => {
                ok(user("ann")).header("set-cookie", "access_token=ann1; Path=/; HttpOnly")
            }
            ("POST", "/api/one-time-access-token/43") => ok(user("ann")),
            ("POST", "/api/device-login/requests") => ok(json!({
                "id": "r/1", "userCode": "AB-CD", "verificationUri": "http://x/d",
                "verificationURIComplete": "http://x/d?code=AB-CD", "interval": 1,
            })
            .to_string())
            .header("set-cookie", "device_login_token=t1; Path=/"),
            ("POST", "/api/device-login/requests/r%2F1/exchange") => {
                assert_eq!(cookie, "device_login_token=t1");
                match approved.fetch_add(1, Ordering::SeqCst) {
                    0 => answer(202, ""),
                    _ => ok(user("bob")).header("set-cookie", "access_token=bob1; Path=/"),
                }
            }
            ("GET", "/api/users/me") if cookie.contains("access_token=ann") => ok(user("ann")),
            ("GET", "/api/users/me") if cookie.contains("access_token=bob1") => ok(user("bob")),
            ("GET", "/api/users/me") => answer(401, ""),
            _ => answer(400, "{\"error\":\"Token is invalid or expired\"}"),
        }
    })
}

#[test]
fn signing_in_and_changing_accounts() {
    let fake = pocket(Arc::default());
    let place = fake.url();
    let start = |phone| Setup::with(phone, |options| options.pocket_id_url = place.clone());
    let setup = start(Phone::new());
    let phone = setup.phone.clone();
    let engine = &setup.engine;
    let mut events = engine.events();
    block_on(engine.send_login_code(" ann@x.dev ")).unwrap();
    let wrong = block_on(engine.login_with_code("41")).unwrap_err();
    assert_eq!(wrong.to_string(), "Token is invalid or expired");
    // An answer without a session is no sign-in.
    assert!(block_on(engine.login_with_code("43")).is_err());
    assert!(engine.accounts().is_empty());
    let ann = block_on(engine.login_with_code("42")).unwrap();
    assert!(ann.active && !ann.expired);
    let picture = format!("{place}/api/users/ann/profile-picture.png");
    assert_eq!(ann.picture, Some(picture));
    assert_eq!(*phone.cookies.lock().unwrap(), ["access_token=ann1"]);
    assert_eq!(events.try_recv(), Ok(Event::Account));

    let (login, approval) = block_on(engine.login_with_device()).unwrap();
    assert_eq!(
        (login.code.as_str(), login.url.as_str()),
        ("AB-CD", "http://x/d?code=AB-CD")
    );
    // The server renewed the first session meanwhile, and that is the one to keep.
    phone.cookies.lock().unwrap()[0] = "access_token=ann2".into();
    phone.cookies.lock().unwrap().push("other=1".into());
    let bob = block_on(approval).unwrap();
    assert!(bob.active);
    assert_eq!(*phone.cookies.lock().unwrap(), ["access_token=bob1"]);
    // The services' sessions of the first identity are gone.
    assert_eq!(phone.cleared.load(Ordering::SeqCst), 1);

    let setup = start(setup.stop());
    let engine = &setup.engine;
    let names: Vec<(String, bool)> = engine
        .accounts()
        .into_iter()
        .map(|a| (a.id, a.active))
        .collect();
    assert_eq!(names, [("ann".into(), false), ("bob".into(), true)]);
    block_on(engine.switch_account(Some("ann"))).unwrap();
    assert_eq!(*phone.cookies.lock().unwrap(), ["access_token=ann2"]);
    block_on(engine.switch_account(None)).unwrap();
    assert!(phone.cookies.lock().unwrap().is_empty());
    assert!(engine.accounts().iter().all(|account| !account.active));
    block_on(engine.remove_account("bob")).unwrap();
    assert_eq!(engine.accounts().len(), 1);
    *phone.cookies.lock().unwrap() = vec!["theme=1".into()];
    assert_eq!(block_on(engine.login_from_web()), Err(Error::Unauthorized));
    *phone.cookies.lock().unwrap() = vec!["access_token=bob1".into()];
    assert_eq!(block_on(engine.login_from_web()).unwrap().id, "bob");
}

#[test]
fn a_passkey_signs_in_for_the_address_of_the_server() {
    use base64::Engine as _;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let site = Arc::new(std::sync::Mutex::new("127.0.0.1"));
    let id = site.clone();
    let fake = Fake::new(move |asked| match asked.path.as_str() {
        "/api/webauthn/login/start" => ok(json!({
            "challenge": "c-1_", "rpId": *id.lock().unwrap(), "userVerification": "preferred",
        })
        .to_string())
        .header("set-cookie", "session=s1; Path=/; HttpOnly"),
        "/api/webauthn/login/finish" if asked.header("cookie") == Some("session=s1") => {
            ok(user("ann")).header("set-cookie", "access_token=ann1; Path=/; HttpOnly")
        }
        _ => answer(401, "{\"error\":\"no\"}"),
    });
    let place = fake.url();
    let setup = Setup::with(Phone::new(), |options| {
        options.pocket_id_url = format!("{place}/")
    });
    let (engine, phone) = (&setup.engine, &setup.phone);
    let answers = |answer| *phone.passkey.lock().unwrap() = answer;
    // Nobody can answer, so the browser has to.
    assert_eq!(block_on(engine.login_with_passkey()), Ok(None));
    answers(Some(PasskeyAnswer::Cancelled));
    assert_eq!(block_on(engine.login_with_passkey()), Err(Error::Cancelled));
    answers(Some(PasskeyAnswer::Signed("{\"id\":1}".into())));
    assert!(block_on(engine.login_with_passkey()).is_err());
    assert_eq!(fake.count(), 3, "nothing incomplete is sent");
    let signed = json!({ "id": "k", "response": { "clientDataJSON": "e30", "signature": "x" } });
    answers(Some(PasskeyAnswer::Signed(signed.to_string())));
    let ann = block_on(engine.login_with_passkey()).unwrap().unwrap();
    assert!(ann.active && ann.id == "ann");
    assert_eq!(*phone.cookies.lock().unwrap(), ["access_token=ann1"]);
    // What the passkey app signed is what the server reads.
    let request = phone.asked_passkey.lock().unwrap().take().unwrap();
    assert_eq!(request.origin, place);
    let sent: serde_json::Value = serde_json::from_slice(&fake.last().body).unwrap();
    assert_eq!(sent["response"]["signature"], "x");
    let data = sent["response"]["clientDataJSON"].as_str().unwrap();
    let data = URL_SAFE_NO_PAD.decode(data).unwrap();
    let digest = ring::digest::digest(&ring::digest::SHA256, &data);
    assert_eq!(digest.as_ref(), request.client_data_hash);
    let expected = format!(
        "{{\"type\":\"webauthn.get\",\"challenge\":\"c-1_\",\"origin\":\"{place}\",\"crossOrigin\":false}}"
    );
    assert_eq!(String::from_utf8(data).unwrap(), expected);
    // A server may only ask for its own passkeys.
    *site.lock().unwrap() = "bank.example";
    assert!(block_on(engine.login_with_passkey()).is_err());
    assert!(phone.asked_passkey.lock().unwrap().is_none());
}

#[test]
fn an_ended_session_is_marked() {
    let ended = Arc::new(AtomicBool::new(false));
    let now = ended.clone();
    let fake = Fake::new(move |asked| match asked.path.as_str() {
        "/api/users/me" if now.load(Ordering::SeqCst) => answer(401, ""),
        "/api/users/me" => ok(user("ann")),
        _ => answer(404, ""),
    });
    let place = fake.url();
    let phone = Phone::new();
    *phone.cookies.lock().unwrap() = vec!["access_token=a".into()];
    let setup = Setup::with(phone, |options| options.pocket_id_url = place);
    block_on(setup.engine.login_from_web()).unwrap();
    block_on(setup.engine.switch_account(None)).unwrap();
    ended.store(true, Ordering::SeqCst);
    let error = block_on(setup.engine.switch_account(Some("ann"))).unwrap_err();
    assert_eq!(
        error.to_string(),
        "This session has expired. Sign in again."
    );
    let account = &setup.engine.accounts()[0];
    assert!(account.expired && !account.active);
}

/// A Radarr whose history, queue, health and disks a test changes.
#[derive(Clone, Default)]
struct World(Arc<Mutex<Vec<(&'static str, Value)>>>);

impl World {
    fn set(&self, path: &'static str, value: Value) {
        let mut all = self.0.lock().unwrap();
        all.retain(|(known, _)| *known != path);
        all.push((path, value));
    }

    fn serve(&self) -> Fake {
        let world = self.0.clone();
        Fake::new(move |asked| {
            let path = asked.path.split('?').next().unwrap();
            let world = world.lock().unwrap();
            let found = world.iter().find(|(known, _)| path.ends_with(known));
            found.map_or(answer(500, ""), |(_, value)| ok(value.to_string()))
        })
    }

    fn quiet(self) -> Self {
        self.set("/health", json!([]));
        self.set("/queue", json!({ "records": [] }));
        self.set("/queue/status", json!({ "errors": false }));
        self.set(
            "/history",
            json!({ "records": [event(1, "grabbed", "Old", "d0")] }),
        );
        self.set(
            "/diskspace",
            json!([{ "path": "/films", "freeSpace": 50, "totalSpace": 100 }]),
        );
        self.set("/calendar", json!([]));
        self
    }
}

fn event(id: i64, kind: &str, title: &str, download: &str) -> Value {
    json!({
        "id": id, "eventType": kind, "downloadId": download, "movie": { "title": title },
        "data": { "message": "no space" },
    })
}

#[test]
fn a_check_tells_what_is_new_once() {
    let world = World::default().quiet();
    let fake = world.serve();
    let setup = Setup::new();
    let id = setup.add(AppType::Radarr, &fake.url());
    let bodies = |setup: &Setup| {
        setup.phone.notices.lock().unwrap().clear();
        block_on(setup.engine.background_check()).unwrap();
        let mut all: Vec<String> = setup.phone.notices().into_iter().map(|n| n.body).collect();
        all.sort();
        all
    };
    // The first look knows nothing to compare with.
    assert!(bodies(&setup).is_empty());
    assert_eq!(
        *setup.phone.planned.lock().unwrap(),
        [Duration::from_secs(1800)]
    );
    world.set(
        "/history",
        json!({ "records": [
        event(9, "downloadFailed", "F", "d9"),
        event(8, "downloadFolderImported", "B", "d2"),
        event(7, "grabbed", "E", "d5"), event(6, "grabbed", "D", "d4"),
        event(5, "grabbed", "C", "d3"), event(4, "grabbed", "B", "d2"),
        event(3, "grabbed", "A", "d1"), event(2, "grabbed", "A", "d1"),
        event(1, "grabbed", "Old", "d0"),
    ] }),
    );
    world.set(
        "/health",
        json!([{ "source": "S", "type": "warning", "message": "Update me" }]),
    );
    world.set(
        "/diskspace",
        json!([{ "path": "/films", "freeSpace": 4, "totalSpace": 100 }]),
    );
    world.set("/queue/status", json!({ "errors": true }));
    let news = [
        "/films has 4% free.",
        "A download reports errors.",
        "A, B, C and 2 more sent to the download client.",
        "B finished importing.",
        "Download failed for F: no space",
        "Update me",
    ];
    assert_eq!(bodies(&setup), news);
    let notice = &setup.phone.notices()[0];
    assert_eq!(notice.link, format!("homelab://arr/server/{}", id.0));
    assert_eq!(notice.title, "Radarr");
    assert!(bodies(&setup).is_empty());
    // Not after a restart, and not when an issue flickers.
    let setup = setup.restart();
    assert!(bodies(&setup).is_empty());
    let issue = world
        .0
        .lock()
        .unwrap()
        .iter()
        .find(|(p, _)| *p == "/health")
        .unwrap()
        .1
        .clone();
    world.set("/health", json!([]));
    assert!(bodies(&setup).is_empty());
    world.set("/health", issue.clone());
    assert!(bodies(&setup).is_empty());
    // A day later the same issue is news again.
    world.set("/health", json!([]));
    assert!(bodies(&setup).is_empty());
    setup.clock.add(Duration::from_secs(25 * 3600));
    world.set("/health", issue);
    assert_eq!(bodies(&setup), ["Update me"]);
}

#[test]
fn switched_off_notices_do_not_pile_up() {
    let world = World::default().quiet();
    let fake = world.serve();
    let setup = Setup::new();
    let id = setup.add(AppType::Radarr, &fake.url());
    let check = || block_on(setup.engine.background_check()).unwrap();
    check();
    let off = NotificationChannels {
        grab: false,
        ..Default::default()
    };
    block_on(setup.engine.set_channels(&id, off)).unwrap();
    let later = |id: i64| {
        json!({ "records": [event(id, "grabbed", "A", "a"),
        event(id + 1, "downloadFailed", "A", "a")] })
    };
    world.set("/history", later(10));
    check();
    assert_eq!(setup.phone.notices().len(), 1);
    let mut settings = setup.engine.settings();
    settings.notifications = false;
    block_on(setup.engine.save_settings(settings.clone(), Secret::Keep)).unwrap();
    world.set("/history", later(20));
    check();
    settings.notifications = true;
    block_on(setup.engine.save_settings(settings, Secret::Keep)).unwrap();
    check();
    assert_eq!(setup.phone.notices().len(), 1);
}

#[test]
fn a_check_plans_the_next_one_whatever_happens() {
    let world = World::default().quiet();
    let fake = world.serve();
    let setup = Setup::new();
    let id = setup.add(AppType::Radarr, &fake.url());
    let next = || {
        block_on(setup.engine.background_check()).ok();
        setup
            .phone
            .planned
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .as_secs()
            / 60
    };
    assert_eq!((next(), next(), next()), (30, 60, 120));
    let item = json!({ "title": "x", "size": 100.0, "sizeleft": 25.0, "timeleft": "00:10:00",
        "movie": { "title": "Dune" }, "trackedDownloadState": "downloading" });
    world.set("/queue", json!({ "records": [item] }));
    let soon = api::iso(setup_time() + 3 * 3600);
    world.set(
        "/calendar",
        json!([{ "title": "Tron", "digitalRelease": soon }]),
    );
    assert_eq!(next(), 15);
    until("the home screen", || {
        let glances = setup.phone.glances.lock().unwrap();
        glances
            .last()
            .is_some_and(|glance| !glance.downloads.is_empty())
    });
    let glance = setup.phone.glances.lock().unwrap().last().cloned().unwrap();
    let row = &glance.downloads[0];
    assert_eq!((row.title.as_str(), row.progress), ("Dune", Some(75)));
    assert_eq!(glance.upcoming[0].title, "Tron");
    assert_eq!(
        glance.upcoming[0].link,
        format!("homelab://arr/server/{}", id.0)
    );
    // Nothing answers any more.
    drop(fake);
    assert_eq!(next(), 30);
    let glance = setup.phone.glances.lock().unwrap().last().cloned().unwrap();
    assert_eq!(glance.downloads.len(), 1, "a failed look keeps the rows");
}

fn setup_time() -> i64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.unwrap().as_secs() as i64
}

#[test]
fn a_check_of_bazarr_and_prowlarr() {
    let missing = Arc::new(AtomicUsize::new(12));
    let now = missing.clone();
    let fake = Fake::new(move |asked| {
        let paused = now.load(Ordering::SeqCst) < 12;
        match asked.path.split('?').next().unwrap() {
            "/b/api/badges" => {
                ok(json!({ "episodes": now.load(Ordering::SeqCst), "movies": 1 }).to_string())
            }
            "/b/api/system/health" if paused => {
                ok("{\"data\":[{\"object\":\"Sonarr\",\"issue\":\"Down\"}]}")
            }
            "/b/api/system/health" => ok("{\"data\":[]}"),
            "/p/api/v1/health" => ok("[]"),
            "/p/api/v1/indexerstatus" if paused => ok(
                "[{\"indexerId\":3,\"disabledTill\":\"2999-01-01T00:00:00Z\",\"mostRecentFailure\":\"2026-01-01T00:00:00Z\"}]",
            ),
            "/p/api/v1/indexerstatus" => ok("[]"),
            "/p/api/v1/indexer" => ok("[{\"id\":3,\"name\":\"Nyaa\"}]"),
            _ => answer(404, ""),
        }
    });
    let setup = Setup::new();
    setup.add(AppType::Bazarr, &format!("{}/b", fake.url()));
    setup.add(AppType::Prowlarr, &format!("{}/p", fake.url()));
    block_on(setup.engine.background_check()).unwrap();
    assert!(setup.phone.notices().is_empty());
    missing.store(9, Ordering::SeqCst);
    block_on(setup.engine.background_check()).unwrap();
    let mut bodies: Vec<String> = setup.phone.notices().into_iter().map(|n| n.body).collect();
    bodies.sort();
    let wanted = [
        "Nyaa is unavailable after failures.",
        "Sonarr: Down",
        "Subtitles were found for 3 items.",
    ];
    assert_eq!(bodies, wanted);
}
