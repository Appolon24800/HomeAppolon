# Migration from the Kotlin app

`engine::Engine::new` takes the old data over on the first start. The code is
`crates/engine/src/migrate.rs`. The old files are read and never changed or deleted.

## Paths

`Platform::files_dir()` is `Context.getFilesDir()`. Everything else is relative to its parent, the
app's data folder. `context.getDir("arr")` is `app_arr`, and `StorePaths` adds another `arr`.

| Old file | Holds |
| --- | --- |
| `app_arr/arr/arr_settings.preferences_pb` | Servers, global proxy, notification channels of each server |
| `app_arr/arr/secrets/arr_secrets_v1.key` | The file key, sealed by the Keystore key `arr_secrets` |
| `app_arr/arr/arr.db`, with `-wal` or `-journal` | Pending and failed changes, the notification switch |
| `files/datastore/homelab.preferences_pb` | Dashboard configuration, theme, favorites, Pocket ID address |
| `files/datastore/pocketid_accounts.preferences_pb` | Accounts, sealed by the Keystore key `homelab_account_store` |
| `files/arr_sync.preferences_pb` | The last interval of the background check |

The Android host has to keep both Keystore aliases, and `seal` and `open` have to work before
`Engine::new`. A sealed value is a 12 byte IV, the ciphertext and a 16 byte tag.

## New files

They are in `files/engine/`: `state.json` with its copy `state.copy`, `secrets.key` (the old key
file, copied), `cache.db`, `work.db` and `dashboard.yml`. Images are in `cache/images/`.

## Rules

- `state.json` is written last and holds `migrated: true`. A run that stops before that starts
  again. The queue has its own mark in `work.db`, so that a change which was already sent does not
  come back.
- A server that cannot be read is skipped. The others are kept.
- `ProxyConfig` with type `NONE` on a server means a direct connection. No proxy means the global one.
- Some queued Bazarr paths lack `api/`. They could never succeed, and the migration adds it.
- A queued body with `__SECRET__` cannot be sent. It goes to the review list with an explanation.
- Cached libraries are not taken over. The first look at a screen loads them again.

## Fixtures

`crates/engine/tests/fixtures/kotlin` was written on 2026-12-25 by the classes of `arr-data`
themselves: `DataStoreServerRegistry`, `GlobalSettings`, `KeystoreArrSecrets`, `QueuedAction` and
`EntitySql`, with invented values. `arr.db.json` lists the SQL that `SqliteEntityStore` runs, and
the test makes the database from it. The Keystore is replaced by the mask in
`tests/common/mod.rs`.
