//! What the crate puts in spans and logs, at every level: never a bot or app token, the signing
//! secret or a signature, what an OAuth exchange sends, or the path of a response URL or an upload
//! URL. Alone in its test binary, with one test, since `tracing` caches which callsites are on
//! across threads.

mod common;

use std::fmt;
use std::sync::{Arc, Mutex};

use laravel::http::client;
use laravel::testing::prelude::*;
use laravel_slack::{Slack, SlackClient, Upload};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Subscriber};
use tracing_subscriber::layer::{Context, Layer, SubscriberExt};

use common::*;

/// Every span and event, as `span|event target name field=value ...` lines.
#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<String>>>);

struct Fields(String);

impl Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.0.push_str(&format!(" {}={value:?}", field.name()));
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.push_str(&format!(" {}={value}", field.name()));
    }
}

impl<S: Subscriber> Layer<S> for Captured {
    fn on_new_span(&self, attributes: &Attributes<'_>, _id: &Id, _context: Context<'_, S>) {
        let mut fields = Fields(format!("span {}", attributes.metadata().name()));
        attributes.record(&mut fields);
        self.0.lock().unwrap().push(fields.0);
    }

    fn on_record(&self, _span: &Id, values: &Record<'_>, _context: Context<'_, S>) {
        let mut fields = Fields("record".to_owned());
        values.record(&mut fields);
        self.0.lock().unwrap().push(fields.0);
    }

    fn on_event(&self, event: &Event<'_>, _context: Context<'_, S>) {
        let mut fields = Fields(format!("event {}", event.metadata().level()));
        event.record(&mut fields);
        self.0.lock().unwrap().push(fields.0);
    }
}

#[laravel::test]
async fn no_token_secret_signature_oauth_exchange_or_secret_url_reaches_a_span_or_a_log_line() {
    let captured = Captured::default();
    let _subscriber =
        tracing::subscriber::set_default(tracing_subscriber::registry().with(captured.clone()));
    let app = configure_with(|slack| {
        handlers(slack);
        slack.token_store(MemoryStore::default());
    })
    .with_envs([
        ("SLACK_CLIENT_ID", "123.456"),
        ("SLACK_CLIENT_SECRET", "client-secret-value"),
        ("SLACK_APP_TOKEN", "xapp-1-secret-app-token"),
    ])
    .create();

    let mut signatures = Vec::new();
    app.scope(async || {
        let _http = client::fake()
            .with(
                "slack.com/api/oauth.v2.access",
                json!({ "ok": true, "access_token": "xoxb-installed-secret", "scope": "commands", "bot_user_id": "U0", "app_id": "A1", "team": { "id": "T1", "name": "Acme" } }),
            )
            .with("slack.com/api/chat.postMessage", json!({ "ok": false, "error": "invalid_auth" }))
            .with(
                "slack.com/api/files.getUploadURLExternal",
                json!({ "ok": true, "upload_url": "https://files.slack.com/upload/v1/secret-upload", "file_id": "F1" }),
            )
            .with("slack.com/api/*", slack_ok())
            .with("files.slack.com/*", 500)
            .with("hooks.slack.com/*", 500);

        // The install, and a refused exchange...
        let consent = app.get("/slack/install").await;
        let location = consent.header("location").unwrap().to_owned();
        let state = url::Url::parse(&location).unwrap().query_pairs().find(|(name, _)| name == "state").unwrap().1.into_owned();
        app.get(format!("/slack/oauth_redirect?code=oauth-code-secret&state={state}"))
            .with_cookies_from(&consent)
            .await
            .assert_redirect();

        // Requests with the installed token, one failing...
        for body in [command_form("/modal"), command_form("/report")] {
            let (timestamp, signature) = sign(&body, 0);
            signatures.push(signature.clone());
            app.post("/slack/events")
                .header("content-type", "application/x-www-form-urlencoded")
                .header("x-slack-request-timestamp", &timestamp)
                .header("x-slack-signature", &signature)
                .body(body)
                .await;
        }
        app.post("/slack/events")
            .header("x-slack-request-timestamp", "1")
            .header("x-slack-signature", "v0=forged-signature")
            .body("a")
            .await
            .assert_status(401);
        let slack = app.resolve::<Slack>().await;
        let client = slack.client_for(&laravel_slack::Workspace::team("T1")).await.unwrap();
        client.chat_post_message("C1", "hi").await.unwrap_err();
        SlackClient::new("xoxb-direct-secret").reactions_add("C1", "1.1", "eyes").await.unwrap();
        client.upload(Upload::new("report.csv", "day")).await.unwrap_err();
        app.command("slack:socket").await;
    })
    .await;

    let lines = captured.lines();
    let has = |needle: &str| lines.iter().any(|line| line.contains(needle));
    // The calls were traced...
    assert!(has("https://slack.com/api/oauth.v2.access"), "{lines:#?}");
    assert!(has("https://slack.com/api/views.open"), "{lines:#?}");
    assert!(has("https://hooks.slack.com"), "{lines:#?}");
    assert!(has("https://files.slack.com"), "{lines:#?}");
    for secret in [
        SECRET,
        "client-secret-value",
        "oauth-code-secret",
        "xoxb-installed-secret",
        "xoxb-direct-secret",
        "xapp-1-secret-app-token",
        "forged-signature",
        "secret-response",
        "secret-upload",
        &signatures[0][3..],
        &signatures[1][3..],
    ] {
        let leaks: Vec<_> = lines.iter().filter(|line| line.contains(secret)).collect();
        assert!(leaks.is_empty(), "{secret} leaked: {leaks:#?}");
    }
}

impl Captured {
    fn lines(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}

fn command_form(command: &str) -> String {
    serde_urlencoded::to_string([
        ("team_id", "T1"),
        ("channel_id", "C1"),
        ("user_id", "U1"),
        ("command", command),
        ("text", ""),
        ("response_url", RESPONSE_URL),
        ("trigger_id", "1.2.trigger"),
    ])
    .unwrap()
}
