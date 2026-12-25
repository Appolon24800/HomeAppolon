//! The Android side of the app, and the only crate that talks to Kotlin. It implements
//! `model::Platform`, runs the background checks and hands the Activity's window, touches and
//! links to the interface.
//!
//! The app names its parts with [`entry!`], so this crate knows neither the engine nor the
//! interface. What needs no Android sits in modules that also build on the desktop, for their
//! tests.

#![cfg_attr(test, allow(clippy::unwrap_used))]

mod glance;
mod qr;
mod web;

#[cfg(target_os = "android")]
mod answers;
#[cfg(target_os = "android")]
mod background;
#[cfg(target_os = "android")]
mod exports;
#[cfg(target_os = "android")]
mod fonts;
#[cfg(target_os = "android")]
mod interface;
#[cfg(target_os = "android")]
mod java;
#[cfg(target_os = "android")]
mod platform;
#[cfg(target_os = "android")]
mod process;

#[cfg(target_os = "android")]
pub use app::App;
#[cfg(target_os = "android")]
pub use exports::init;

#[cfg(target_os = "android")]
mod app {
    use std::borrow::Cow;
    use std::sync::Arc;

    use gpui::{AssetSource, SharedString, Task, WindowOptions};
    use model::{BackGesture, Backend, Client, Platform, Result};

    /// Builds the engine. It reads the disk, and runs once per process, on a worker.
    pub type MakeBackend = fn(Arc<dyn Platform>) -> Result<Arc<dyn Backend>>;

    /// The parts the shell drives. Everything below `init` runs on GPUI's thread.
    pub struct App {
        pub assets: fn() -> Box<dyn AssetSource>,
        pub backend: MakeBackend,
        /// Sets the interface up before a window exists.
        pub init: fn(Client, Arc<dyn Platform>, &mut gpui::App),
        pub open: fn(WindowOptions, &mut gpui::App) -> Task<Result<(), String>>,
        pub open_link: fn(&str, &mut gpui::App),
        /// Goes back one step. False when there was none.
        pub back: fn(&mut gpui::App) -> bool,
        pub back_gesture: fn(BackGesture, &mut gpui::App),
        pub set_visible: fn(bool, &mut gpui::App),
        /// Night mode, font scale, cutouts or colors may have changed.
        pub system_changed: fn(&mut gpui::App),
    }

    pub(crate) struct Assets(pub Box<dyn AssetSource>);

    impl AssetSource for Assets {
        fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
            self.0.load(path)
        }

        fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
            self.0.list(path)
        }
    }
}

/// Exports `Native.init`, which hands the process to [`init`]. `$app` is a function that returns
/// the [`App`].
#[macro_export]
macro_rules! entry {
    ($app:path) => {
        /// # Safety
        /// Only the JVM calls this, with a live environment and application context.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn Java_dev_appolon_homelab_Native_init(
            env: *mut ::std::ffi::c_void,
            _class: *mut ::std::ffi::c_void,
            context: *mut ::std::ffi::c_void,
            debuggable: bool,
        ) {
            // SAFETY: the JVM passes a live environment and context for the length of this call.
            unsafe { $crate::init(env, context, debuggable, $app) };
        }
    };
}
