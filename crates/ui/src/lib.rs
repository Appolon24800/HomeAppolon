//! The interface. It knows `model::Client` and GPUI, never the engine, Android or JNI.
//!
//! `docs/rust/UI.md` shows how a page is made.

// Views are made of closures over the window and the app, and naming each kind helps nobody.
#![allow(clippy::type_complexity)]

use std::sync::Arc;

use gpui::{App, AppContext as _, Global, Task, WindowOptions};
use model::{BackGesture, Client, Haptic, Platform};

pub mod action;
mod arr;
mod bazarr;
#[cfg(any(test, not(target_os = "android")))]
pub mod demo;
mod finger;
pub mod form;
pub mod format;
pub mod hub;
pub mod kit;
mod link;
pub mod load;
pub mod prefs;
pub mod providers;
mod prowlarr;
pub mod record;
pub mod route;
mod screens;
pub mod shell;
pub mod theme;
mod turn;

#[cfg(test)]
mod tests;

pub use link::open_link;

/// What every view reaches through `cx.global::<Services>()`.
#[derive(Clone)]
pub struct Services {
    pub client: Client,
    pub platform: Arc<dyn Platform>,
}

impl Global for Services {}

/// Sets the app up without a window. Android calls it before a surface exists.
pub fn init(services: Services, cx: &mut App) {
    cx.set_global(services);
    turn::init(cx);
    kit::field::bind_keys(cx);
    kit::image::Images::init(cx);
    action::init(cx);
    hub::EventHub::init(cx);
    cx.on_memory_warning(|cx| {
        kit::image::Images::entity(cx).update(cx, |images, cx| images.trim(24 << 20, cx));
    })
    .detach();
}

/// Opens the one window. Call it when a surface exists. The task ends once the window is there.
pub fn open(options: WindowOptions, cx: &mut App) -> Task<Result<(), String>> {
    // Where the user was comes first, so the first frame is already the right page.
    let prefs = prefs::Prefs::load(cx);
    cx.spawn(async move |cx| {
        let prefs = prefs.await.unwrap_or_default();
        cx.update(|cx| cx.set_global(prefs));
        cx.update(|cx| {
            cx.open_window(options, |window, cx| {
                cx.new(|cx| shell::Root::new(window, cx))
            })
        })
        .await
        .map(drop)
        .map_err(|error| error.to_string())
    })
}

/// The name on the phone's home screen and above the dashboard.
pub(crate) const APP_NAME: &str = "LaPlateforme";

/// The system's back action. False when nothing is left to close, and the app should go to the
/// background.
pub fn back(cx: &mut App) -> bool {
    shell::back(cx)
}

/// The system's back gesture under a finger. A finished one arrives as [`back`].
pub fn back_gesture(gesture: BackGesture, cx: &mut App) {
    shell::back_gesture(gesture, cx);
}

/// The app came to the screen or left it.
pub fn set_visible(visible: bool, cx: &mut App) {
    hub::EventHub::entity(cx).update(cx, |hub, cx| hub.set_visible(visible, cx));
    if !visible && cx.has_global::<prefs::Prefs>() {
        prefs::save(std::time::Duration::ZERO, cx);
    }
}

/// The wallpaper's colors, the font scale, the cutout or night mode may have changed.
pub fn system_changed(cx: &mut App) {
    shell::system_changed(cx);
}

pub(crate) fn haptic(kind: Haptic, cx: &App) {
    cx.global::<Services>().platform.haptic(kind);
}

pub(crate) fn font_family() -> &'static str {
    "Roboto"
}

/// What the system bars, the cutout and the keyboard cover. The preview can pretend to be a phone.
pub(crate) fn insets(window: &gpui::Window) -> gpui::WindowInsets {
    #[cfg(any(test, not(target_os = "android")))]
    if let Some(insets) = PHONE_INSETS.get() {
        return insets.clone();
    }
    window.insets()
}

#[cfg(any(test, not(target_os = "android")))]
static PHONE_INSETS: std::sync::OnceLock<gpui::WindowInsets> = std::sync::OnceLock::new();

/// Gives the preview the bars of a phone.
#[cfg(any(test, not(target_os = "android")))]
pub fn pretend_insets(insets: gpui::WindowInsets) {
    PHONE_INSETS.set(insets).ok();
}
