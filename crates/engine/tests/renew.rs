//! A server that refuses the app: the session in front of it ended, or its key changed.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use common::*;
use futures::executor::block_on;
use futures::future::join_all;
use model::*;

const NEW_KEY: &str = "fedcba9876543210fedcba9876543210";
const SERIES: &str = "api/v3/series";

struct World {
    setup: Setup,
    sonarr: Fake,
    _pocket: Fake,
    id: ServerId,
    /// The key that Sonarr takes.
    key: Arc<Mutex<&'static str>>,
}

/// A Sonarr behind a sign-in that asks Pocket ID who the visitor is.
fn world() -> World {
    let pocket = Fake::new(|asked| {
        let signed_in = asked.header("cookie") == Some("access_token=ann");
        let user = "{\"id\":\"ann\",\"username\":\"ann\"}";
        match asked.path.as_str() {
            "/api/users/me" if signed_in => ok(user),
            "/api/webauthn/login/start" => ok("{\"challenge\":\"c\",\"rpId\":\"localhost\"}"),
            "/api/webauthn/login/finish" => {
                ok(user).header("set-cookie", "access_token=ann; Path=/")
            }
            "/authorize" => ok("<!doctype html><html></html>"),
            _ => answer(401, ""),
        }
    });
    // Another host than that of Sonarr.
    let place = pocket.url().replace("127.0.0.1", "localhost");
    let key = Arc::new(Mutex::new(KEY));
    let (wanted, authorize) = (key.clone(), format!("{place}/authorize"));
    let sonarr = Fake::new(move |asked| {
        let wanted = *wanted.lock().unwrap();
        let session = asked.header("cookie").unwrap_or_default().contains("SID=1");
        match asked.path.as_str() {
            "/oauth2/start" => answer(302, "").header("location", &authorize),
            _ if !session => answer(302, "").header("location", "/oauth2/start"),
            "/sonarr/initialize.json" => ok(format!("{{\"apiKey\":\"{wanted}\"}}")),
            "/sonarr/api/v3/mediacover/1/poster.jpg" => ok(b"\x89PNG".as_slice()),
            _ if asked.header("x-api-key") != Some(wanted) => answer(401, ""),
            "/sonarr/api/v3/system/status" => ok("{\"appName\":\"Sonarr\",\"version\":\"4\"}"),
            _ => ok("[1]"),
        }
    });
    let phone = Phone::new();
    *phone.page_key.lock().unwrap() = Some(KEY.into());
    *phone.page_session.lock().unwrap() = Some("SID=1".into());
    let setup = Setup::with(phone, |options| options.pocket_id_url = place);
    let id = setup.add(AppType::Sonarr, &format!("{}/sonarr", sonarr.url()));
    World {
        setup,
        sonarr,
        _pocket: pocket,
        id,
        key,
    }
}

impl World {
    fn cookies(&self, cookies: &[&str]) {
        let cookies = cookies.iter().map(|pair| (*pair).to_owned()).collect();
        *self.setup.phone.cookies.lock().unwrap() = cookies;
    }

    fn passkey(&self, answer: PasskeyAnswer) {
        *self.setup.phone.passkey.lock().unwrap() = Some(answer);
    }

    fn series(&self, policy: Policy) -> Result<String> {
        self.setup.get(&self.id, SERIES, policy).map(|got| got.0)
    }

    fn pages(&self) -> usize {
        self.setup.phone.pages.load(Ordering::SeqCst)
    }

    /// Whether the user was asked for a passkey since the last look.
    fn asked(&self) -> bool {
        self.setup
            .phone
            .asked_passkey
            .lock()
            .unwrap()
            .take()
            .is_some()
    }
}

fn signed() -> PasskeyAnswer {
    PasskeyAnswer::Signed("{\"id\":\"k\",\"response\":{}}".into())
}

#[test]
fn an_ended_session_is_opened_again() {
    let world = world();
    world.cookies(&["access_token=ann"]);
    let paths = [SERIES, "api/v3/tag", "api/v3/rootfolder"];
    let gets = paths.map(|path| {
        let get = Get::<()>::new(&world.id, path).raw;
        world.setup.engine.get(get, Policy::Fresh)
    });
    for got in block_on(join_all(gets)) {
        assert_eq!(&*got.unwrap().value, b"[1]");
    }
    assert_eq!(world.pages(), 1, "one page serves them all");
    assert!(!world.asked());
}

#[test]
fn a_refused_change_is_sent_after_the_sign_in() {
    let world = world();
    world.cookies(&["access_token=ann"]);
    let sent = world
        .setup
        .write(write(&world.id, Method::Post, "api/v3/command"));
    assert!(matches!(sent, Ok(Outcome::Done(_))));
    let posts = world.sonarr.all().into_iter();
    let posts = posts.filter(|asked| asked.method == "POST" && asked.header("cookie").is_some());
    let done = posts.filter(|asked| asked.header("cookie").unwrap().contains("SID=1"));
    assert_eq!(done.count(), 1);
}

#[test]
fn a_new_key_replaces_the_old_one() {
    let world = world();
    world.cookies(&["SID=1"]);
    assert_eq!(world.series(Policy::Fresh).unwrap(), "[1]");
    *world.key.lock().unwrap() = NEW_KEY;
    assert_eq!(world.series(Policy::Refresh).unwrap(), "[1]");
    assert_eq!(world.sonarr.last().header("x-api-key"), Some(NEW_KEY));
    assert_eq!(world.setup.engine.servers()[0].revision, 2);
    // It was stored.
    let World { setup, id, .. } = &world;
    assert!(setup.get(id, "api/v3/tag", Policy::Fresh).is_ok());
    assert_eq!(world.pages(), 0);
}

#[test]
fn a_key_that_does_not_work_is_not_kept() {
    let world = world();
    world.cookies(&["access_token=ann"]);
    *world.setup.phone.page_key.lock().unwrap() = Some(NEW_KEY.into());
    assert_eq!(world.series(Policy::Fresh), Err(Error::Unauthorized));
    assert_eq!(world.setup.engine.servers()[0].revision, 1);
}

#[test]
fn a_passkey_is_asked_for_only_when_nothing_else_helps() {
    let world = world();
    world.passkey(PasskeyAnswer::Cancelled);
    // Nobody looks at the app.
    assert_eq!(world.series(Policy::Refresh), Err(Error::Unauthorized));
    assert!(!world.asked());
    world.setup.engine.set_visible(true);
    assert_eq!(world.series(Policy::Fresh), Err(Error::Unauthorized));
    assert!(world.asked());
    // A page does not ask again after a no.
    assert_eq!(world.series(Policy::Fresh), Err(Error::Unauthorized));
    assert!(!world.asked());
    assert_eq!(world.pages(), 0);
    world.passkey(signed());
    assert_eq!(world.series(Policy::Refresh).unwrap(), "[1]");
    assert!(world.asked());
    assert_eq!(world.pages(), 1);
}

#[test]
fn signing_in_by_hand_lifts_the_pause() {
    let world = world();
    world.passkey(PasskeyAnswer::Cancelled);
    world.setup.engine.set_visible(true);
    assert_eq!(world.series(Policy::Fresh), Err(Error::Unauthorized));
    world.passkey(signed());
    block_on(world.setup.engine.login_with_passkey()).unwrap();
    world.asked();
    assert_eq!(world.series(Policy::Fresh).unwrap(), "[1]");
    assert!(!world.asked());
}

#[test]
fn a_background_check_never_asks() {
    let world = world();
    world.passkey(signed());
    world.setup.engine.set_visible(true);
    block_on(world.setup.engine.background_check()).unwrap();
    assert!(!world.asked());
}

#[test]
fn a_new_server_connects_after_a_passkey() {
    let world = world();
    world.passkey(signed());
    block_on(world.setup.engine.delete_server(&world.id)).unwrap();
    let link = format!("{}/sonarr", world.sonarr.url());
    block_on(world.setup.engine.connect_link(&link)).unwrap();
    assert!(world.asked());
}

#[test]
fn a_connection_test_opens_the_session_first() {
    let world = world();
    world.cookies(&["access_token=ann"]);
    let place = format!("{}/sonarr", world.sonarr.url());
    let probe = |key: &str| {
        let mut draft = draft(AppType::Sonarr, &place);
        draft.api_key = Secret::Set(key.into());
        block_on(world.setup.engine.probe(draft))
    };
    assert_eq!(probe(KEY).unwrap().version, "4");
    assert_eq!(world.pages(), 1);
    // A wrong key is still said to be wrong.
    assert_eq!(probe(NEW_KEY), Err(Error::Unauthorized));
}

#[test]
fn a_poster_loads_after_the_sign_in() {
    let world = world();
    let poster = || {
        let engine = &world.setup.engine;
        block_on(engine.image(Some(&world.id), "/sonarr/MediaCover/1/poster.jpg"))
    };
    assert_eq!(poster(), Err(Error::Unauthorized));
    world.setup.engine.set_visible(true);
    world.cookies(&["access_token=ann"]);
    assert_eq!(&*poster().unwrap(), b"\x89PNG");
    assert_eq!(world.pages(), 1);
}
