# Changelog

## 0.5.0

- Supports `laravel-rust` 0.7.0, which it now requires. For `laravel-rust` 0.5, stay on 0.4.
- No changes to the crate's API: the breaking changes in 0.6.0 and 0.7.0 don't touch it.

## 0.4.0

- Supports `laravel-rust` 0.5.0, which it now requires. For `laravel-rust` 0.4, stay on 0.3.
- No changes to the crate's API: 0.5.0's breaking changes (job dispatch returning an `Option`, `retry_on_lost_connection` removed, new `App` fields) don't touch it. The one job dispatch, `.dispatch().await.map(drop)`, ignores the value. The `database` feature's writes are `DELETE`s and a delete-then-insert inside a transaction, so a repeat after a dropped connection changes nothing.

## 0.3.0

- Supports `laravel-rust` 0.4.0, which it now requires. For `laravel-rust` 0.3, stay on 0.2.
- No changes to the crate's API: 0.4.0's breaking changes don't touch it. The README's and the demo's `#[validate]` examples now pass `one_of` an array, as 0.4.0 requires.
- Added the packages.atomesh.io page as the crate's homepage on crates.io.

## 0.2.1

- Reorganized the source into folders and rewrote the README; no API changes.

## 0.2.0

- Requires `laravel-rust` 0.3.0. Stay on 0.1.x for `laravel-rust` 0.2.
- The `database` feature's migration runs on 0.3.0's drivers, which replaced sqlx: it takes `laravel::db::Transaction`, which was `AnyTransaction`. The `slack_installations` table is unchanged.
- Replies to a response URL and file uploads use the HTTP client's new `redact_url`, so their spans and debug logs keep only `https://hooks.slack.com` or `https://files.slack.com`, not the secret path.
- The events URL stays outside the `web` group, so Slack's requests never get 0.3.0's `403` `TokenMismatch` for a missing CSRF token. A test now checks it.
- No change to the crate's public API.

## 0.1.0

- First release, for `laravel-rust` 0.2.0.
