//! Setting servers up: addresses, connection tests, links, secrets.
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::atomic::Ordering;

use common::*;
use futures::executor::block_on;
use model::*;

fn status(app: &str) -> String {
    format!("{{\"appName\":\"{app}\",\"version\":\"5.1.2\",\"instanceName\":\"Films\"}}")
}

fn probe(setup: &Setup, app: AppType, url: &str) -> Result<Probe> {
    block_on(setup.engine.probe(draft(app, url)))
}

#[test]
fn addresses_are_cleaned_up() {
    let setup = Setup::new();
    for (typed, app, wanted) in [
        (
            "192.168.1.5:7878",
            AppType::Radarr,
            "http://192.168.1.5:7878",
        ),
        (
            " https://Example.com:443/ ",
            AppType::Radarr,
            "https://example.com",
        ),
        (
            "https://x.dev/radarr/movie/603?a=b#top",
            AppType::Radarr,
            "https://x.dev/radarr",
        ),
        (
            "https://x.dev/tools/films/settings/indexers",
            AppType::Radarr,
            "https://x.dev/tools/films",
        ),
        (
            "http://nas:8989/series/the-wire",
            AppType::Sonarr,
            "http://nas:8989",
        ),
        (
            "http://nas:6767/series/12",
            AppType::Bazarr,
            "http://nas:6767",
        ),
        (
            "http://nas:8686/api/v1/artist?apikey=x",
            AppType::Lidarr,
            "http://nas:8686",
        ),
        ("[fd00::5]:7878/", AppType::Radarr, "http://[fd00::5]:7878"),
        ("fd00::5", AppType::Radarr, "http://[fd00::5]"),
        ("http://nas/Sonarr/", AppType::Sonarr, "http://nas/Sonarr"),
        (
            "http://nas/caf\u{e9}",
            AppType::Sonarr,
            "http://nas/caf%C3%A9",
        ),
    ] {
        let saved = block_on(setup.engine.save_server(draft(app, typed)));
        let saved = saved.unwrap_or_else(|error| panic!("{typed}: {error}"));
        assert_eq!(saved.base_url, wanted, "{typed}");
        block_on(setup.engine.delete_server(&saved.id)).unwrap();
    }
    for typed in [
        "",
        "ftp://nas",
        "http://",
        "http://a b",
        "http://me:pw@nas",
        "nas:99999",
    ] {
        let saved = block_on(setup.engine.save_server(draft(AppType::Radarr, typed)));
        assert!(matches!(saved, Err(Error::Invalid(_))), "{typed}");
    }
}

#[test]
fn drafts_are_checked() {
    let setup = Setup::new();
    let refused = |change: fn(&mut ServerDraft)| {
        let mut draft = draft(AppType::Radarr, "http://nas");
        change(&mut draft);
        matches!(
            block_on(setup.engine.save_server(draft)),
            Err(Error::Invalid(_))
        )
    };
    assert!(refused(|draft| draft.api_key = Secret::Keep));
    assert!(refused(|draft| draft.api_key = Secret::Set("  ".into())));
    assert!(refused(
        |draft| draft.api_key = Secret::Set("two words".into())
    ));
    assert!(refused(|draft| draft.trust = Trust::Pinned("abc".into())));
    assert!(refused(|draft| draft.id = Some(ServerId("gone".into()))));
    assert!(refused(|draft| {
        draft.proxy = Some(Proxy::Http {
            host: " ".into(),
            port: 80,
            user: None,
        });
    }));
    assert!(refused(|draft| {
        draft.proxy = Some(Proxy::Http {
            host: "a".into(),
            port: 0,
            user: None,
        });
    }));
    setup.add(AppType::Radarr, "http://nas");
    // The same server a second time, however it is written.
    assert!(refused(
        |draft| draft.base_url = "HTTP://NAS:80/movie/1".into()
    ));
    assert_eq!(setup.engine.servers().len(), 1);
}

#[test]
fn a_connection_test_says_what_is_wrong() {
    let fake = Fake::new(|asked| match asked.path.as_str() {
        "/radarr/api/v3/system/status" => ok(status("Radarr")),
        "/sonarr/api/v3/system/status" => ok(status("Sonarr")),
        "/lidarr/api/v1/system/status" => ok(status("Lidarr")),
        "/bazarr/api/system/status" => ok("{\"data\":{\"bazarr_version\":\"1.5\"}}"),
        "/key/api/v3/system/status" => answer(401, ""),
        "/sso/api/v3/system/status" => answer(302, "").header("location", "http://auth.test/x"),
        path if path.starts_with("/page/") => ok("<!doctype html><html></html>"),
        _ => answer(404, ""),
    });
    let setup = Setup::new();
    let at = |path: &str| format!("{}/{path}", fake.url());
    let found = probe(&setup, AppType::Radarr, &at("radarr/movie/5")).unwrap();
    let wanted = Probe {
        app: AppType::Radarr,
        version: "5.1.2".into(),
        instance_name: Some("Films".into()),
    };
    assert_eq!(found, wanted);
    assert_eq!(
        probe(&setup, AppType::Bazarr, &at("bazarr"))
            .unwrap()
            .version,
        "1.5"
    );
    let says = |path: &str| probe(&setup, AppType::Radarr, &at(path)).unwrap_err();
    assert_eq!(
        says("sonarr"),
        Error::Invalid("This is Sonarr, not Radarr".into())
    );
    assert_eq!(
        says("lidarr"),
        Error::Invalid("This is Lidarr, not Radarr".into())
    );
    assert_eq!(
        says("bazarr"),
        Error::Invalid("This is Bazarr, not Radarr".into())
    );
    assert_eq!(says("key"), Error::Unauthorized);
    assert_eq!(says("sso"), Error::Unauthorized);
    assert!(says("page").to_string().contains("shows a web page"));
    assert_eq!(
        says("none"),
        Error::Invalid("Radarr was not found at this address".into())
    );
    let error = probe(&setup, AppType::Radarr, "http://127.0.0.1:1").unwrap_err();
    assert_eq!(error, Error::Offline);
    assert!(setup.engine.servers().is_empty());
}

#[test]
fn an_edit_keeps_what_it_does_not_name() {
    let fake = Fake::new(|_| ok(status("Radarr")));
    let setup = Setup::new();
    let mut first = draft(AppType::Radarr, &fake.url());
    first.basic_user = Some("me".into());
    first.basic_password = Secret::Set("pw".into());
    let saved = block_on(setup.engine.save_server(first)).unwrap();
    assert!(saved.has_basic_password);
    let setup = setup.restart();
    let mut edit = draft(AppType::Radarr, &fake.url());
    edit.id = Some(saved.id.clone());
    edit.api_key = Secret::Keep;
    edit.basic_user = Some("me".into());
    // The test uses the stored secrets as well.
    block_on(setup.engine.probe(edit.clone())).unwrap();
    assert_eq!(fake.last().header("x-api-key"), Some(KEY));
    assert_eq!(fake.last().header("authorization"), Some("Basic bWU6cHc="));
    edit.basic_user = None;
    let saved = block_on(setup.engine.save_server(edit)).unwrap();
    assert!(!saved.has_basic_password);
    let debug = format!("{:?}", setup.engine.servers());
    assert!(!debug.contains(KEY));
}

#[test]
fn servers_can_be_reordered() {
    let setup = Setup::new();
    let ids: Vec<ServerId> = (1..=4)
        .map(|at| setup.add(AppType::Radarr, &format!("http://nas{at}")))
        .collect();
    let order = |wanted: &[usize]| {
        let now: Vec<ServerId> = setup.engine.servers().into_iter().map(|s| s.id).collect();
        assert_eq!(
            now,
            wanted.iter().map(|at| ids[*at].clone()).collect::<Vec<_>>()
        );
    };
    let unknown = ServerId("unknown".into());
    let list = vec![ids[2].clone(), ids[0].clone(), ids[2].clone(), unknown];
    block_on(setup.engine.reorder_servers(list)).unwrap();
    order(&[2, 0, 1, 3]);
    let setup = setup.restart();
    let now: Vec<ServerId> = setup.engine.servers().into_iter().map(|s| s.id).collect();
    assert_eq!(now[0], ids[2]);
}

#[test]
fn a_lost_key_keeps_the_servers() {
    let fake = Fake::new(|_| ok("[1]"));
    let setup = Setup::new();
    let id = setup.add(AppType::Radarr, &fake.url());
    let phone = setup.stop();
    phone.lost.store(true, Ordering::SeqCst);
    let setup = Setup::on(phone.clone());
    assert_eq!(setup.engine.servers().len(), 1);
    assert_eq!(
        setup.get(&id, "api/v3/movie", Policy::Fresh),
        Err(Error::SecretsLost)
    );
    // Entering the key again repairs it, for good. A new Keystore key works from now on.
    let mut edit = draft(AppType::Radarr, &fake.url());
    edit.id = Some(id.clone());
    block_on(setup.engine.save_server(edit)).unwrap();
    assert_eq!(
        setup.get(&id, "api/v3/movie", Policy::Fresh).unwrap().0,
        "[1]"
    );
    phone.lost.store(false, Ordering::SeqCst);
    let setup = setup.restart();
    assert_eq!(
        setup.get(&id, "api/v3/movie", Policy::Refresh).unwrap().1,
        None
    );
}

#[test]
fn a_key_that_was_not_lost_after_all_opens_the_old_values() {
    let fake = Fake::new(|_| ok("[1]"));
    let setup = Setup::new();
    let first = setup.add(AppType::Radarr, &fake.url());
    let other = setup.add(AppType::Sonarr, &fake.url());
    let phone = setup.stop();
    phone.lost.store(true, Ordering::SeqCst);
    let setup = Setup::on(phone.clone());
    let mut edit = draft(AppType::Radarr, &fake.url());
    edit.id = Some(first.clone());
    block_on(setup.engine.save_server(edit)).unwrap();
    phone.lost.store(false, Ordering::SeqCst);
    let setup = setup.restart();
    for (id, path) in [(first, "api/v3/movie"), (other, "api/v3/series")] {
        let answer = setup.get(&id, path, Policy::Refresh).unwrap();
        assert_eq!(answer, ("[1]".to_owned(), None));
    }
}

#[test]
fn a_keystore_that_fails_for_now_loses_nothing() {
    let fake = Fake::new(|_| ok("[1]"));
    let setup = Setup::new();
    let id = setup.add(AppType::Radarr, &fake.url());
    let phone = setup.stop();
    phone.broken.store(true, Ordering::SeqCst);
    let setup = Setup::on(phone.clone());
    let error = setup.get(&id, "api/v3/movie", Policy::Fresh).unwrap_err();
    assert!(matches!(error, Error::Storage { .. }));
    let mut edit = draft(AppType::Radarr, &fake.url());
    edit.id = Some(id.clone());
    assert!(block_on(setup.engine.save_server(edit)).is_err());
    phone.broken.store(false, Ordering::SeqCst);
    assert_eq!(
        setup.get(&id, "api/v3/movie", Policy::Fresh).unwrap().0,
        "[1]"
    );
}

#[test]
fn a_damaged_state_file_falls_back_to_its_copy() {
    let setup = Setup::new();
    setup.add(AppType::Radarr, "http://nas");
    let phone = setup.stop();
    std::fs::write(phone.engine_file("state.json"), "{\"servers\": [").unwrap();
    let setup = Setup::on(phone);
    assert_eq!(setup.engine.servers().len(), 1);
}

#[test]
fn links_find_their_server() {
    let setup = Setup::new();
    let root = setup.add(AppType::Radarr, "https://x.dev");
    let radarr = setup.add(AppType::Sonarr, "https://x.dev/arr");
    let local = setup.add(AppType::Lidarr, "http://home.dev:8686/lidarr");
    let find = |url: &str| setup.engine.server_for_url(url);
    assert_eq!(
        find("https://x.dev/arr/series/1?x=/other"),
        Some(radarr.clone())
    );
    assert_eq!(find("https://x.dev/arrive"), Some(root.clone()));
    assert_eq!(find("https://X.dev:443"), Some(root));
    // The public name of a server that is set up by its local port.
    assert_eq!(find("https://home.dev/lidarr/"), Some(local));
    assert_eq!(find("https://home.dev/other"), None);
    assert_eq!(find("https://home.dev/?next=/lidarr"), None);
    assert_eq!(find("http://x.dev/arr"), Some(radarr.clone()));
    assert_eq!(find("nonsense"), None);
    let link = format!("homelab://arr/server/{}", radarr.0);
    assert_eq!(find(&link), Some(radarr));
    assert_eq!(find("homelab://arr/server/unknown"), None);
}

#[test]
fn links_connect_servers() {
    let fake = Fake::new(|asked| {
        let known = asked.header("x-api-key") == Some(KEY);
        let session = asked.header("cookie") == Some("SID=1");
        match asked.path.as_str() {
            "/radarr/api/v3/system/status" if known => ok(status("Radarr")),
            "/sonarr/api/v3/system/status" if known => ok(status("Sonarr")),
            "/bazarr/api/system/status" if known => ok("{\"data\":{\"bazarr_version\":\"1\"}}"),
            "/sonarr/initialize.json" if session => ok(format!("{{\"apiKey\":\"{KEY}\"}}")),
            "/bazarr/" if session => ok(format!(
                "<!doctype html><script>window.Bazarr={{\"apiKey\":\"{KEY}\"}}</script>"
            )),
            _ => answer(401, ""),
        }
    });
    let setup = Setup::new();
    let connect = |link: &str| block_on(setup.engine.connect_link(link));
    let base = fake.url();
    let link = format!("homelab://arr?app=radarr&url={base}/radarr&apikey={KEY}");
    let first = connect(&link).unwrap();
    // The same link again changes nothing.
    assert_eq!(connect(&link).unwrap(), first);
    assert_eq!(
        connect(&format!("{base}/radarr/api/v3/movie?apikey={KEY}")).unwrap(),
        first
    );
    assert_eq!(
        connect(&format!("homelab://arr/server/{}", first.0)).unwrap(),
        first
    );
    // Neither does one with another key.
    let link = format!("homelab://arr?app=radarr&url={base}/radarr&apikey=another");
    assert_eq!(connect(&link).unwrap(), first);
    let status = setup.get(&first, "api/v3/system/status", Policy::Refresh);
    assert_eq!(status.unwrap().1, None);
    assert_eq!(setup.engine.servers().len(), 1);
    // Without a key the web view's session provides it.
    assert_eq!(connect(&format!("{base}/sonarr")), Err(Error::Unauthorized));
    *setup.phone.cookies.lock().unwrap() = vec!["SID=1".into()];
    connect(&format!("{base}/sonarr/")).unwrap();
    // A page that only the web view can open.
    setup.phone.cookies.lock().unwrap().clear();
    let link = format!("{base}/lidarr");
    assert_eq!(connect(&link), Err(Error::Unauthorized));
    *setup.phone.page_key.lock().unwrap() = Some(KEY.into());
    let error = connect(&link).unwrap_err();
    assert_eq!(
        error,
        Error::Unauthorized,
        "the key is tested before it is kept"
    );
    *setup.phone.page_key.lock().unwrap() = None;
    *setup.phone.cookies.lock().unwrap() = vec!["SID=1".into()];
    connect(&format!("{base}/bazarr")).unwrap();
    let apps: Vec<AppType> = setup
        .engine
        .servers()
        .iter()
        .map(|server| server.app)
        .collect();
    assert_eq!(apps, [AppType::Radarr, AppType::Sonarr, AppType::Bazarr]);
    for link in [
        "https://x.dev/other",
        "homelab://arr",
        "mailto:a@b",
        "x",
        "",
    ] {
        assert!(connect(link).is_err(), "{link}");
    }
}

#[test]
fn settings_survive_and_are_told() {
    let setup = Setup::new();
    let mut events = setup.engine.events();
    let wanted = Settings {
        theme: ThemeSource::System,
        pocket_id_url: Some("https://auth.test".into()),
        proxy: Proxy::Socks5 {
            host: "p".into(),
            port: 9,
            user: Some("u".into()),
        },
        notifications: false,
        app_lock: true,
    };
    let mut typed = wanted.clone();
    typed.pocket_id_url = Some(" auth.test/ ".into());
    block_on(setup.engine.save_settings(typed, Secret::Set("pw".into()))).unwrap();
    assert_eq!(setup.engine.settings(), wanted);
    assert_eq!(events.try_recv(), Ok(Event::Settings));
    assert_eq!(setup.restart().engine.settings(), wanted);
}
