# HomeAppolon

A dashboard for [home.appolon.dev](https://home.appolon.dev) and a native client for Radarr, Sonarr,
Lidarr, Prowlarr and Bazarr, for 64-bit ARM devices with Android 10 or later. It is written in Rust, with
[GPUI](https://www.gpui.rs) for the interface.

## What it does

- Shows the services, links and banner of a [Homer](https://github.com/bastienwirtz/homer)
  configuration. The last one is kept for when there is no connection.
- Opens the five apps in native pages that talk to their API. Every other service opens in a web view
  inside the app.
- Keeps what it loaded, so libraries open offline. Changes made offline wait and are sent in order.
  One that may already have reached the server is shown for review instead of being sent twice.
- Searches the libraries of all servers at once.
- Updates live while a server is on screen, and checks in the background for notifications, without
  Google services.
- Renews an ended sign-in in front of a server and reads its API key again when it changed. It asks
  for a passkey only when Pocket ID has no session either.
- Signs in to Pocket ID with a passkey from Bitwarden or another passkey app, with a code, or on
  another device.
- Reaches servers through an HTTP or SOCKS5 proxy or Orbot, and can pin a self-signed certificate.
- Has a home screen widget, a quick settings tile, launcher shortcuts for favorites, a share target,
  and an app lock.

API keys and passwords are encrypted with a key from the Android Keystore.

## Install

Add `https://github.com/Appolon24800/HomeAppolon` to
[Obtainium](https://github.com/ImranR98/Obtainium), or take the APK of the
[latest release](https://github.com/Appolon24800/HomeAppolon/releases/latest). All releases have the
same signing key. An update from the Kotlin app, up to 1.0.30, keeps servers, favorites, accounts and
waiting changes.

## Add a server

Tap its service on the dashboard, or open Servers and tap the plus. Enter the address with its path,
such as `http://nas:7878` or `https://example.org/radarr`, and the API key, which each app shows under
Settings, General. The key can also be scanned from a QR code.

## Build

It needs the Rust toolchain of `rust-toolchain.toml`, JDK 21, and the Android SDK with NDK
28.2.13676358.

```sh
scripts/check_rust.sh                       # format, lints and tests
cargo run -p homelab                        # the phone interface in a window, with invented data
scripts/android.py install                  # a test app, dev.appolon.homelab.dev, on a device
scripts/android.py build --release          # signed when keystore/ holds the key
```

| Folder | Holds |
| --- | --- |
| `crates/model` | What the other crates agree on |
| `crates/api` | Requests and answers of the five apps |
| `crates/engine` | Network, storage, offline queue, live updates, accounts |
| `crates/ui` | The interface |
| `crates/android_host`, `android` | The Android side: JNI and a thin Kotlin shell |
| `crates/homelab` | Puts them together |

[docs/rust](docs/rust) describes each part, and [docs/PAGES.md](docs/PAGES.md)
lists the pages.

## Release

A push to `main` builds a signed APK and publishes it as `1.0.<run number>` with its checksum and
native symbols, and as the image `ghcr.io/appolon24800/homeappolon-release`. The version code is the
run number plus one. The workflow needs the secrets `ANDROID_KEYSTORE_BASE64`,
`ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS` and `ANDROID_KEY_PASSWORD`. Never replace the key:
Android refuses an update signed with another one.
