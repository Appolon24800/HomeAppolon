//! The functions of `Native.kt`. Android calls most of them on its main thread, so they only pass
//! things on. No panic may cross into Java, where it would end the process.

use std::cell::RefCell;
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Instant;

use gpui::AppLifecyclePhase;
use gpui_mobile::android::host::{self, Pointer};
use gpui_mobile::android::{event_instant, jni as gpui_jni, refresh_instant};
use jni::errors::{Error, LogErrorAndDefault};
use jni::objects::{JByteArray, JClass, JFloatArray, JObject, JString};
use jni::sys::{jboolean, jfloat, jint, jlong};
use jni::{Env, EnvUnowned};
use model::BackGesture;
use ndk::native_window::NativeWindow;

use crate::interface::{self, Signal, send};
use crate::java::MotionEvent;
use crate::{App, answers, background, platform, process, qr};

/// The entry `android-activity` links against. This app never starts through a `NativeActivity`,
/// but the library does not load without the symbol.
#[unsafe(no_mangle)]
extern "C" fn android_main(_app: *mut c_void) {}

/// Takes the process over. See [`crate::entry!`].
///
/// # Safety
/// `env` and `context` must be the live JNI environment and application context of this call.
pub unsafe fn init(env: *mut c_void, context: *mut c_void, debuggable: bool, app: fn() -> App) {
    // SAFETY: the caller passes the live environment of this native call.
    let mut env = unsafe { EnvUnowned::from_raw(env.cast()) };
    // An error goes to Java as an exception here: `Native.start` answers it.
    env.with_env(|env| -> Result<(), Error> {
        // SAFETY: `context` is a live local reference for the length of this native call.
        let context = unsafe { JObject::from_raw(env, context.cast()) };
        process::begin(env, &context, debuggable, app())
    })
    .resolve::<jni::errors::ThrowRuntimeExAndDefault>();
}

fn guard(work: impl FnOnce()) {
    catch_unwind(AssertUnwindSafe(work)).ok();
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_appolon_homelab_Native_check(
    _env: EnvUnowned,
    _class: JClass,
    job: jint,
) {
    guard(|| background::check(job));
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_appolon_homelab_Native_stopCheck(_env: EnvUnowned, _class: JClass) {
    guard(background::stop_check);
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_appolon_homelab_Native_mute<'a>(
    mut env: EnvUnowned<'a>,
    _class: JClass<'a>,
    channel: JString<'a>,
    link: JString<'a>,
) -> jboolean {
    env.with_env(|env| -> Result<jboolean, Error> {
        let channel = channel.try_to_string(env)?;
        let link = link.try_to_string(env)?;
        Ok(background::mute(&channel, &link))
    })
    .resolve::<LogErrorAndDefault>()
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_appolon_homelab_Native_answer<'a>(
    mut env: EnvUnowned<'a>,
    _class: JClass<'a>,
    token: jlong,
    value: JString<'a>,
) {
    env.with_env(|env| -> Result<(), Error> {
        let value = match value.is_null() {
            true => None,
            false => Some(value.try_to_string(env)?),
        };
        answers::answer(token, value);
        Ok(())
    })
    .resolve::<LogErrorAndDefault>();
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_appolon_homelab_Native_webSignedIn(_env: EnvUnowned, _class: JClass) {
    guard(background::web_signed_in);
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_appolon_homelab_Native_readQr<'a>(
    mut env: EnvUnowned<'a>,
    _class: JClass<'a>,
    luma: JByteArray<'a>,
    width: jint,
    height: jint,
    stride: jint,
) -> JString<'a> {
    env.with_env(|env| -> Result<JString<'a>, Error> {
        let luma = env.convert_byte_array(&luma)?;
        let size = |value: jint| usize::try_from(value).unwrap_or(0);
        match qr::read(&luma, size(width), size(height), size(stride)) {
            Some(text) => env.new_string(text),
            None => Ok(JString::default()),
        }
    })
    .resolve::<LogErrorAndDefault>()
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_appolon_homelab_Native_connectivity(
    _env: EnvUnowned,
    _class: JClass,
    online: jboolean,
) {
    guard(|| platform::connectivity(online));
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_appolon_homelab_Native_trimMemory(
    _env: EnvUnowned,
    _class: JClass,
    level: jint,
) {
    guard(|| host::trim_memory(u32::try_from(level).unwrap_or(0)));
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_appolon_homelab_Native_attach<'a>(
    mut env: EnvUnowned<'a>,
    _class: JClass<'a>,
    activity: JObject<'a>,
) {
    env.with_env(|env| -> Result<(), Error> {
        if let Err(error) = gpui_jni::set_host_activity(env, &activity) {
            log::error!("exports: cannot keep the Activity: {error}");
        }
        interface::start();
        Ok(())
    })
    .resolve::<LogErrorAndDefault>();
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_appolon_homelab_Native_resumed(_env: EnvUnowned, _class: JClass) {
    guard(host::resumed);
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_appolon_homelab_Native_paused(_env: EnvUnowned, _class: JClass) {
    guard(host::paused);
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_appolon_homelab_Native_visible(
    _env: EnvUnowned,
    _class: JClass,
    visible: jboolean,
) {
    guard(|| {
        host::lifecycle(match visible {
            true => AppLifecyclePhase::Foreground,
            false => AppLifecyclePhase::Background,
        });
        send(Signal::Visible(visible));
    });
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_appolon_homelab_Native_destroyed(_env: EnvUnowned, _class: JClass) {
    guard(|| host::lifecycle(AppLifecyclePhase::Disconnected));
}

/// # Safety
/// Only the JVM calls this, with a live environment and surface.
#[unsafe(no_mangle)]
unsafe extern "system" fn Java_dev_appolon_homelab_Native_surfaceCreated(
    env: *mut c_void,
    _class: *mut c_void,
    surface: *mut c_void,
    density: jfloat,
) {
    // SAFETY: the JVM passes a live environment and surface for the length of this call.
    let window = unsafe { NativeWindow::from_surface(env.cast(), surface.cast()) };
    guard(|| match window {
        Some(window) => host::surface_created(window, density),
        None => log::error!("exports: the surface has no native window"),
    });
}

/// Blocks until GPUI let go of the surface, because Android frees it right after.
#[unsafe(no_mangle)]
extern "system" fn Java_dev_appolon_homelab_Native_surfaceDestroyed(
    _env: EnvUnowned,
    _class: JClass,
) {
    guard(host::surface_destroyed);
}

const ACTION_DOWN: u32 = 0;
const ACTION_UP: u32 = 1;
const ACTION_CANCEL: u32 = 3;
const ACTION_POINTER_DOWN: u32 = 5;
const ACTION_POINTER_UP: u32 = 6;

thread_local! {
    // Clippy does not see that this is const already.
    #[allow(clippy::missing_const_for_thread_local)]
    /// The fingers that are down, on Android's main thread.
    static FINGERS: RefCell<Vec<Pointer>> = const { RefCell::new(Vec::new()) };
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_appolon_homelab_Native_motion<'a>(
    mut env: EnvUnowned<'a>,
    _class: JClass<'a>,
    event: MotionEvent<'a>,
    nanos: jlong,
) -> jboolean {
    env.with_env(|env| -> Result<jboolean, Error> {
        let time = event_instant(nanos);
        let action = event.get_action_masked(env)?.max(0).cast_unsigned();
        let index = usize::try_from(event.get_action_index(env)?).unwrap_or(0);
        let pointers = (0..event.get_pointer_count(env)?)
            .map(|index| pointer(&event, env, index))
            .collect::<Result<Vec<_>, _>>()?;
        let again = action == ACTION_POINTER_DOWN
            && pointers.get(index).is_some_and(|new| {
                FINGERS.with_borrow(|fingers| fingers.iter().any(|old| old.id == new.id))
            });
        if action == ACTION_DOWN || again {
            cancel_touches();
        }
        FINGERS.with_borrow_mut(|fingers| {
            fingers.clear();
            if !matches!(action, ACTION_UP | ACTION_CANCEL) {
                let left = pointers
                    .iter()
                    .enumerate()
                    .filter(|(at, _)| action != ACTION_POINTER_UP || *at != index);
                fingers.extend(left.map(|(_, pointer)| *pointer));
            }
        });
        Ok(host::motion_event(action, index, &pointers, time))
    })
    .resolve::<LogErrorAndDefault>()
}

fn pointer(event: &MotionEvent<'_>, env: &mut Env<'_>, index: jint) -> Result<Pointer, Error> {
    Ok(Pointer {
        id: event.get_pointer_id(env, index)?,
        x: event.get_x(env, index)?,
        y: event.get_y(env, index)?,
    })
}

/// Ends a gesture that Android took over without saying so, as it does for the back swipe. GPUI
/// would wait for that finger and ignore every later tap.
fn cancel_touches() {
    let fingers = FINGERS.with_borrow_mut(std::mem::take);
    if !fingers.is_empty() {
        host::motion_event(ACTION_CANCEL, 0, &fingers, Instant::now());
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_appolon_homelab_Native_cancelTouches(_env: EnvUnowned, _class: JClass) {
    guard(cancel_touches);
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_appolon_homelab_Native_key(
    _env: EnvUnowned,
    _class: JClass,
    code: jint,
    action: jint,
    meta: jint,
) {
    guard(|| {
        if action == 0 {
            gpui::wake_gpu();
        }
        host::key(code, action, meta);
    });
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_appolon_homelab_Native_ime<'a>(
    mut env: EnvUnowned<'a>,
    _class: JClass<'a>,
    session: jlong,
    kind: jint,
    text: JString<'a>,
    start: jint,
    end: jint,
) {
    env.with_env(|env| -> Result<(), Error> {
        let text = text.try_to_string(env)?;
        host::ime_event(
            u64::try_from(session).unwrap_or(0),
            kind,
            text,
            usize::try_from(start).unwrap_or(0),
            usize::try_from(end).unwrap_or(0),
        );
        Ok(())
    })
    .resolve::<LogErrorAndDefault>();
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
extern "system" fn Java_dev_appolon_homelab_Native_insets<'a>(
    mut env: EnvUnowned<'a>,
    _class: JClass<'a>,
    left: jint,
    top: jint,
    right: jint,
    bottom: jint,
    ime_left: jint,
    ime_top: jint,
    ime_right: jint,
    ime_bottom: jint,
    cutouts: JFloatArray<'a>,
) {
    env.with_env(|env| -> Result<(), Error> {
        let mut values = vec![0.; cutouts.len(env)?];
        cutouts.get_region(env, 0, &mut values)?;
        let (cutouts, _) = values.as_chunks::<4>();
        host::set_insets(
            (left, top, right, bottom),
            (ime_left, ime_top, ime_right, ime_bottom),
        );
        interface::update_system(|system| {
            let changed = system.cutouts != cutouts;
            system.cutouts = cutouts.to_vec();
            changed
        });
        Ok(())
    })
    .resolve::<LogErrorAndDefault>();
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_appolon_homelab_Native_systemChanged(
    _env: EnvUnowned,
    _class: JClass,
    dark: jboolean,
    font_scale: jfloat,
) {
    guard(|| {
        interface::update_system(|system| {
            system.dark = dark;
            system.font_scale = match font_scale.is_finite() && font_scale > 0. {
                true => font_scale,
                false => 1.,
            };
            // The wallpaper's colors change without any other value.
            true
        });
    });
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_appolon_homelab_Native_openLink<'a>(
    mut env: EnvUnowned<'a>,
    _class: JClass<'a>,
    link: JString<'a>,
) {
    env.with_env(|env| -> Result<(), Error> {
        send(Signal::Link(link.try_to_string(env)?));
        Ok(())
    })
    .resolve::<LogErrorAndDefault>();
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_appolon_homelab_Native_back(_env: EnvUnowned, _class: JClass) {
    guard(|| {
        // The first frame of the page that slides out would wait for the GPU to wake.
        gpui::wake_gpu();
        send(Signal::Back);
    });
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_appolon_homelab_Native_backGesture(
    _env: EnvUnowned,
    _class: JClass,
    step: jint,
    right: jboolean,
    progress: jfloat,
    millis: jlong,
) {
    guard(|| {
        send(Signal::Gesture(match step {
            0 => {
                gpui::wake_gpu();
                cancel_touches();
                BackGesture::Started { right_edge: right }
            }
            1 => BackGesture::Moved {
                progress: progress.clamp(0., 1.),
                time: refresh_instant(millis),
            },
            _ => BackGesture::Cancelled,
        }));
    });
}
