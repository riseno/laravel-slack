//! Laravel's own `Button::action` buttons and `slack::interactions` in the same app: their clicks
//! still run their `#[slack::action]`, through the crate's request URL and through the
//! framework's own route.

mod common;

use laravel::routing::Router;
use laravel::slack::{self, Button, Interaction, Message, Select};
use laravel::testing::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use common::*;

#[derive(Serialize, Deserialize)]
struct Refund {
    invoice: u64,
}

#[slack::action(name = "tests.builtin.refund")]
impl Refund {
    async fn handle(self, interaction: &Interaction) -> laravel::Result<()> {
        interaction
            .update(slack::markdown!(
                "Invoice #{} refunded by {}",
                self.invoice,
                slack::mention(interaction.user_id())
            ))
            .await
    }
}

#[derive(Serialize, Deserialize)]
struct Priority {
    level: u8,
}

#[slack::action(name = "tests.builtin.priority")]
impl Priority {
    async fn handle(self, interaction: &Interaction) -> laravel::Result<()> {
        interaction.reply(format!("Priority {}", self.level)).await
    }
}

fn create_with_builtin_route() -> Application {
    configure()
        .with_routing(|routing, _| {
            routing.api(|route: &mut Router| {
                route.post("/slack/interactions", slack::interactions);
            });
        })
        .create()
}

/// The elements of a message with a Laravel button and menu, as Slack receives them.
fn elements() -> Vec<Value> {
    let message = Message::new("Invoice #42 was paid").actions((
        Button::action("Refund", Refund { invoice: 42 }),
        Select::new("Priority").option("High", Priority { level: 2 }),
        Button::link("View", "https://forge.test/invoices/42"),
    ));
    serde_json::to_value(message).unwrap()["blocks"][0]["elements"]
        .as_array()
        .unwrap()
        .clone()
}

/// A click on `element` in a message, as Slack sends it.
fn clicked(element: &Value, used: Value) -> Value {
    let mut action = json!({ "type": element["type"], "action_id": element.get("action_id").cloned().unwrap_or("WaXA".into()), "block_id": "b1" });
    action
        .as_object_mut()
        .unwrap()
        .extend(used.as_object().unwrap().clone());
    json!({
        "type": "block_actions",
        "user": { "id": "U7", "team_id": "T1" },
        "team": { "id": "T1" },
        "container": { "type": "message", "channel_id": "C1", "message_ts": "1.2", "is_ephemeral": false },
        "response_url": "https://hooks.slack.com/actions/T1/1/secret",
        "trigger_id": "1.1.trigger",
        "actions": [action],
    })
}

#[laravel::test(app = create_with_builtin_route)]
async fn laravels_buttons_and_menus_run_their_actions_through_the_crates_url(app: Application) {
    let http = fake_slack();
    let elements = elements();

    interaction(
        &app,
        &clicked(&elements[0], json!({ "value": elements[0]["value"] })),
    )
    .await
    .assert_ok();
    interaction(
        &app,
        &clicked(
            &elements[1],
            json!({ "selected_option": { "value": elements[1]["options"][0]["value"] } }),
        ),
    )
    .await
    .assert_ok();
    interaction(&app, &clicked(&elements[2], json!({})))
        .await
        .assert_ok();

    let replies: Vec<Value> = http
        .sent()
        .iter()
        .map(|request| {
            assert_eq!(request.url(), "https://hooks.slack.com/actions/T1/1/secret");
            body(request)
        })
        .collect();
    assert_eq!(
        replies,
        [
            json!({ "text": "Invoice #42 refunded by <@U7>", "replace_original": true }),
            json!({ "text": "Priority 2", "response_type": "ephemeral", "replace_original": false }),
        ]
    );
}

#[laravel::test(app = create_with_builtin_route)]
async fn the_frameworks_own_route_still_works_next_to_the_crate(app: Application) {
    let http = fake_slack();
    let elements = elements();
    let body = serde_urlencoded::to_string([(
        "payload",
        clicked(&elements[0], json!({ "value": elements[0]["value"] })).to_string(),
    )])
    .unwrap();
    let (timestamp, signature) = sign(&body, 0);

    app.post("/api/slack/interactions")
        .header("content-type", "application/x-www-form-urlencoded")
        .header("x-slack-request-timestamp", &timestamp)
        .header("x-slack-signature", &signature)
        .body(body)
        .await
        .assert_ok();
    command(&app, "/deploy", "api", "T1").await.assert_ok();

    assert_eq!(http.sent().len(), 1);
    assert_eq!(
        common::body(&http.sent()[0]),
        json!({ "text": "Invoice #42 refunded by <@U7>", "replace_original": true })
    );
}
