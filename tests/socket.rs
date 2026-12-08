//! `slack:socket` against a local WebSocket server that speaks Socket Mode: the hello, an envelope
//! of each kind, their acknowledgments, and the disconnect that ends the command.

mod common;

use std::collections::BTreeMap;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use laravel::http::client;
use laravel::slack::{self, Button, Interaction, Message};
use laravel::testing::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message as Frame;

use common::*;

#[derive(Serialize, Deserialize)]
struct Acknowledge {
    incident: u64,
}

#[slack::action(name = "tests.socket.acknowledge")]
impl Acknowledge {
    async fn handle(self, interaction: &Interaction) -> laravel::Result<()> {
        interaction
            .reply(format!("Incident #{} acknowledged", self.incident))
            .await
    }
}

/// What Slack sends after its hello: one envelope of each kind.
fn envelopes() -> Vec<Value> {
    let button = serde_json::to_value(
        Message::new("Incident").actions([Button::action("Ack", Acknowledge { incident: 7 })]),
    )
    .unwrap()["blocks"][0]["elements"][0]
        .clone();
    vec![
        json!({
            "envelope_id": "event",
            "type": "events_api",
            "accepts_response_payload": false,
            "retry_attempt": 0,
            "retry_reason": "",
            "payload": envelope("EvSocket", "T1", json!({ "type": "app_mention", "user": "U1", "text": "hi", "ts": "1.1", "channel": "C1" })),
        }),
        json!({
            "envelope_id": "command",
            "type": "slash_commands",
            "accepts_response_payload": true,
            "payload": {
                "token": "t", "team_id": "T1", "team_domain": "acme", "channel_id": "C1", "channel_name": "ops",
                "user_id": "U1", "user_name": "taylor", "command": "/deploy", "text": "api", "api_app_id": "A1",
                "is_enterprise_install": "false", "response_url": RESPONSE_URL, "trigger_id": "1.2.trigger",
            },
        }),
        json!({
            "envelope_id": "submission",
            "type": "interactive",
            "accepts_response_payload": true,
            "payload": {
                "type": "view_submission",
                "team": { "id": "T1" },
                "user": { "id": "U1", "team_id": "T1" },
                "view": {
                    "id": "V1",
                    "callback_id": "deploy",
                    "private_metadata": "",
                    "state": { "values": { "service": { "service": { "type": "static_select", "selected_option": null } } } },
                },
            },
        }),
        json!({
            "envelope_id": "button",
            "type": "interactive",
            "accepts_response_payload": false,
            "payload": {
                "type": "block_actions",
                "team": { "id": "T1" },
                "user": { "id": "U1", "team_id": "T1" },
                "container": { "type": "message", "channel_id": "C1", "message_ts": "1.2" },
                "response_url": "https://hooks.slack.com/actions/T1/1/secret",
                "actions": [{ "type": "button", "action_id": button["action_id"], "value": button["value"], "block_id": "b1" }],
            },
        }),
    ]
}

/// Serve one connection as Slack does, and return the acknowledgments, by envelope ID.
async fn serve(listener: TcpListener) -> BTreeMap<String, Value> {
    let (stream, _) = listener.accept().await.unwrap();
    let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
    let hello = json!({ "type": "hello", "num_connections": 1, "connection_info": { "app_id": "A1" }, "debug_info": { "approximate_connection_time": 18060 } });
    socket.send(Frame::text(hello.to_string())).await.unwrap();
    let envelopes = envelopes();
    for envelope in &envelopes {
        socket
            .send(Frame::text(envelope.to_string()))
            .await
            .unwrap();
    }

    let mut acks = BTreeMap::new();
    while acks.len() < envelopes.len() {
        let Some(Ok(Frame::Text(ack))) = socket.next().await else {
            panic!("the connection ended before every envelope was acknowledged: {acks:?}");
        };
        let ack: Value = serde_json::from_str(&ack).unwrap();
        acks.insert(ack["envelope_id"].as_str().unwrap().to_owned(), ack);
    }
    let disconnect = json!({ "type": "disconnect", "reason": "link_disabled", "debug_info": { "host": "wss-111.slack.com" } });
    socket
        .send(Frame::text(disconnect.to_string()))
        .await
        .unwrap();

    acks
}

#[laravel::test]
async fn socket_mode_feeds_the_same_handlers_and_acknowledges_each_envelope() {
    let app = configure()
        .with_env("SLACK_APP_TOKEN", "xapp-1-A1-test")
        .create();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}/link/?ticket=1", listener.local_addr().unwrap());
    app.scope(async || {
        let server = tokio::spawn(serve(listener));
        let http = client::fake()
            .with("slack.com/api/apps.connections.open", json!({ "ok": true, "url": url }))
            .with("slack.com/api/*", slack_ok())
            .with("hooks.slack.com/*", client::response().body("ok"))
            .prevent_stray_requests();

        tokio::time::timeout(Duration::from_secs(20), app.command("slack:socket"))
            .await
            .expect("slack:socket ends when Socket Mode is turned off")
            .assert_successful()
            .assert_error_output_contains("Socket Mode was turned off");
        let acks = server.await.unwrap();

        assert_eq!(acks["event"], json!({ "envelope_id": "event" }));
        assert_eq!(
            acks["command"],
            json!({ "envelope_id": "command", "payload": { "text": "Deploying api", "response_type": "in_channel" } })
        );
        assert_eq!(acks["submission"]["payload"]["response_action"], "errors");
        assert!(acks["submission"]["payload"]["errors"]["service"].is_string());
        assert_eq!(acks["button"], json!({ "envelope_id": "button" }));

        let sent = http.sent();
        let opened = &sent[0];
        assert_eq!(opened.url(), "https://slack.com/api/apps.connections.open");
        assert_eq!(opened.header("authorization"), Some("Bearer xapp-1-A1-test"));
        let rest: Vec<(&str, Value)> = sent[1..].iter().map(|request| (request.url(), body(request))).collect();
        assert!(rest.contains(&(
            "https://slack.com/api/reactions.add",
            json!({ "channel": "C1", "timestamp": "1.1", "name": "eyes" })
        )));
        assert!(rest.contains(&(
            "https://hooks.slack.com/actions/T1/1/secret",
            json!({ "text": "Incident #7 acknowledged", "response_type": "ephemeral", "replace_original": false })
        )));
        assert_eq!(rest.len(), 2, "{rest:?}");
    })
    .await;
}

#[laravel::test]
async fn socket_mode_needs_an_app_level_token() {
    for token in ["", "xoxb-not-an-app-token"] {
        let app = configure().with_env("SLACK_APP_TOKEN", token).create();
        app.command("slack:socket").await.assert_failed();
    }
}
