//! Slash commands, answered in the request or on the queue through the response URL.

mod common;

use laravel::testing::prelude::*;

use common::*;

#[laravel::test(app = create)]
async fn a_command_answers_at_once_for_its_user_or_its_channel(app: Application) {
    let http = fake_slack();

    let usage = command(&app, "/deploy", "", "T1").await;
    usage.assert_ok();
    assert_eq!(
        usage.json(),
        json!({ "text": "Usage: `/deploy &lt;service&gt;`", "response_type": "ephemeral" })
    );

    let deploying = command(&app, "/deploy", "api", "T1").await;
    deploying.assert_ok();
    assert_eq!(
        deploying.json(),
        json!({ "text": "Deploying api", "response_type": "in_channel" })
    );

    http.assert_nothing_sent();
}

#[laravel::test(app = create)]
async fn a_queued_command_is_acknowledged_and_answers_through_the_response_url(app: Application) {
    let http = fake_slack();

    let response = command(&app, "/report", "weekly", "T1").await;

    response.assert_ok();
    assert_eq!(response.text(), "");
    let sent = http.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].url(), RESPONSE_URL);
    assert_eq!(sent[0].header("authorization"), None);
    assert_eq!(
        body(&sent[0]),
        json!({ "text": "Report for C1", "response_type": "in_channel" })
    );
}

#[laravel::test(app = create)]
async fn a_command_can_open_a_modal_with_its_trigger(app: Application) {
    let http = fake_slack();

    command(&app, "/modal", "", "T1").await.assert_ok();

    let calls = calls(&http);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "views.open");
    assert_eq!(calls[0].1["trigger_id"], "1.2.trigger");
    assert_eq!(calls[0].1["view"], deploy_modal().to_json());
}

#[laravel::test(app = create)]
async fn a_command_without_a_handler_is_only_acknowledged(app: Application) {
    let http = fake_slack();

    command(&app, "/unknown", "", "T1").await.assert_ok();

    http.assert_nothing_sent();
}
