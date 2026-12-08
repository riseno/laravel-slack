//! The demo app in `examples/slack-demo`, through Laravel's test client: the slash command opens
//! its modal, the submission is validated and posted, and the Home tab lists it.

mod common;

#[path = "../examples/slack-demo/main.rs"]
#[allow(dead_code, reason = "the demo's `main` runs the server")]
mod demo;

use laravel::testing::prelude::*;

use common::*;

fn create_demo() -> Application {
    demo::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("SLACK_SIGNING_SECRET", SECRET),
            ("SLACK_BOT_TOKEN", "xoxb-demo"),
            ("SLACK_CLIENT_ID", "123.456"),
        ])
        .create()
}

fn submission(service: &str, version: &str) -> serde_json::Value {
    json!({
        "type": "view_submission",
        "team": { "id": "T1" },
        "user": { "id": "U1", "team_id": "T1" },
        "view": {
            "id": "V1",
            "callback_id": "deploy",
            "private_metadata": "C1",
            "state": { "values": {
                "service": { "service": { "type": "static_select", "selected_option": { "value": service } } },
                "version": { "version": { "type": "plain_text_input", "value": version } },
                "notes": { "notes": { "type": "plain_text_input", "value": null } },
            } },
        },
    })
}

#[laravel::test(app = create_demo)]
async fn the_demo_deploys_through_its_modal_and_lists_deploys_on_its_home_tab(app: Application) {
    let http = fake_slack();

    app.get("/").await.assert_ok().assert_see("Add to Slack");

    command(&app, "/deploy", "web", "T1").await.assert_ok();
    let opened = &calls(&http)[0];
    assert_eq!(opened.0, "views.open");
    assert_eq!(opened.1["view"]["private_metadata"], "C1");
    assert_eq!(
        opened.1["view"]["blocks"][1]["element"]["initial_option"]["value"],
        "web"
    );

    let refused = interaction(&app, &submission("db", "1.0")).await.json();
    assert_eq!(refused["response_action"], "errors");
    let errors = refused["errors"].as_object().unwrap();
    assert_eq!(errors.keys().collect::<Vec<_>>(), ["service", "version"]);

    interaction(&app, &submission("web", "v1.2.3"))
        .await
        .assert_ok();
    let event = envelope(
        "EvHome",
        "T1",
        json!({ "type": "app_home_opened", "user": "U1", "channel": "D1", "tab": "home" }),
    );
    common::event(&app, &event).await.assert_ok();

    let calls = calls(&http);
    assert_eq!(calls[1].0, "chat.postMessage");
    assert_eq!(calls[1].1["channel"], "C1");
    assert_eq!(
        calls[1].1["blocks"][0]["text"]["text"],
        "<@U1> is deploying *web* `v1.2.3` now"
    );
    assert_eq!(calls[2].0, "views.publish");
    assert_eq!(
        calls[2].1["view"]["blocks"][2]["text"]["text"],
        "*web* `v1.2.3` by <@U1>"
    );
    assert!(
        http.sent()
            .iter()
            .all(|request| request.header("authorization") == Some("Bearer xoxb-demo"))
    );
}
