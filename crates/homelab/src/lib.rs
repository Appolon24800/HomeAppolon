//! Puts the engine, the interface and the platform together. On Android this is the library the
//! Activity loads, on the desktop the preview binary uses the interface alone.

#[cfg(target_os = "android")]
android_host::entry!(android);

#[cfg(target_os = "android")]
fn android() -> android_host::App {
    android_host::App {
        // The interface brings its icons with it.
        assets: || Box::new(()),
        backend: |platform| Ok(engine::Engine::new(platform)?),
        init: |client, platform, cx| ui::init(ui::Services { client, platform }, cx),
        open: ui::open,
        open_link: ui::open_link,
        back: ui::back,
        back_gesture: ui::back_gesture,
        set_visible: ui::set_visible,
        system_changed: ui::system_changed,
    }
}
