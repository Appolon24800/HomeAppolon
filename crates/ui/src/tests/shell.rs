use std::path::PathBuf;

use gpui::{AnyWindowHandle, Entity, TestAppContext};
use model::{BackGesture, Error, Event, Get, Method, ServerId, Write};
use serde_json::Value;

use crate::action::Action;
use crate::demo::{Demo, Options};
use crate::hub::EventHub;
use crate::load::Remote;
use crate::route::Route;
use crate::shell;

/// The app on a demo engine that works on this thread.
pub(super) fn start(options: Options, cx: &mut TestAppContext) -> Demo {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let folder = format!(
        "homelab-test-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let files = match options.files.starts_with("/kept") {
        true => PathBuf::from("/").join(
            options
                .files
                .strip_prefix("/kept")
                .unwrap_or(&options.files),
        ),
        false => std::env::temp_dir().join(folder),
    };
    let demo = Demo::new(Options {
        inline: true,
        files,
        ..options
    });
    let services = demo.services();
    let opened = cx.update(|cx| {
        crate::init(services, cx);
        let opened = crate::open(Default::default(), cx);
        crate::set_visible(true, cx);
        opened
    });
    cx.run_until_parked();
    drop(opened);
    demo
}

fn window(cx: &TestAppContext) -> AnyWindowHandle {
    cx.windows()[0]
}

pub(super) fn open(route: Route, cx: &mut TestAppContext) {
    cx.update(|cx| shell::open(route, cx));
    cx.run_until_parked();
}

fn routes(cx: &mut TestAppContext) -> Vec<Route> {
    cx.update(shell::routes)
}

fn server(id: &str) -> ServerId {
    ServerId(id.to_owned())
}

fn hub(id: &str) -> Route {
    Route::Server { server: server(id) }
}

fn status(cx: &mut TestAppContext) -> Entity<Remote<Value>> {
    let get = Get::new(&server("radarr"), "api/v3/system/status");
    cx.update(|cx| Remote::new(get, cx))
}

fn finish(demo: &Demo, cx: &mut TestAppContext) {
    cx.run_until_parked();
    std::fs::remove_dir_all(model::Platform::files_dir(demo)).ok();
}

#[gpui::test]
fn back_closes_what_is_on_top_and_then_leaves(cx: &mut TestAppContext) {
    let demo = start(Options::default(), cx);
    open(Route::Servers, cx);
    open(Route::Proxy, cx);
    cx.update(|cx| shell::confirm("Sure?", "", "Yes", |_, _| {}, cx));
    cx.run_until_parked();
    assert!(cx.update(crate::back));
    assert_eq!(routes(cx).len(), 3, "the dialog goes first");
    assert!(cx.update(crate::back));
    assert_eq!(routes(cx), [Route::Home, Route::Servers]);
    assert!(cx.update(crate::back));
    assert!(!cx.update(crate::back), "nothing is left to close");
    finish(&demo, cx);
}

#[gpui::test]
fn the_arrow_in_the_bar_leads_back(cx: &mut TestAppContext) {
    let demo = start(Options::default(), cx);
    open(Route::Servers, cx);
    let mut screen = gpui::VisualTestContext::from_window(window(cx), cx);
    screen.run_until_parked();
    screen.update(|window, cx| window.draw(cx).clear(cx));
    let arrow = gpui::point(gpui::px(28.), gpui::px(28.));
    screen.simulate_click(arrow, gpui::Modifiers::default());
    assert_eq!(routes(cx), [Route::Home]);
    finish(&demo, cx);
}

#[gpui::test]
fn a_long_press_selects(cx: &mut TestAppContext) {
    let demo = start(Options::default(), cx);
    let list = Route::Prowlarr {
        server: server("prowlarr"),
        page: crate::prowlarr::Page::Indexers,
    };
    open(list.clone(), cx);
    let mut screen = gpui::VisualTestContext::from_window(window(cx), cx);
    screen.run_until_parked();
    screen.update(|window, cx| window.draw(cx).clear(cx));
    let at = gpui::point(gpui::px(80.), gpui::px(160.));
    screen.simulate_event(gpui::LongPressEvent {
        phase: gpui::TouchPhase::Started,
        start_position: at,
        position: at,
    });
    assert!(cx.update(crate::back), "back ends the selection");
    assert_eq!(routes(cx), [Route::Home, list]);
    assert!(cx.update(crate::back));
    assert_eq!(routes(cx), [Route::Home]);
    finish(&demo, cx);
}

#[gpui::test]
fn a_saved_addition_leaves_the_choice_too(cx: &mut TestAppContext) {
    use crate::providers::Open;
    use crate::prowlarr::Page;
    let demo = start(Options::default(), cx);
    let at = |page| Route::Prowlarr {
        server: server("prowlarr"),
        page,
    };
    open(at(Page::Indexers), cx);
    open(at(Page::Indexer(Open::Choose)), cx);
    open(at(Page::Indexer(Open::Existing(1))), cx);
    cx.update(shell::finish);
    cx.run_until_parked();
    assert_eq!(routes(cx), [Route::Home, at(Page::Indexers)]);
    finish(&demo, cx);
}

#[gpui::test]
fn a_double_tap_opens_one_page(cx: &mut TestAppContext) {
    let demo = start(Options::default(), cx);
    cx.update(|cx| {
        shell::open(Route::Servers, cx);
        shell::open(Route::Servers, cx);
    });
    cx.run_until_parked();
    assert_eq!(routes(cx), [Route::Home, Route::Servers]);
    finish(&demo, cx);
}

#[gpui::test]
fn switching_servers_keeps_the_pages_of_each(cx: &mut TestAppContext) {
    let demo = start(Options::default(), cx);
    let queue = Route::Arr {
        server: server("radarr"),
        page: crate::arr::Page::Queue,
    };
    cx.update(|cx| shell::open_server(server("radarr"), cx));
    cx.run_until_parked();
    open(queue.clone(), cx);
    cx.update(|cx| shell::open_server(server("sonarr"), cx));
    cx.run_until_parked();
    assert_eq!(routes(cx), [Route::Home, hub("sonarr")]);
    cx.update(|cx| shell::open_server(server("radarr"), cx));
    cx.run_until_parked();
    assert_eq!(routes(cx), [Route::Home, hub("radarr"), queue]);
    // The chip of the server on screen leads to its first page.
    cx.update(|cx| shell::open_server(server("radarr"), cx));
    cx.run_until_parked();
    assert_eq!(routes(cx), [Route::Home, hub("radarr")]);
    finish(&demo, cx);
}

#[gpui::test]
fn a_server_opens_from_the_pages_above_it(cx: &mut TestAppContext) {
    let demo = start(Options::default(), cx);
    let queue = Route::Arr {
        server: server("radarr"),
        page: crate::arr::Page::Queue,
    };
    cx.update(|cx| shell::open_server(server("radarr"), cx));
    cx.run_until_parked();
    for route in [queue.clone(), Route::Settings, Route::Servers] {
        open(route, cx);
    }
    cx.update(|cx| shell::open_server(server("radarr"), cx));
    cx.run_until_parked();
    assert_eq!(routes(cx), [Route::Home, hub("radarr"), queue]);
    finish(&demo, cx);
}

#[gpui::test]
fn a_deleted_server_takes_its_pages_along(cx: &mut TestAppContext) {
    let demo = start(Options::default(), cx);
    cx.update(|cx| shell::open_server(server("radarr"), cx));
    cx.run_until_parked();
    let gone = model::Backend::delete_server(&demo, &server("radarr"));
    cx.update(|cx| cx.spawn(async move |_| gone.await).detach());
    cx.run_until_parked();
    assert_eq!(routes(cx), [Route::Home]);
    finish(&demo, cx);
}

#[gpui::test]
fn a_back_gesture_can_be_let_go(cx: &mut TestAppContext) {
    let demo = start(Options::default(), cx);
    open(Route::Servers, cx);
    for gesture in [
        BackGesture::Started { right_edge: true },
        BackGesture::Moved {
            progress: 0.6,
            time: std::time::Instant::now(),
        },
        BackGesture::Cancelled,
    ] {
        cx.update(|cx| crate::back_gesture(gesture, cx));
        cx.run_until_parked();
    }
    assert_eq!(routes(cx).len(), 2);
    finish(&demo, cx);
}

#[gpui::test]
fn a_sign_in_on_the_web_page_closes_the_sign_in(cx: &mut TestAppContext) {
    let demo = start(Options::default(), cx);
    open(Route::Login, cx);
    let come_back = |cx: &mut TestAppContext| {
        let done = model::Backend::login_from_web(&demo);
        cx.update(|cx| cx.spawn(async move |_| done.await.ok()).detach());
        cx.run_until_parked();
    };
    come_back(cx);
    assert_eq!(routes(cx).len(), 2, "the web page was not opened");
    cx.update(|cx| {
        let page = shell::top::<crate::screens::login::Login>(cx);
        page.map(|page| page.update(cx, |page, cx| page.open_web_login(cx)))
    });
    cx.run_until_parked();
    assert_eq!(routes(cx).len(), 2, "nobody signed in yet");
    come_back(cx);
    assert_eq!(routes(cx), [Route::Home]);
    finish(&demo, cx);
}

#[gpui::test]
fn the_engine_hears_when_the_app_is_on_screen(cx: &mut TestAppContext) {
    let demo = start(Options::default(), cx);
    assert!(demo.visible(), "the first time counts too");
    cx.update(|cx| crate::set_visible(false, cx));
    assert!(!demo.visible());
    finish(&demo, cx);
}

#[gpui::test]
fn the_app_comes_back_where_it_was(cx: &mut TestAppContext) {
    let demo = start(Options::default(), cx);
    cx.update(|cx| shell::open_server(server("sonarr"), cx));
    cx.run_until_parked();
    cx.update(|cx| crate::set_visible(false, cx));
    let files = model::Platform::files_dir(&demo);
    let mut again = cx.new_app();
    let kept = PathBuf::from(format!("/kept{}", files.display()));
    start(
        Options {
            files: kept,
            ..Options::default()
        },
        &mut again,
    );
    assert_eq!(again.update(shell::routes), [Route::Home, hub("sonarr")]);
    finish(&demo, cx);
}

#[gpui::test]
fn an_answer_after_an_edit_is_dropped(cx: &mut TestAppContext) {
    let demo = start(Options::default(), cx);
    demo.hold();
    let remote = status(cx);
    cx.run_until_parked();
    // The address changes while the old server still thinks.
    demo.edit_servers(|servers| servers[0].revision += 1);
    demo.emit(Event::Servers);
    cx.run_until_parked();
    assert_eq!(demo.held(), 2, "the new address is asked");
    demo.release_first();
    cx.run_until_parked();
    remote.read_with(cx, |remote, _| assert!(remote.value().is_none()));
    demo.release("status");
    cx.run_until_parked();
    remote.read_with(cx, |remote, _| assert!(remote.value().is_some()));
    finish(&demo, cx);
}

#[gpui::test]
fn refreshing_twice_asks_once(cx: &mut TestAppContext) {
    let demo = start(Options::default(), cx);
    let remote = status(cx);
    cx.run_until_parked();
    demo.hold();
    cx.update(|cx| {
        crate::load::refresh(&remote, cx);
        crate::load::refresh(&remote, cx);
    });
    cx.run_until_parked();
    assert_eq!(demo.release("status"), 1);
    cx.run_until_parked();
    remote.read_with(cx, |remote, _| assert!(!remote.refreshing()));
    finish(&demo, cx);
}

#[gpui::test]
fn a_failed_refresh_keeps_the_content(cx: &mut TestAppContext) {
    let demo = start(Options::default(), cx);
    let remote = status(cx);
    cx.run_until_parked();
    demo.set(|options| {
        options.offline = true;
        options.nothing_stored = true;
    });
    cx.update(|cx| crate::load::refresh(&remote, cx));
    cx.run_until_parked();
    remote.read_with(cx, |remote, _| {
        assert!(remote.value().is_some());
        assert!(
            remote
                .stale()
                .is_some_and(|line| line.starts_with("Offline"))
        );
    });
    cx.update(|cx| {
        assert!(!EventHub::entity(cx).read(cx).answers(&server("radarr")));
    });
    // Back online, it loads by itself.
    demo.set_online(true);
    cx.run_until_parked();
    remote.read_with(cx, |remote, _| assert_eq!(remote.stale(), None));
    finish(&demo, cx);
}

#[gpui::test]
fn a_change_during_a_load_loads_again(cx: &mut TestAppContext) {
    let demo = start(Options::default(), cx);
    demo.hold();
    let remote = status(cx);
    cx.run_until_parked();
    demo.emit(Event::Changed {
        server: server("radarr"),
        path: "api/v3/system".to_owned(),
    });
    cx.run_until_parked();
    assert_eq!(demo.release("status"), 1);
    cx.run_until_parked();
    assert_eq!(
        demo.release("status"),
        1,
        "the first answer may be from before the change"
    );
    cx.run_until_parked();
    remote.read_with(cx, |remote, _| assert!(!remote.loading()));
    finish(&demo, cx);
}

#[gpui::test]
fn a_second_tap_sends_nothing(cx: &mut TestAppContext) {
    let demo = start(Options::default(), cx);
    let write = || {
        Action::new(Write::<()>::new(
            &server("radarr"),
            Method::Delete,
            "api/v3/movie/1",
            "Delete",
        ))
    };
    cx.update(|cx| {
        write().run(cx);
        write().run(cx);
    });
    cx.run_until_parked();
    assert_eq!(demo.writes().len(), 1);
    cx.update(|cx| write().run(cx));
    cx.run_until_parked();
    assert_eq!(demo.writes().len(), 2, "once it is done it may run again");
    finish(&demo, cx);
}

#[gpui::test]
fn a_write_that_cannot_be_sent_waits(cx: &mut TestAppContext) {
    let demo = start(Options::default(), cx);
    demo.set(|options| options.offline = true);
    cx.update(|cx| {
        Action::new(Write::<()>::new(
            &server("radarr"),
            Method::Put,
            "api/v3/movie/1",
            "Edit",
        ))
        .then(|value, _| assert_eq!(value, None))
        .run(cx);
    });
    cx.run_until_parked();
    assert_eq!(
        model::Backend::queue(&demo)
            .last()
            .map(|write| write.description.clone()),
        Some("Edit".to_owned())
    );
    finish(&demo, cx);
}

#[gpui::test]
fn every_page_draws_in_every_state(cx: &mut TestAppContext) {
    let demo = start(Options::default(), cx);
    let pages = [
        Route::Login,
        Route::Settings,
        Route::Servers,
        Route::ServerEdit {
            id: None,
            app: None,
            url: String::new(),
        },
        Route::ServerEdit {
            id: Some(server("sonarr")),
            app: None,
            url: String::new(),
        },
        Route::Proxy,
        Route::Notifications,
        Route::Pending,
        hub("lidarr"),
    ];
    let states: [fn(&mut Options); 3] = [
        |_| {},
        |options| options.offline = true,
        |options| {
            options.offline = false;
            options.failing = Some(Error::TooLarge);
        },
    ];
    for state in states {
        demo.set(state);
        for page in &pages {
            open(page.clone(), cx);
            window(cx)
                .update(cx, |_, window, cx| window.draw(cx).clear(cx))
                .ok();
            cx.update(crate::back);
            cx.run_until_parked();
        }
    }
    assert_eq!(routes(cx), [Route::Home]);
    finish(&demo, cx);
}

#[gpui::test]
fn the_whole_app_has_the_colors_of_the_dashboard(cx: &mut TestAppContext) {
    use crate::theme::ActiveTheme as _;
    let demo = start(Options::default(), cx);
    let homer = cx.update(|cx| cx.scheme().primary);
    let mut other = cx.new_app();
    let system = Options {
        theme: model::ThemeSource::System,
        ..Options::default()
    };
    let phone = start(system, &mut other);
    assert_ne!(other.update(|cx| cx.scheme().primary), homer);
    finish(&phone, &mut other);
    cx.update(|cx| shell::open_server(server("radarr"), cx));
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.scheme().primary), homer);
    finish(&demo, cx);
}

#[gpui::test]
fn a_passkey_signs_in_and_the_browser_helps_out(cx: &mut TestAppContext) {
    for passkey in [true, false] {
        let options = Options {
            passkey,
            ..Options::default()
        };
        let demo = start(options, cx);
        open(Route::Login, cx);
        cx.update(|cx| {
            let page = shell::top::<crate::screens::login::Login>(cx);
            page.map(|page| page.update(cx, |page, cx| page.use_passkey(cx)))
        });
        cx.run_until_parked();
        // Without a passkey app the page stays and waits for the browser.
        let expected = match passkey {
            true => vec![Route::Home],
            false => vec![Route::Home, Route::Login],
        };
        assert_eq!(routes(cx), expected);
        finish(&demo, cx);
    }
}

/// While pages move they are drawn once, until something they show changes.
#[gpui::test]
fn a_page_in_motion_is_drawn_again_only_when_it_changed(cx: &mut TestAppContext) {
    let demo = start(Options::default(), cx);
    open(Route::Servers, cx);
    cx.update(|cx| crate::back_gesture(BackGesture::Started { right_edge: false }, cx));
    let mut screen = gpui::VisualTestContext::from_window(window(cx), cx);
    let mut draw = || {
        screen.update(|window, cx| {
            let before = window.views_rendered();
            window.draw(cx).clear(cx);
            window.views_rendered() - before
        })
    };
    draw();
    draw();
    assert!(draw() <= 2, "only the shell and its row of servers");
    let remote = status(cx);
    cx.run_until_parked();
    remote.read_with(cx, |remote, _| assert!(remote.value().is_some()));
    assert!(draw() > 10, "new data shows at once");
    finish(&demo, cx);
}
