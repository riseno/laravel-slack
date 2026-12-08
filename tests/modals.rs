//! Modals end to end, and the shortcuts and actions that open them.

mod common;

use laravel::testing::prelude::*;
use serde_json::Value;

use common::*;

/// A `view_submission` of the deploy modal, with these state values.
fn submission(values: Value) -> Value {
    json!({
        "type": "view_submission",
        "team": { "id": "T1", "domain": "acme" },
        "user": { "id": "U1", "username": "taylor", "team_id": "T1" },
        "api_app_id": "A1",
        "trigger_id": "2.3.trigger",
        "is_enterprise_install": false,
        "enterprise": null,
        "view": {
            "id": "V1",
            "type": "modal",
            "callback_id": "deploy",
            "private_metadata": "",
            "hash": "h1",
            "state": { "values": values },
        },
    })
}

/// The state values Slack sends for the deploy modal's inputs.
fn entered(service: Option<&str>, version: Option<&str>, on: Option<&str>) -> Value {
    json!({
        "service": { "service": { "type": "static_select", "selected_option": service.map(|value| json!({ "text": { "type": "plain_text", "text": value }, "value": value })) } },
        "version": { "version": { "type": "plain_text_input", "value": version } },
        "on": { "on": { "type": "datepicker", "selected_date": on } },
    })
}

#[laravel::test(app = create)]
async fn a_modal_opens_shows_validation_errors_and_then_submits(app: Application) {
    let http = fake_slack();

    // Open it...
    command(&app, "/modal", "", "T1").await.assert_ok();
    let opened = calls(&http);
    let blocks: Vec<&str> = opened[0].1["view"]["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|block| block["block_id"].as_str().unwrap())
        .collect();
    assert_eq!(blocks, ["service", "version", "on"]);

    // Laravel's validation fails...
    let invalid = interaction(&app, &submission(entered(None, Some("12345678901"), None))).await;
    invalid.assert_ok();
    let invalid = invalid.json();
    assert_eq!(invalid["response_action"], "errors");
    let errors = invalid["errors"].as_object().unwrap();
    assert_eq!(errors.keys().collect::<Vec<_>>(), ["service", "version"]);
    assert!(
        errors["service"].as_str().unwrap().contains("required"),
        "{errors:?}"
    );
    assert!(
        errors["version"].as_str().unwrap().contains("10"),
        "{errors:?}"
    );

    // The handler's own check fails...
    let refused = interaction(&app, &submission(entered(Some("db"), Some("1.2"), None))).await;
    assert_eq!(
        refused.json(),
        json!({ "response_action": "errors", "errors": { "service": "The database deploys itself." } })
    );

    // It submits...
    let submitted = interaction(
        &app,
        &submission(entered(Some("api"), Some("1.2"), Some("2026-12-24"))),
    )
    .await;
    submitted.assert_ok();
    assert_eq!(submitted.text(), "");

    let calls = calls(&http);
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert_eq!(
        calls[1],
        (
            "chat.postMessage".into(),
            json!({ "channel": "U1", "text": "Deploying api 1.2 on 2026-12-24" })
        )
    );
}

#[laravel::test(app = create)]
async fn closing_a_modal_notifies_its_handler(app: Application) {
    let http = fake_slack();
    let closed = json!({
        "type": "view_closed",
        "team": { "id": "T1" },
        "user": { "id": "U1" },
        "view": { "id": "V1", "type": "modal", "callback_id": "deploy", "private_metadata": "" },
        "api_app_id": "A1",
        "is_cleared": true,
    });

    interaction(&app, &closed).await.assert_ok();

    assert_eq!(
        calls(&http),
        [(
            "chat.postMessage".into(),
            json!({ "channel": "U1", "text": "Cancelled" })
        )]
    );
}

#[laravel::test(app = create)]
async fn a_global_shortcut_opens_a_modal_by_its_callback_id(app: Application) {
    let http = fake_slack();
    let shortcut = json!({
        "type": "shortcut",
        "token": "t",
        "action_ts": "1581106241.371594",
        "team": { "id": "T1", "domain": "acme" },
        "user": { "id": "U1", "username": "taylor", "team_id": "T1" },
        "callback_id": "open_deploy",
        "trigger_id": "9.9.trigger",
    });

    interaction(&app, &shortcut).await.assert_ok();

    let calls = calls(&http);
    assert_eq!(calls.len(), 1);
    assert_eq!(
        (calls[0].0.as_str(), &calls[0].1["trigger_id"]),
        ("views.open", &json!("9.9.trigger"))
    );
}

#[laravel::test(app = create)]
async fn a_message_shortcut_gets_the_message_and_answers_in_its_channel(app: Application) {
    let http = fake_slack();
    let shortcut = json!({
        "type": "message_action",
        "callback_id": "quote",
        "trigger_id": "9.9.trigger",
        "response_url": "https://hooks.slack.com/app-actions/T1/1/secret",
        "team": { "id": "T1", "domain": "acme" },
        "channel": { "id": "C1", "name": "ops" },
        "user": { "id": "U1", "name": "taylor" },
        "message": { "type": "message", "user": "U2", "ts": "1516229207.000133", "text": "Ship it" },
    });

    interaction(&app, &shortcut).await.assert_ok();

    let sent = http.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0].url(),
        "https://hooks.slack.com/app-actions/T1/1/secret"
    );
    assert_eq!(
        body(&sent[0]),
        json!({ "text": "&gt; Ship it", "response_type": "in_channel" })
    );
}

#[laravel::test(app = create)]
async fn a_home_tab_button_opens_a_modal_by_its_action_id(app: Application) {
    let http = fake_slack();
    let clicked = json!({
        "type": "block_actions",
        "team": { "id": "T1" },
        "user": { "id": "U1", "team_id": "T1" },
        "trigger_id": "7.7.trigger",
        "container": { "type": "view", "view_id": "VHOME" },
        "view": { "id": "VHOME", "type": "home", "hash": "h2" },
        "actions": [{ "type": "button", "action_id": "open_deploy", "block_id": "b1", "value": "api", "action_ts": "1.1" }],
    });

    interaction(&app, &clicked).await.assert_ok();

    let calls = calls(&http);
    assert_eq!(calls.len(), 1);
    assert_eq!(
        (calls[0].0.as_str(), &calls[0].1["trigger_id"]),
        ("views.open", &json!("7.7.trigger"))
    );
}

#[laravel::test(app = create)]
async fn interactions_without_a_handler_are_only_acknowledged(app: Application) {
    let http = fake_slack();
    let mut unknown = submission(entered(Some("api"), Some("1"), None));
    unknown["view"]["callback_id"] = "other".into();

    interaction(&app, &unknown).await.assert_ok();
    interaction(
        &app,
        &json!({ "type": "shortcut", "callback_id": "other", "user": { "id": "U1" } }),
    )
    .await
    .assert_ok();

    http.assert_nothing_sent();
}
