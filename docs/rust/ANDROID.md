# The Android host

`android/` is a Gradle project of its own with a thin Kotlin shell. `crates/android_host` is the
only crate that uses JNI. The shell shows what Android demands classes for, and Rust decides.

## Parts

| Kotlin | Rust | What |
| --- | --- | --- |
| `Native.kt` | `exports.rs` | Everything Kotlin calls. The names must match |
| `Host.kt` | `java.rs` | Everything Rust calls. Each function works without an Activity or does nothing |
| `MainActivity.kt`, `Back.kt`, `InsetsHost.kt`, `SurfaceHost.kt`, `KeyboardHost.kt` | `interface.rs` | The window, touches, keys, links, back and its preview |
| `WebPane.kt`, `Cookies.kt`, `KeyFinder.kt` | `background.rs`, `web.rs` | The in-app browser, the session, the search for an API key |
| `Checks.kt` | `background.rs` | Background checks |
| `Glance.kt`, `HomeWidget.kt`, `DownloadsTile.kt` | `glance.rs` | Widget, tile and launcher shortcuts, from `files/glance.json` |
| `Notices.kt` | `platform.rs` | Notifications, their channels and buttons |
| `Prompts.kt`, `ScanActivity.kt` | `answers.rs`, `qr.rs` | What waits for the user: permission, file, code, screen lock |
| `Passkeys.kt` | `platform.rs` | The sheet of the passkey app, for the sign-in to Pocket ID |
| `Lock.kt` | `process.rs` | The app lock, over every screen and the task switcher |
| `Secrets.kt` | `platform.rs` | The two Keystore keys of the Kotlin app |

`crates/homelab/src/lib.rs` names the engine and the interface for the host.

## Rules

- The widget, the tile and the shortcuts start this process too. `HomelabApp` loads no native code,
  so they stay cheap. `Native.start` loads it for the Activity, a job and a notification's button.
- The engine is made once per process, on a worker (`process::client`).
- GPUI lives as long as the process. A new Activity only brings a new surface.
- A panic on GPUI's thread ends the process, because the screen would never answer again. A panic
  anywhere else ends the work it was in.
- "The key is gone" makes the engine forget every API key. `Secrets.open` says it only when Android
  is clear about it. A Keystore that fails is asked again for two seconds, then the start goes on
  and the next one tries again.
- Two job numbers take turns, and each run plans a successor in 6 hours before it starts. After two
  runs that never ended, checks pause for a day.
- A link or shared text is forwarded once: never from a recreated Activity, never from Recents.
- An exception is logged by its class name only. Its text can hold an address.
- GPUI does not say what a field takes. `Platform::number_keyboard` does, when a field gets the
  focus, and `KeyboardHost` then shows number keys.
- The emulator's own graphics driver keeps about 5 MB for each thread that ever used it, so memory
  measured there grows while posters load. `am dumpheap -n` shows whose memory it is.

## Links

`https://home.appolon.dev/...`, `homelab://arr/server/<id>`, `homelab://arr/add?app=&url=&apikey=`,
`homelab://arr/queue`, `homelab://arr/calendar`, `homelab://arr/settings`,
`homelab://arr/share?text=<encoded>`, and a service's own URL from a shortcut.

## Build

```sh
scripts/android.py install --target x86_64-linux-android --serial emulator-5554
HOMELAB_KEYS=~/Projects/HomeAppolon/keystore scripts/android.py build --release --version-code 32
```

Without `--release` the app is `dev.appolon.homelab.dev`, which lives beside the real one. The
Rust code is optimized in both. The APK carries the library compressed, and Android unpacks the one
for the phone's processor. The symbols are in `android/app/build/symbols/<variant>`. For a crash:

```sh
llvm-symbolizer --obj=libhomelab.so.dbg <address>
```

## Test

- `adb shell cmd jobscheduler run -f dev.appolon.homelab.dev 101` runs a check now (or `102`).
- `adb shell "stop keystore2; am start ...; sleep 1; start keystore2"` takes the Keystore away.
- Update test: install the published APK, add servers of a local fixture, go
  offline, change something, then install the new release with a higher version code.
