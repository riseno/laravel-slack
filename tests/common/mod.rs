//! An app with a handler of each kind, and requests signed as Slack signs them.

#![allow(dead_code, reason = "each test file uses some of these")]

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use hmac::{Hmac, KeyInit, Mac};
use laravel::foundation::ApplicationBuilder;
use laravel::http::client::{self, FakeResponse, Request};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use laravel::time::civil::Date;
use laravel::validation::Validate;
use laravel_slack::{
    AppHomeOpened, AppMention, BlockAction, Command, Event, Input, Installation,
    MemberJoinedChannel, MessageEvent, ReactionAdded, Reply, Shortcut, Slack, SlackServiceProvider,
    TokenStore, View, ViewClosed, ViewResponse, ViewSubmission, Workspace,
};
use serde::Deserialize;
use serde_json::Value;
use sha2::Sha256;

/// Slack's example signing secret.
pub const SECRET: &str = "8f742231b10e8888abcd99yyyzzz85a5";
pub const BOT_TOKEN: &str = "xoxb-default";
pub const RESPONSE_URL: &str = "https://hooks.slack.com/commands/T1/1/secret-response";

/// The test app, with `handlers`.
pub fn configure() -> ApplicationBuilder {
    configure_with(handlers)
}

pub fn configure_with(handlers: impl Fn(&mut Slack) + Send + Sync + 'static) -> ApplicationBuilder {
    let provider = SlackServiceProvider::new(handlers);
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("SLACK_SIGNING_SECRET", SECRET),
            ("SLACK_BOT_TOKEN", BOT_TOKEN),
        ])
        .with_providers(move |providers| {
            providers.add(provider);
        })
}

pub fn create() -> Application {
    configure().create()
}

/// A handler of each kind, each of which calls Slack, so a test sees what it did in the HTTP fake.
pub fn handlers(slack: &mut Slack) {
    slack
        .command("/deploy", deploy)
        .queued_command("/report", report)
        .command("/modal", open_modal)
        .event(mentioned)
        .event(reacted)
        .event(joined)
        .message_subtype("message_changed", edited)
        .home(home)
        .view("deploy", submitted)
        .view_closed("deploy", closed)
        .shortcut("open_deploy", shortcut)
        .shortcut("quote", quote)
        .action("open_deploy", action);
}

async fn deploy(command: Command) -> laravel::Result<Reply> {
    if command.text.is_empty() {
        return Ok(Reply::ephemeral("Usage: `/deploy <service>`"));
    }
    Ok(Reply::in_channel(format!("Deploying {}", command.text)))
}

async fn report(command: Command) -> laravel::Result<()> {
    command
        .respond(Reply::in_channel(format!(
            "Report for {}",
            command.channel_id
        )))
        .await
}

async fn open_modal(command: Command) -> laravel::Result<Reply> {
    command.open(&deploy_modal()).await?;
    Ok(Reply::empty())
}

async fn mentioned(event: Event<AppMention>) -> laravel::Result<()> {
    event
        .client()
        .reactions_add(&event.channel, &event.ts, "eyes")
        .await?;
    Ok(())
}

async fn reacted(event: Event<ReactionAdded>) -> laravel::Result<()> {
    let channel = event.item.channel.clone().unwrap_or_default();
    event
        .client()
        .chat_post_message(
            &channel,
            format!("{} reacted with :{}:", event.user, event.reaction),
        )
        .await?;
    Ok(())
}

async fn joined(event: Event<MemberJoinedChannel>) -> laravel::Result<()> {
    event
        .client()
        .chat_post_ephemeral(&event.channel, &event.user, "Welcome!")
        .await?;
    Ok(())
}

async fn edited(event: Event<MessageEvent>) -> laravel::Result<()> {
    let channel = event.channel.clone().unwrap_or_default();
    event.client().chat_post_message(&channel, "Edited").await?;
    Ok(())
}

async fn home(opened: Event<AppHomeOpened>) -> laravel::Result<View> {
    Ok(View::home().header(format!("Hello {}", opened.user)))
}

pub fn deploy_modal() -> View {
    View::modal("Deploy")
        .callback_id("deploy")
        .submit("Deploy")
        .notify_on_close()
        .input(Input::select(
            "service",
            "Service",
            [("API", "api"), ("Database", "db")],
        ))
        .input(Input::text("version", "Version"))
        .input(Input::date("on", "Date").optional())
}

#[derive(Deserialize, Validate)]
pub struct Deploy {
    #[validate(required)]
    pub service: String,
    #[validate(required, max_length(10))]
    pub version: String,
    pub on: Option<Date>,
}

async fn submitted(submission: ViewSubmission) -> laravel::Result<ViewResponse> {
    let deploy: Deploy = submission.validate().await?;
    if deploy.service == "db" {
        return Ok(ViewResponse::errors([(
            "service",
            "The database deploys itself.",
        )]));
    }
    let on = deploy
        .on
        .map_or_else(|| "today".to_owned(), |on| on.to_string());
    submission
        .client()
        .chat_post_message(
            &submission.user_id,
            format!("Deploying {} {} on {on}", deploy.service, deploy.version),
        )
        .await?;
    Ok(ViewResponse::Close)
}

async fn closed(closed: ViewClosed) -> laravel::Result<()> {
    closed
        .client()
        .chat_post_message(&closed.user_id, "Cancelled")
        .await?;
    Ok(())
}

async fn shortcut(shortcut: Shortcut) -> laravel::Result<()> {
    shortcut.open(&deploy_modal()).await?;
    Ok(())
}

async fn quote(shortcut: Shortcut) -> laravel::Result<()> {
    let text = shortcut
        .message
        .as_ref()
        .and_then(|message| message.text.clone())
        .unwrap_or_default();
    shortcut
        .respond(Reply::in_channel(format!("> {text}")))
        .await
}

async fn action(action: BlockAction) -> laravel::Result<()> {
    action.open(&deploy_modal()).await?;
    Ok(())
}

/// The signature headers of `body`, signed `age` seconds ago.
pub fn sign(body: &str, age: u64) -> (String, String) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let timestamp = (now - age).to_string();
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(SECRET.as_bytes()).unwrap();
    mac.update(format!("v0:{timestamp}:{body}").as_bytes());
    let signature = format!("v0={}", hex::encode(mac.finalize().into_bytes()));
    (timestamp, signature)
}

/// Post `body` to the events URL, signed now, as Slack sends it.
pub async fn send(app: &Application, content_type: &str, body: String) -> TestResponse {
    let (timestamp, signature) = sign(&body, 0);
    app.post("/slack/events")
        .header("content-type", content_type)
        .header("x-slack-request-timestamp", &timestamp)
        .header("x-slack-signature", &signature)
        .body(body)
        .await
}

/// An `event_callback` with this event, from workspace `team`.
pub fn envelope(event_id: &str, team: &str, event: Value) -> Value {
    json!({
        "token": "verification-token",
        "team_id": team,
        "api_app_id": "A1",
        "event": event,
        "type": "event_callback",
        "event_id": event_id,
        "event_time": 1_765_000_000,
        "authorizations": [{ "enterprise_id": null, "team_id": team, "user_id": "U0BOT", "is_bot": true, "is_enterprise_install": false }],
    })
}

pub async fn event(app: &Application, envelope: &Value) -> TestResponse {
    send(app, "application/json", envelope.to_string()).await
}

/// A slash command, as Slack's form sends it.
pub async fn command(app: &Application, command: &str, text: &str, team: &str) -> TestResponse {
    let form = serde_urlencoded::to_string([
        ("token", "verification-token"),
        ("team_id", team),
        ("team_domain", "acme"),
        ("channel_id", "C1"),
        ("channel_name", "ops"),
        ("user_id", "U1"),
        ("user_name", "taylor"),
        ("command", command),
        ("text", text),
        ("api_app_id", "A1"),
        ("is_enterprise_install", "false"),
        ("response_url", RESPONSE_URL),
        ("trigger_id", "1.2.trigger"),
    ])
    .unwrap();
    send(app, "application/x-www-form-urlencoded", form).await
}

/// An interaction, as Slack's form sends its payload.
pub async fn interaction(app: &Application, payload: &Value) -> TestResponse {
    let form = serde_urlencoded::to_string([("payload", payload.to_string())]).unwrap();
    send(app, "application/x-www-form-urlencoded", form).await
}

/// Slack's answer to any Web API method: `ok`, with the fields each method returns.
pub fn slack_ok() -> FakeResponse {
    client::response().json(json!({
        "ok": true,
        "channel": "C1",
        "ts": "1700000000.000200",
        "message_ts": "1700000000.000300",
        "view": { "id": "V1", "hash": "h1" },
    }))
}

/// Answer the Web API and response URLs.
pub fn fake_slack() -> client::HttpFake {
    client::fake()
        .with("slack.com/api/*", slack_ok())
        .with("hooks.slack.com/*", client::response().body("ok"))
        .prevent_stray_requests()
}

/// The Web API methods called, in order, as `method` and JSON body.
pub fn calls(http: &client::HttpFake) -> Vec<(String, Value)> {
    http.sent()
        .iter()
        .filter_map(|request| {
            let method = request
                .url()
                .strip_prefix("https://slack.com/api/")?
                .to_owned();
            Some((method, body(request)))
        })
        .collect()
}

/// A request's body, as JSON, or as a form's fields.
pub fn body(request: &Request) -> Value {
    request.json().unwrap_or_else(|_| request.data())
}

/// A token store in memory.
#[derive(Default)]
pub struct MemoryStore(pub Mutex<HashMap<(String, String), Installation>>);

fn key(workspace: &Workspace) -> (String, String) {
    let (enterprise, team) = workspace.key();
    (enterprise.to_owned(), team.to_owned())
}

#[async_trait]
impl TokenStore for MemoryStore {
    async fn save(&self, installation: &Installation) -> laravel::Result<()> {
        self.0
            .lock()
            .unwrap()
            .insert(key(&installation.workspace), installation.clone());
        Ok(())
    }

    async fn find(&self, workspace: &Workspace) -> laravel::Result<Option<Installation>> {
        Ok(self.0.lock().unwrap().get(&key(workspace)).cloned())
    }

    async fn delete(&self, workspace: &Workspace) -> laravel::Result<()> {
        self.0.lock().unwrap().remove(&key(workspace));
        Ok(())
    }
}

/// An installation in `team` with this bot token.
pub fn installation(team: &str, token: &str) -> Installation {
    Installation {
        bot_token: token.into(),
        bot_user_id: "U0BOT".into(),
        scopes: vec!["chat:write".into()],
        app_id: "A1".into(),
        workspace: Workspace::team(team),
        team_name: Some(format!("Team {team}")),
        enterprise_name: None,
        user_id: "U1".into(),
        webhook: None,
    }
}
