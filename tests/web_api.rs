//! Each Web API method against `client::fake()`, and Slack's rate limits.

mod common;

use laravel::http::client;
use laravel::slack::{Message, Section};
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use laravel_slack::{Error, SlackClient, Upload, View};

use common::*;

const TOKEN: &str = "xoxb-workspace";

fn slack() -> SlackClient {
    SlackClient::new(TOKEN)
}

/// The one request sent: its method, content type and body.
fn only(http: &client::HttpFake) -> (String, String, serde_json::Value) {
    let sent = http.sent();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(
        sent[0].header("authorization"),
        Some("Bearer xoxb-workspace")
    );
    let content_type = sent[0]
        .header("content-type")
        .unwrap_or_default()
        .to_owned();
    let method = sent[0]
        .url()
        .strip_prefix("https://slack.com/api/")
        .unwrap()
        .to_owned();
    (method, content_type, body(&sent[0]))
}

#[laravel::test(app = create)]
async fn chat_methods_send_laravels_messages(_app: Application) {
    let message = || Message::new("Deployed").section(Section::new("*api* is live"));
    let posted = json!({ "ok": true, "channel": "C1", "ts": "1.2", "message": {} });
    let blocks =
        json!([{ "type": "section", "text": { "type": "mrkdwn", "text": "*api* is live" } }]);

    let http = client::fake().with("slack.com/api/chat.postMessage", posted.clone());
    let sent = slack()
        .chat_post_message("C1", message().thread("1.1"))
        .await
        .unwrap();
    assert_eq!((sent.channel.as_str(), sent.ts.as_str()), ("C1", "1.2"));
    let (method, content_type, body) = only(&http);
    assert_eq!(
        (method.as_str(), content_type.as_str()),
        ("chat.postMessage", "application/json")
    );
    assert_eq!(
        body,
        json!({ "channel": "C1", "text": "Deployed", "blocks": blocks, "thread_ts": "1.1" })
    );
    drop(http);

    let http = client::fake().with(
        "slack.com/api/chat.postEphemeral",
        json!({ "ok": true, "message_ts": "1.3" }),
    );
    assert_eq!(
        slack()
            .chat_post_ephemeral("C1", "U1", "psst")
            .await
            .unwrap(),
        "1.3"
    );
    assert_eq!(
        only(&http).2,
        json!({ "channel": "C1", "user": "U1", "text": "psst" })
    );
    drop(http);

    let http = client::fake().with("slack.com/api/chat.update", posted.clone());
    slack().chat_update("C1", "1.2", message()).await.unwrap();
    assert_eq!(
        only(&http).2,
        json!({ "channel": "C1", "ts": "1.2", "text": "Deployed", "blocks": blocks })
    );
    drop(http);

    let http = client::fake().with(
        "slack.com/api/chat.delete",
        json!({ "ok": true, "channel": "C1", "ts": "1.2" }),
    );
    slack().chat_delete("C1", "1.2").await.unwrap();
    assert_eq!(only(&http).2, json!({ "channel": "C1", "ts": "1.2" }));
    drop(http);

    let http = client::fake().with(
        "slack.com/api/chat.scheduleMessage",
        json!({ "ok": true, "channel": "C1", "scheduled_message_id": "Q1", "post_at": 1_800_000_000 }),
    );
    let at = Timestamp::from_second(1_800_000_000).unwrap();
    let scheduled = slack()
        .chat_schedule_message("C1", at, "Later")
        .await
        .unwrap();
    assert_eq!(
        (scheduled.scheduled_message_id.as_str(), scheduled.post_at),
        ("Q1", 1_800_000_000)
    );
    assert_eq!(
        only(&http).2,
        json!({ "channel": "C1", "post_at": 1_800_000_000, "text": "Later" })
    );
}

#[laravel::test(app = create)]
async fn conversation_methods_page_with_cursors(_app: Application) {
    let channel =
        json!({ "id": "C1", "name": "ops", "is_private": false, "is_member": true, "created": 1 });

    let http = client::fake().with(
        "slack.com/api/conversations.list",
        json!({ "ok": true, "channels": [channel], "response_metadata": { "next_cursor": "dGVhbTpDMDYxRkE1UEI=" } }),
    );
    let page = slack()
        .conversations_list("public_channel,private_channel", None)
        .await
        .unwrap();
    assert_eq!(
        (page.items[0].name.as_deref(), page.items[0].is_member),
        (Some("ops"), true)
    );
    assert_eq!(page.items[0].other["created"], 1);
    assert_eq!(page.next_cursor.as_deref(), Some("dGVhbTpDMDYxRkE1UEI="));
    let (method, content_type, body) = only(&http);
    assert_eq!(
        (method.as_str(), content_type.as_str()),
        ("conversations.list", "application/x-www-form-urlencoded")
    );
    assert_eq!(
        body,
        json!({ "types": "public_channel,private_channel", "limit": "200" })
    );
    drop(http);

    let messages = json!({
        "ok": true,
        "messages": [{ "type": "message", "user": "U1", "text": "hi", "ts": "1.1" }],
        "response_metadata": { "next_cursor": "" },
    });
    let http = client::fake().with("slack.com/api/conversations.history", messages.clone());
    let page = slack()
        .conversations_history("C1", Some("next"))
        .await
        .unwrap();
    assert_eq!(
        (page.items[0].text.as_deref(), page.next_cursor),
        (Some("hi"), None)
    );
    assert_eq!(
        only(&http).2,
        json!({ "channel": "C1", "limit": "200", "cursor": "next" })
    );
    drop(http);

    let http = client::fake().with("slack.com/api/conversations.replies", messages);
    let thread = slack()
        .conversations_replies("C1", "1.1", None)
        .await
        .unwrap();
    assert_eq!(thread.items[0].ts, "1.1");
    assert_eq!(
        only(&http).2,
        json!({ "channel": "C1", "ts": "1.1", "limit": "200" })
    );
    drop(http);

    for (method, call) in [("info", 0), ("join", 1), ("open", 2)] {
        let http = client::fake().with(
            &format!("slack.com/api/conversations.{method}"),
            json!({ "ok": true, "channel": channel }),
        );
        let conversation = match call {
            0 => slack().conversations_info("C1").await,
            1 => slack().conversations_join("C1").await,
            _ => slack().conversations_open(&["U1", "U2"]).await,
        };
        assert_eq!(conversation.unwrap().id, "C1");
        let body = only(&http).2;
        assert_eq!(
            body,
            if call == 2 {
                json!({ "users": "U1,U2" })
            } else {
                json!({ "channel": "C1" })
            }
        );
    }
}

#[laravel::test(app = create)]
async fn user_methods_find_users(_app: Application) {
    let user = json!({ "ok": true, "user": { "id": "U1", "name": "taylor", "is_bot": false, "profile": { "email": "taylor@laravel.com" } } });

    let http = client::fake().with("slack.com/api/users.info", user.clone());
    assert_eq!(
        slack().users_info("U1").await.unwrap().name.as_deref(),
        Some("taylor")
    );
    assert_eq!(only(&http).2, json!({ "user": "U1" }));
    drop(http);

    let http = client::fake().with("slack.com/api/users.lookupByEmail", user);
    let found = slack()
        .users_lookup_by_email("taylor@laravel.com")
        .await
        .unwrap();
    assert_eq!(found.profile.email.as_deref(), Some("taylor@laravel.com"));
    assert_eq!(only(&http).2, json!({ "email": "taylor@laravel.com" }));
}

#[laravel::test(app = create)]
async fn reactions_auth_and_any_method(_app: Application) {
    let http = client::fake().with("slack.com/api/reactions.add", json!({ "ok": true }));
    slack()
        .reactions_add("C1", "1.2", "thumbsup")
        .await
        .unwrap();
    assert_eq!(
        only(&http).2,
        json!({ "channel": "C1", "timestamp": "1.2", "name": "thumbsup" })
    );
    drop(http);

    let http = client::fake().with(
        "slack.com/api/auth.test",
        json!({ "ok": true, "url": "https://acme.slack.com/", "team": "Acme", "user": "bot", "team_id": "T1", "user_id": "U0BOT", "bot_id": "B1", "is_enterprise_install": false }),
    );
    let auth = slack().auth_test().await.unwrap();
    assert_eq!(
        (auth.team_id.as_str(), auth.bot_id.as_deref()),
        ("T1", Some("B1"))
    );
    assert_eq!(only(&http).0, "auth.test");
    drop(http);

    let http = client::fake().with(
        "slack.com/api/bookmarks.list",
        json!({ "ok": true, "bookmarks": [] }),
    );
    let answer: serde_json::Value = slack()
        .call("bookmarks.list", json!({ "channel_id": "C1" }))
        .await
        .unwrap();
    assert_eq!(answer["bookmarks"], json!([]));
    assert_eq!(only(&http).2, json!({ "channel_id": "C1" }));
}

#[laravel::test(app = create)]
async fn uploads_take_slacks_three_steps(_app: Application) {
    let http = client::fake()
        .with(
            "slack.com/api/files.getUploadURLExternal",
            json!({ "ok": true, "upload_url": "https://files.slack.com/upload/v1/SECRET", "file_id": "F1" }),
        )
        .with("files.slack.com/upload/*", client::response().body("OK - 11"))
        .with(
            "slack.com/api/files.completeUploadExternal",
            json!({ "ok": true, "files": [{ "id": "F1", "title": "Report" }] }),
        )
        .prevent_stray_requests();

    let upload = Upload::new("report.csv", "day,deploys")
        .title("Report")
        .channel("C1")
        .comment("Here")
        .thread("1.1");
    let file = slack().upload(upload).await.unwrap();

    assert_eq!(
        (file.id.as_str(), file.title.as_deref()),
        ("F1", Some("Report"))
    );
    let sent = http.sent();
    assert_eq!(sent.len(), 3);
    assert_eq!(
        body(&sent[0]),
        json!({ "filename": "report.csv", "length": "11" })
    );
    assert_eq!(
        (sent[1].url(), sent[1].body()),
        (
            "https://files.slack.com/upload/v1/SECRET",
            b"day,deploys".as_slice()
        )
    );
    assert_eq!(sent[1].header("authorization"), None);
    assert_eq!(
        body(&sent[2]),
        json!({ "files": [{ "id": "F1", "title": "Report" }], "channel_id": "C1", "initial_comment": "Here", "thread_ts": "1.1" })
    );
}

#[laravel::test(app = create)]
async fn view_methods_open_push_update_and_publish(_app: Application) {
    let shown = json!({ "ok": true, "view": { "id": "V1", "hash": "h1", "type": "modal" } });
    let modal = View::modal("Deploy").callback_id("deploy");

    let http = client::fake().with("slack.com/api/views.*", shown);
    assert_eq!(slack().views_open("t1", &modal).await.unwrap().id, "V1");
    assert_eq!(
        slack()
            .views_push("t2", &modal)
            .await
            .unwrap()
            .hash
            .as_deref(),
        Some("h1")
    );
    slack()
        .views_update("V1", Some("h1"), &modal)
        .await
        .unwrap();
    slack().views_publish("U1", &View::home()).await.unwrap();

    let bodies = calls(&http);
    let view = modal.to_json();
    assert_eq!(
        bodies,
        [
            (
                "views.open".into(),
                json!({ "trigger_id": "t1", "view": view })
            ),
            (
                "views.push".into(),
                json!({ "trigger_id": "t2", "view": view })
            ),
            (
                "views.update".into(),
                json!({ "view_id": "V1", "hash": "h1", "view": view })
            ),
            (
                "views.publish".into(),
                json!({ "user_id": "U1", "view": { "type": "home", "blocks": [] } })
            ),
        ]
    );
}

#[laravel::test(app = create)]
async fn slacks_refusals_are_errors_with_its_code(_app: Application) {
    let _http = client::fake().with(
        "slack.com/api/chat.postMessage",
        json!({ "ok": false, "error": "missing_scope", "needed": "chat:write", "provided": "commands" }),
    );

    let error = slack().chat_post_message("C1", "hi").await.unwrap_err();

    assert!(
        matches!(&error, Error::Api { method, error, needed } if method == "chat.postMessage" && error == "missing_scope" && needed.as_deref() == Some("chat:write")),
        "{error:?}"
    );
}

#[laravel::test(app = create)]
async fn a_rate_limit_is_waited_out_as_retry_after_says(_app: Application) {
    let http = client::fake().with(
        "slack.com/api/chat.postMessage",
        client::sequence()
            .push(client::response().status(429).header("retry-after", "2"))
            .push(client::response().status(429).header("retry-after", "1"))
            .push(json!({ "ok": true, "channel": "C1", "ts": "1.2" })),
    );

    let posted = slack().chat_post_message("C1", "hi").await.unwrap();

    assert_eq!(posted.ts, "1.2");
    http.assert_sent_count(3);
}

#[laravel::test(app = create)]
async fn a_longer_rate_limit_than_a_call_may_wait_is_an_error(_app: Application) {
    let http = client::fake().with(
        "slack.com/api/chat.postMessage",
        client::response().status(429).header("retry-after", "120"),
    );

    let error = slack().chat_post_message("C1", "hi").await.unwrap_err();

    assert!(
        matches!(error, Error::RateLimited { retry_after: Some(wait), .. } if wait.as_secs() == 120),
        "{error:?}"
    );
    http.assert_sent_count(1);
}

#[laravel::test(app = create)]
async fn the_configured_bot_token_is_the_default(_app: Application) {
    let http = client::fake().with("slack.com/api/auth.test", json!({ "ok": true, "url": "u", "team": "t", "user": "u", "team_id": "T1", "user_id": "U1" }));

    SlackClient::from_config()
        .unwrap()
        .auth_test()
        .await
        .unwrap();

    assert_eq!(
        http.sent()[0].header("authorization"),
        Some("Bearer xoxb-default")
    );
    assert!(!format!("{:?}", SlackClient::new("xoxb-secret")).contains("xoxb"));
}
