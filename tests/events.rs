//! The Events API through the one request URL: signatures, `url_verification`, routing by type and
//! subtype, retries, and the App Home.

mod common;

use laravel::testing::prelude::*;

use common::*;

#[laravel::test(app = create)]
async fn url_verification_answers_the_challenge(app: Application) {
    let challenge = json!({ "token": "t", "challenge": "3eZbrw1aBm2rZgRNFdxV2595E9CY3gmdALWMmHkvFXO7tYXAYM8P", "type": "url_verification" });

    let response = event(&app, &challenge).await;

    response.assert_ok();
    assert_eq!(response.json()["challenge"], challenge["challenge"]);
}

#[laravel::test(app = create)]
async fn requests_slack_didnt_sign_just_now_are_refused(app: Application) {
    let http = fake_slack();
    let body = json!({ "type": "url_verification", "challenge": "c" }).to_string();
    let (timestamp, signature) = sign(&body, 0);
    let (stale_timestamp, stale_signature) = sign(&body, 6 * 60);

    for (timestamp, signature, body) in [
        (timestamp.clone(), "v0=00".to_owned(), body.clone()),
        (timestamp.clone(), signature.clone(), format!("{body} ")),
        (stale_timestamp, stale_signature, body.clone()),
    ] {
        app.post("/slack/events")
            .header("content-type", "application/json")
            .header("x-slack-request-timestamp", &timestamp)
            .header("x-slack-signature", &signature)
            .body(body)
            .await
            .assert_status(401);
    }
    app.post("/slack/events")
        .body(body.clone())
        .await
        .assert_status(401);

    let (recent_timestamp, recent_signature) = sign(&body, 4 * 60);
    app.post("/slack/events")
        .header("content-type", "application/json")
        .header("x-slack-request-timestamp", &recent_timestamp)
        .header("x-slack-signature", &recent_signature)
        .body(body)
        .await
        .assert_ok();
    http.assert_nothing_sent();
}

#[laravel::test(app = create)]
async fn the_signature_takes_the_csrf_tokens_place(app: Application) {
    let body = json!({ "type": "url_verification", "challenge": "c" }).to_string();
    let (timestamp, signature) = sign(&body, 0);

    let response = app
        .post("/slack/events")
        .header("content-type", "application/json")
        .header("sec-fetch-site", "cross-site")
        .header("x-slack-request-timestamp", &timestamp)
        .header("x-slack-signature", &signature)
        .body(body)
        .await;

    // Not `PreventRequestForgery`'s `403` `TokenMismatch`.
    response.assert_ok();
    assert_eq!(response.header("x-csrf-error"), None);
}

#[laravel::test]
async fn without_a_signing_secret_nothing_gets_through() {
    let app = configure().with_env("SLACK_SIGNING_SECRET", "").create();

    event(
        &app,
        &json!({ "type": "url_verification", "challenge": "c" }),
    )
    .await
    .assert_status(500);
}

#[laravel::test(app = create)]
async fn events_run_the_handler_of_their_type_on_the_queue(app: Application) {
    let http = fake_slack();

    for envelope in [
        envelope(
            "Ev1",
            "T1",
            json!({ "type": "app_mention", "user": "U1", "text": "<@U0BOT> hi", "ts": "1.1", "channel": "C1" }),
        ),
        envelope(
            "Ev2",
            "T1",
            json!({ "type": "reaction_added", "user": "U2", "reaction": "tada", "item": { "type": "message", "channel": "C2", "ts": "1.2" } }),
        ),
        envelope(
            "Ev3",
            "T1",
            json!({ "type": "member_joined_channel", "user": "U3", "channel": "C3", "channel_type": "C", "team": "T1" }),
        ),
        envelope(
            "Ev4",
            "T1",
            json!({ "type": "message", "subtype": "message_changed", "channel": "C4", "ts": "1.4" }),
        ),
        envelope(
            "Ev5",
            "T1",
            json!({ "type": "message", "channel": "C5", "user": "U5", "text": "plain", "ts": "1.5" }),
        ),
        envelope(
            "Ev6",
            "T1",
            json!({ "type": "channel_created", "channel": { "id": "C6" } }),
        ),
    ] {
        event(&app, &envelope).await.assert_ok();
    }

    let calls = calls(&http);
    assert_eq!(
        calls,
        [
            (
                "reactions.add".into(),
                json!({ "channel": "C1", "timestamp": "1.1", "name": "eyes" })
            ),
            (
                "chat.postMessage".into(),
                json!({ "channel": "C2", "text": "U2 reacted with :tada:" })
            ),
            (
                "chat.postEphemeral".into(),
                json!({ "channel": "C3", "user": "U3", "text": "Welcome!" })
            ),
            (
                "chat.postMessage".into(),
                json!({ "channel": "C4", "text": "Edited" })
            ),
        ]
    );
    assert!(
        http.sent()
            .iter()
            .all(|request| request.header("authorization") == Some("Bearer xoxb-default"))
    );
}

#[laravel::test(app = create)]
async fn retries_of_an_event_run_its_handlers_once(app: Application) {
    let http = fake_slack();
    let mention = envelope(
        "EvRetried",
        "T1",
        json!({ "type": "app_mention", "user": "U1", "text": "hi", "ts": "1.1", "channel": "C1" }),
    );

    event(&app, &mention).await.assert_ok();
    let body = mention.to_string();
    for retry in ["1", "2"] {
        let (timestamp, signature) = sign(&body, 0);
        app.post("/slack/events")
            .header("content-type", "application/json")
            .header("x-slack-request-timestamp", &timestamp)
            .header("x-slack-signature", &signature)
            .header("x-slack-retry-num", retry)
            .header("x-slack-retry-reason", "http_timeout")
            .body(body.clone())
            .await
            .assert_ok();
    }

    http.assert_sent_count(1);
}

#[laravel::test(app = create)]
async fn an_event_whose_handlers_cant_be_queued_is_taken_again_when_slack_retries(
    app: Application,
) {
    let http = fake_slack();
    let mention = envelope(
        "EvFailed",
        "T1",
        json!({ "type": "app_mention", "user": "U1", "text": "hi", "ts": "1.1", "channel": "C1" }),
    );
    {
        let _broken = laravel::http::client::fake().with("slack.com/*", 500);
        event(&app, &mention).await.assert_status(500);
    }

    event(&app, &mention).await.assert_ok();

    assert_eq!(calls(&http).len(), 1);
}

#[laravel::test(app = create)]
async fn opening_the_home_tab_publishes_it(app: Application) {
    let http = fake_slack();

    let opened = |id: &str, tab: &str| {
        envelope(
            id,
            "T1",
            json!({ "type": "app_home_opened", "user": "U9", "channel": "D1", "tab": tab }),
        )
    };
    event(&app, &opened("EvHome", "home")).await.assert_ok();
    event(&app, &opened("EvMessages", "messages"))
        .await
        .assert_ok();

    let calls = calls(&http);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "views.publish");
    assert_eq!(
        calls[0].1,
        json!({
            "user_id": "U9",
            "view": { "type": "home", "blocks": [{ "type": "header", "text": { "type": "plain_text", "text": "Hello U9" } }] },
        })
    );
}

#[laravel::test(app = create)]
async fn bodies_that_arent_slacks_are_refused(app: Application) {
    send(&app, "application/json", "{".into())
        .await
        .assert_status(400);
    send(
        &app,
        "application/json",
        json!({ "type": "event_callback" }).to_string(),
    )
    .await
    .assert_status(400);
    send(
        &app,
        "application/x-www-form-urlencoded",
        "hello=world".into(),
    )
    .await
    .assert_status(400);
    send(
        &app,
        "application/x-www-form-urlencoded",
        "ssl_check=1&token=t".into(),
    )
    .await
    .assert_ok();
    let rate_limited = json!({ "token": "t", "type": "app_rate_limited", "team_id": "T1", "minute_rate_limited": 1_518_467_820, "api_app_id": "A1" });
    send(&app, "application/json", rate_limited.to_string())
        .await
        .assert_ok();
}
