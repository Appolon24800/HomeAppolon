# Design

How the parts fit together, and the rules for the code. The app replaced a Kotlin app of 17 modules
in December 2026, whose last commit is `12ce0fc`.

## Decisions

- Everything is Rust: network, storage, sync, logic and the interface. The interface is GPUI with
  `gpui-mobile`, the engine that Sonora ships on the same phones.
- Android only starts classes from a dex file, so `android/` holds a thin Kotlin shell: Activity,
  web view, jobs, receivers, widget, tile. A shell class forwards to Rust and decides nothing.
- The application ID stays `dev.appolon.homelab`, the launcher class `dev.appolon.homelab.MainActivity`,
  the signing key the same, minSdk 29. An update over the Kotlin app keeps servers, keys, favorites,
  accounts, pending changes and notification choices.
- No Google services and no telemetry.

## Crates

| Crate | Holds |
| --- | --- |
| `model` | The contract: `Backend`, `Client`, `Platform`, types |
| `api` | Typed requests and answers of the five apps. Depends on `model` only |
| `engine` | `Engine: Backend`, migration of the Kotlin app's data |
| `ui` | Theme, components, dashboard, all screens, in-memory demo backend |
| `android_host`, `android/` | JNI, `Platform` for Android, the shell, packaging, CI |
| `homelab` | Wiring and the desktop preview |

`ui` and `engine` never depend on each other.

## Rules for the code

- No `unwrap`, `expect` or panicking index on data from a server, disk or Android. A malformed
  record is skipped and the rest of the list shows.
- GPUI's thread never does I/O, decoding, sorting of a library or locking that can wait. Long lists
  are virtual (`uniform_list` or `list`).
- Every screen has these states: loading, content, empty, error with Retry, and stored content with a
  line that says it is old. A failed refresh never removes content.
- Every write shows its result. Destructive ones ask first. A second tap while one runs does nothing.
- An answer that arrives after the user moved on, switched server or edited the server is dropped.
- Secrets never reach a log, an error text, a notification, `Debug` output or the task switcher.
- Text comes from one place per crate, in English, short. No explanations nobody asked for.
- The dashboard takes its colors from Homer or Material You, and the components follow Material 3.
- Tests are fast, parallel and offline. Time-dependent code takes a clock.

## Build and look

- `scripts/check_rust.sh` runs format, clippy, tests and the Android check. It takes the build lock.
  Wrap any other Cargo or Gradle build in `flock ~/.cache/sonora-perf/build.lock nice -n 10`.
- `scripts/preview.sh out.png` draws the phone interface off screen on the desktop. Look at the file.
- `~/.cargo/bin` comes first in `PATH`. Gradle needs `JAVA_HOME=/usr/lib/jvm/java-21-openjdk`.
- Tests against real servers are ignored by default and read `local.arr-test.properties`, which Git
  ignores. They only send GET requests. Never print, copy or commit a value from it.
