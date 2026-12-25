# Pocket ID passkeys and domain association

The passkey button asks the user's passkey app, such as Bitwarden, through Android's Credential
Manager. It needs Android 14. Pocket ID accepts only its own HTTPS address as the origin, not the
origin of an Android app, so the app names that address as a browser does. It asks only for passkeys
of the host that is set as Pocket ID.

The passkey app decides whether it trusts the app with that. Bitwarden shows "Unrecognized browser"
once, and Trust adds the app to Settings, Autofill, Privileged apps. Tested on 2026-12-25 with
Bitwarden 2026.12.0 and Pocket ID 2.19.3. A passkey app without such a list, for example Google's,
refuses.

When no passkey app answers, the app starts a device-login request and opens its approval page in the
browser, and takes the session over once it is approved. The other-device button shows a QR code for
the same page.

## Domain association

The deployment serves the repository's `well-known/assetlinks.json` at
`https://auth.appolon.dev/.well-known/assetlinks.json`. It must return HTTP 200,
JSON content, and no redirect. The robots policy must permit `/.well-known/`.

The document associates `dev.appolon.homelab` with the domain through
`delegate_permission/common.get_login_creds`. It retains the existing signing
certificates and includes the certificate verified from this VM's APK.
A build signed by another key needs its SHA-256 certificate fingerprint added.

The current VM APK uses this SHA-256 certificate fingerprint:

```text
7B:61:5D:A8:52:CE:D7:4F:E3:1C:41:E8:0F:F0:4C:66:F8:78:DE:D3:AD:73:98:42:87:80:46:DD:62:D9:90:87
```

Use `apksigner verify --print-certs app-release.apk` to inspect another build.
A signing certificate is public. Never publish the signing key or its password.

## Deployment verification

The November 16, 2026 deployment through pc-appolon passed the Nginx syntax
checks before reload. The public endpoint returned HTTP 200 with
`application/json`, no redirect, the expected package, and all three certificate
fingerprints. The deployment also added the narrow robots exception and updated
`SERVER.md` on the NAS. Backups are under the Nginx Proxy Manager data directory.

This association does not create a passkey or authenticate an account. A complete
login requires approval by the account owner. The emulator has no registered
user passkey, so successful authentication still needs the user's authenticator
or approval from a signed-in device.
