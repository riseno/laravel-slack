# Changelog

## Unreleased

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
