//! Slack's `v0` request signatures, as `laravel::slack::interactions` checks them. The framework's
//! check is private (`laravel-rust-notifications` 0.2.0, `src/slack/interaction.rs`, `fn verify`),
//! and so is its HMAC helper, `laravel_core::crypt::hmac`, which the `laravel` facade doesn't
//! re-export, so this mirrors both: the same headers, the same five minutes, the same `401`s.

use std::time::Duration;

use hmac::{Hmac, KeyInit, Mac};
use laravel::axum::http::HeaderMap;
use sha2::Sha256;

/// How far a request's timestamp may be from the application's clock.
const SKEW: Duration = Duration::from_secs(5 * 60);

/// The signing secret, `SLACK_SIGNING_SECRET`, which may not be empty, since anyone can sign with
/// an empty secret.
pub(crate) fn secret() -> laravel::Result<String> {
    laravel::config()
        .slack
        .signing_secret
        .clone()
        .filter(|secret| !secret.is_empty())
        .ok_or_else(|| {
            laravel::Error::msg("Slack requests need a signing secret; set `SLACK_SIGNING_SECRET`")
        })
}

/// Check that Slack signed `body` with `secret` within the last five minutes.
pub(crate) fn verify(secret: &str, headers: &HeaderMap, body: &[u8]) -> laravel::Result<()> {
    let unsigned = || laravel::abort_with(401, "the request isn't signed by Slack");
    let header = |name| headers.get(name).and_then(|value| value.to_str().ok());
    let timestamp = header("x-slack-request-timestamp").ok_or_else(unsigned)?;
    let seconds: i64 = timestamp.parse().map_err(|_| unsigned())?;
    let now = laravel::now().timestamp().as_second();
    if now.abs_diff(seconds) > SKEW.as_secs() {
        return Err(laravel::abort_with(
            401,
            "the Slack request is more than five minutes old",
        ));
    }
    let signature = header("x-slack-signature")
        .and_then(|signature| signature.strip_prefix("v0="))
        .and_then(|signature| hex::decode(signature).ok())
        .ok_or_else(unsigned)?;

    mac(secret, timestamp, body)
        .verify_slice(&signature)
        .map_err(|_| unsigned())
}

/// The `X-Slack-Signature` of `body` sent at `timestamp`.
pub(crate) fn sign(secret: &str, timestamp: &str, body: &[u8]) -> String {
    format!(
        "v0={}",
        hex::encode(mac(secret, timestamp, body).finalize().into_bytes())
    )
}

fn mac(secret: &str, timestamp: &str, body: &[u8]) -> Hmac<Sha256> {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC accepts keys of any length");
    mac.update(b"v0:");
    mac.update(timestamp.as_bytes());
    mac.update(b":");
    mac.update(body);
    mac
}

#[cfg(test)]
mod tests {
    use laravel::Application;
    use laravel::config::Env;
    use laravel::time::Timestamp;

    use super::*;

    // Slack's own example, from "Verifying requests from Slack".
    const SECRET: &str = "8f742231b10e8888abcd99yyyzzz85a5";
    const TIMESTAMP: &str = "1531420618";
    const BODY: &str = "token=xyzz0WbapA4vBCDEFasx0q6G&team_id=T1DC2JH3J&team_domain=testteamnow&channel_id=G8PSS9T3V&channel_name=foobar&user_id=U2CERLKJA&user_name=roadrunner&command=%2Fwebhook-collect&text=&response_url=https%3A%2F%2Fhooks.slack.com%2Fcommands%2FT1DC2JH3J%2F397700885554%2F96rGlfmibIGlgcZRskXaIFfN&trigger_id=398738663015.47445629121.803a0bc887a14d10d2c447fce8b6703c";
    const SIGNATURE: &str = "v0=a2114d57b48eac39b9ad189dd8316235a7b4a8d21a10bd27519666489c69b503";

    fn headers(timestamp: &str, signature: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert("x-slack-request-timestamp", timestamp.parse().unwrap());
        headers.insert("x-slack-signature", signature.parse().unwrap());
        headers
    }

    fn status(result: laravel::Result<()>) -> Option<u16> {
        result.err().map(|error| error.status().as_u16())
    }

    #[test]
    fn signs_as_slacks_example_does() {
        assert_eq!(sign(SECRET, TIMESTAMP, BODY.as_bytes()), SIGNATURE);
    }

    #[tokio::test]
    async fn accepts_slacks_signature_within_five_minutes_of_its_timestamp() {
        let app = Application::configure()
            .replace_env(Env::default())
            .create();
        app.scope(async || {
            let check = || verify(SECRET, &headers(TIMESTAMP, SIGNATURE), BODY.as_bytes());

            for (offset, accepted) in [
                (0, true),
                (300, true),
                (-300, true),
                (301, false),
                (-301, false),
            ] {
                app.travel_to(Timestamp::from_second(1_531_420_618 + offset).unwrap());
                assert_eq!(status(check()), (!accepted).then_some(401), "{offset}s");
            }
        })
        .await;
    }

    #[tokio::test]
    async fn refuses_other_secrets_bodies_and_headers() {
        let app = Application::configure()
            .replace_env(Env::default())
            .create();
        app.scope(async || {
            app.travel_to(Timestamp::from_second(1_531_420_618).unwrap());

            let refused = [
                verify(
                    "another-secret",
                    &headers(TIMESTAMP, SIGNATURE),
                    BODY.as_bytes(),
                ),
                verify(SECRET, &headers(TIMESTAMP, SIGNATURE), b"token=forged"),
                verify(SECRET, &headers("1531420619", SIGNATURE), BODY.as_bytes()),
                verify(
                    SECRET,
                    &headers(TIMESTAMP, &SIGNATURE[3..]),
                    BODY.as_bytes(),
                ),
                verify(SECRET, &headers(TIMESTAMP, "v0=not-hex"), BODY.as_bytes()),
                verify(SECRET, &headers("yesterday", SIGNATURE), BODY.as_bytes()),
                verify(SECRET, &HeaderMap::new(), BODY.as_bytes()),
            ];
            for result in refused {
                assert_eq!(status(result), Some(401));
            }
        })
        .await;
    }
}
