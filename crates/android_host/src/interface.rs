//! Starts GPUI and passes on what Android reports. The interface lives as long as the process,
//! whatever happens to the Activity.

use std::sync::{Arc, Mutex, Once};

use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui::WindowOptions;
use gpui_mobile::android::host;
use gpui_mobile::android::jni as gpui_jni;
use gpui_mobile::android::window::WindowAppearance;
use model::{BackGesture, Client};

use crate::app::Assets;
use crate::java::{Host, call};
use crate::platform::Android;
use crate::process::{self, lock, spawn};
use crate::{App, fonts};

/// What Android's main thread tells the interface.
pub(crate) enum Signal {
    Link(String),
    Back,
    Gesture(BackGesture),
    Visible(bool),
    System,
}

#[derive(Clone)]
pub(crate) struct System {
    pub dark: bool,
    pub font_scale: f32,
    /// In dp: left, top, right, bottom.
    pub cutouts: Vec<[f32; 4]>,
}

struct Signals {
    /// What came before the window opened. A cold start from a link has one here.
    early: Vec<Signal>,
    sender: Option<mpsc::UnboundedSender<Signal>>,
}

static SIGNALS: Mutex<Signals> = Mutex::new(Signals {
    early: Vec::new(),
    sender: None,
});
static SYSTEM: Mutex<System> = Mutex::new(System {
    dark: false,
    font_scale: 1.0,
    cutouts: Vec::new(),
});

pub(crate) fn system() -> System {
    lock(&SYSTEM).clone()
}

/// Changes what the interface reads of the system, and says so when it did change.
pub(crate) fn update_system(update: impl FnOnce(&mut System) -> bool) {
    if update(&mut lock(&SYSTEM)) {
        send(Signal::System);
    }
}

/// Queues a signal for GPUI's thread. Without a window, back leaves the app, because nobody
/// could answer it.
pub(crate) fn send(signal: Signal) {
    let mut signals = lock(&SIGNALS);
    if let Some(sender) = &signals.sender {
        sender.unbounded_send(signal).ok();
        return;
    }
    match signal {
        Signal::Back => {
            drop(signals);
            call("leaving", |env| Host::leave(env));
        }
        Signal::Gesture(_) => {}
        signal => signals.early.push(signal),
    }
}

/// Starts the engine and GPUI on the first call. The Activity's surface and touches wait in
/// gpui-mobile until then.
pub(crate) fn start() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        spawn("start", || match (process::client(), process::app()) {
            (Ok(client), Some(app)) => launch(client, app),
            (Err(error), _) => {
                log::error!("interface: the engine did not start: {error:?}");
                fail(&error.to_string());
            }
            (Ok(_), None) => fail("The app could not start"),
        });
    });
}

fn fail(reason: &str) {
    call("showing a failure", |env| {
        let reason = env.new_string(reason)?;
        Host::failed(env, &reason)
    });
}

fn launch(client: Client, app: &'static App) {
    // The graphics drivers read the environment, which is final once the engine is there.
    host::prepare_gpu();
    host::start_before_surface_with_assets(Assets((app.assets)()), move |cx| {
        fonts::fall_back_to_system_fonts(cx);
        (app.init)(client, Arc::new(Android), cx);
        host::on_surface_ready(move |cx| open(app, cx));
    });
}

/// Opens the window, then answers Android's signals in their order.
fn open(app: &'static App, cx: &mut gpui::App) {
    let opened = (app.open)(WindowOptions::default(), cx);
    cx.spawn(async move |cx| {
        if let Err(error) = opened.await {
            log::error!("interface: cannot open the window: {error}");
            return fail("The screen could not be drawn");
        }
        let (sender, mut receiver) = mpsc::unbounded();
        {
            let mut signals = lock(&SIGNALS);
            for signal in signals.early.drain(..) {
                sender.unbounded_send(signal).ok();
            }
            signals.sender = Some(sender);
        }

        cx.update(|cx| {
            apply_appearance();
            (app.system_changed)(cx);
        });
        call("reporting the first page", |env| Host::ready(env));
        while let Some(signal) = receiver.next().await {
            cx.update(|cx| match signal {
                Signal::Link(link) => (app.open_link)(&link, cx),
                Signal::Back => {
                    if !(app.back)(cx) {
                        call("leaving", |env| Host::leave(env));
                    }
                }
                Signal::Gesture(gesture) => (app.back_gesture)(gesture, cx),
                Signal::Visible(visible) => (app.set_visible)(visible, cx),
                Signal::System => {
                    apply_appearance();
                    (app.system_changed)(cx);
                }
            });
        }
    })
    .detach();
}

/// Tells the window about night mode. GPUI's thread only.
fn apply_appearance() {
    let Some(window) = gpui_jni::platform().and_then(|platform| platform.primary_window()) else {
        return;
    };
    window.set_appearance(match system().dark {
        true => WindowAppearance::Dark,
        false => WindowAppearance::Light,
    });
}
