//! The OAuth install, with Slack's token exchange faked, and each request's handler getting the
//! token of its own workspace.

mod common;

use laravel::foundation::ApplicationBuilder;
use laravel::http::client;
use laravel::testing::prelude::*;
use laravel_slack::{Slack, Workspace};

use common::*;

const REDIRECT_URI: &str = "https://example.test/slack/oauth_redirect";

fn distributed() -> ApplicationBuilder {
    configure_with(|slack| {
        handlers(slack);
        slack.token_store(MemoryStore::default());
    })
    .with_envs([
        ("SLACK_BOT_TOKEN", ""),
        ("SLACK_CLIENT_ID", "123.456"),
        ("SLACK_CLIENT_SECRET", "client-secret"),
        ("SLACK_SCOPES", "commands,chat:write,app_mentions:read"),
        ("SLACK_REDIRECT_URI", REDIRECT_URI),
        ("SLACK_INSTALLED_URL", "/settings/slack"),
    ])
}

fn create_distributed() -> Application {
    distributed().create()
}

fn access(
    team: serde_json::Value,
    enterprise: serde_json::Value,
    token: &str,
) -> serde_json::Value {
    json!({
        "ok": true,
        "access_token": token,
        "token_type": "bot",
        "scope": "commands,chat:write,app_mentions:read",
        "bot_user_id": "U0BOT",
        "app_id": "A1",
        "team": team,
        "enterprise": enterprise,
        "is_enterprise_install": team.is_null(),
        "authed_user": { "id": "U1" },
    })
}

/// The query parameters of a URL.
fn query(url: &str) -> std::collections::BTreeMap<String, String> {
    url::Url::parse(url)
        .unwrap()
        .query_pairs()
        .into_owned()
        .collect()
}

#[laravel::test(app = create_distributed)]
async fn installing_saves_the_workspaces_bot_token(app: Application) {
    let http = client::fake()
        .with(
            "slack.com/api/oauth.v2.access",
            access(
                json!({ "id": "T1", "name": "Acme" }),
                json!(null),
                "xoxb-acme",
            ),
        )
        .prevent_stray_requests();

    let consent = app.get("/slack/install").await;
    consent.assert_redirect_contains("https://slack.com/oauth/v2/authorize");
    let sent_to = query(consent.header("location").unwrap());
    assert_eq!(sent_to["client_id"], "123.456");
    assert_eq!(sent_to["scope"], "commands,chat:write,app_mentions:read");
    assert_eq!(sent_to["redirect_uri"], REDIRECT_URI);
    assert_eq!(sent_to["state"].len(), 40);

    app.get(format!(
        "/slack/oauth_redirect?code=the-code&state={}",
        sent_to["state"]
    ))
    .with_cookies_from(&consent)
    .await
    .assert_redirect_to("/settings/slack");

    let exchanged = http.sent();
    assert_eq!(exchanged.len(), 1);
    assert_eq!(
        body(&exchanged[0]),
        json!({ "code": "the-code", "client_id": "123.456", "client_secret": "client-secret", "redirect_uri": REDIRECT_URI })
    );
    let slack = app.resolve::<Slack>().await;
    let installed = slack
        .tokens()
        .unwrap()
        .find(&Workspace::team("T1"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(installed.bot_token, "xoxb-acme");
    assert_eq!(
        (installed.team_name.as_deref(), installed.user_id.as_str()),
        (Some("Acme"), "U1")
    );
    assert_eq!(
        installed.scopes,
        ["commands", "chat:write", "app_mentions:read"]
    );
    assert!(!format!("{installed:?}").contains("xoxb"));
}

#[laravel::test(app = create_distributed)]
async fn a_redirect_without_the_sessions_state_is_refused(app: Application) {
    let http = client::fake().prevent_stray_requests();
    let consent = app.get("/slack/install").await;

    app.get("/slack/oauth_redirect?code=the-code&state=forged")
        .with_cookies_from(&consent)
        .await
        .assert_status(403);
    app.get("/slack/oauth_redirect?code=the-code&state=forged")
        .await
        .assert_status(403);
    // The forged attempt used the state up...
    let state = &query(consent.header("location").unwrap())["state"];
    app.get(format!("/slack/oauth_redirect?code=the-code&state={state}"))
        .with_cookies_from(&consent)
        .await
        .assert_status(403);

    let cancelled = app.get("/slack/install").await;
    let state = &query(cancelled.header("location").unwrap())["state"];
    app.get(format!(
        "/slack/oauth_redirect?error=access_denied&state={state}"
    ))
    .with_cookies_from(&cancelled)
    .await
    .assert_status(400);
    http.assert_nothing_sent();
}

#[laravel::test(app = create_distributed)]
async fn an_organizations_install_is_kept_for_the_organization(_app: Application) {
    let _http = client::fake().with(
        "slack.com/api/oauth.v2.access",
        access(
            json!(null),
            json!({ "id": "E1", "name": "Acme Org" }),
            "xoxb-org",
        ),
    );

    let installation = laravel_slack::exchange("the-code").await.unwrap();

    assert_eq!(installation.workspace.key(), ("E1", ""));
    assert!(installation.workspace.is_enterprise_install);
    assert_eq!(installation.enterprise_name.as_deref(), Some("Acme Org"));
}

#[laravel::test(app = create_distributed)]
async fn each_request_gets_the_token_of_its_own_workspace(app: Application) {
    let slack = app.resolve::<Slack>().await;
    let store = slack.tokens().unwrap();
    store.save(&installation("T1", "xoxb-one")).await.unwrap();
    store.save(&installation("T2", "xoxb-two")).await.unwrap();
    let http = fake_slack();

    command(&app, "/modal", "", "T1").await.assert_ok();
    let mention = |id: &str, team: &str| {
        envelope(
            id,
            team,
            json!({ "type": "app_mention", "user": "U1", "text": "hi", "ts": "1.1", "channel": "C1" }),
        )
    };
    event(&app, &mention("Ev1", "T2")).await.assert_ok();
    event(&app, &mention("Ev2", "T3")).await.assert_ok();

    let sent = http.sent();
    let tokens: Vec<Option<&str>> = sent
        .iter()
        .map(|request| request.header("authorization"))
        .collect();
    assert_eq!(
        tokens,
        [Some("Bearer xoxb-one"), Some("Bearer xoxb-two"), None]
    );
}

#[laravel::test(app = create_distributed)]
async fn uninstalling_forgets_the_workspaces_token(app: Application) {
    let slack = app.resolve::<Slack>().await;
    let store = slack.tokens().unwrap();
    store.save(&installation("T1", "xoxb-one")).await.unwrap();
    store.save(&installation("T2", "xoxb-two")).await.unwrap();
    let _http = fake_slack();

    event(
        &app,
        &envelope("EvGone", "T2", json!({ "type": "app_uninstalled" })),
    )
    .await
    .assert_ok();
    event(
        &app,
        &envelope(
            "EvRevoked",
            "T1",
            json!({ "type": "tokens_revoked", "tokens": { "oauth": ["U1"], "bot": [] } }),
        ),
    )
    .await
    .assert_ok();

    assert!(store.find(&Workspace::team("T2")).await.unwrap().is_none());
    assert!(store.find(&Workspace::team("T1")).await.unwrap().is_some());
}

#[laravel::test(app = create)]
async fn the_install_routes_need_a_client_id(app: Application) {
    app.get("/slack/install").await.assert_status(404);
}
