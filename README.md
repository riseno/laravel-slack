# laravel-slack

Interactive Slack apps for [Laravel Rust](https://laravel.com/rust), built the way [Bolt](https://docs.slack.dev/tools/bolt-js) builds them.

## Why

The framework's [`laravel::slack`](https://laravel.com/rust/docs/slack) sends Block Kit notifications and runs the `#[slack::action]` behind their buttons. This crate adds the rest of a Slack app: slash commands, events, modals with validation, shortcuts, App Home, a typed Web API client, the OAuth install and Socket Mode. Both work in one app.

## Requirements

Rust 1.99 or newer and `laravel-rust` 0.7.0. For `laravel-rust` 0.5, use `laravel-slack = "0.4"`; for 0.4, use `laravel-slack = "0.3"`; for 0.3, use `"0.2"`; for 0.2, use laravel-slack 0.1.x.

## Install

```toml
laravel-slack = "0.5"
```

## At a glance

```rust
// src/app.rs: the provider, with a callback that registers your handlers.
providers.add(SlackServiceProvider::new(|slack| {
    slack
        .command("/deploy", deploy)             // answers within Slack's three seconds
        .queued_command("/report", report)      // answers later, from the queue
        .event(mentioned)                       // an Event<AppMention>, on the queue
        .view("deploy", submitted)              // a modal's submission
        .shortcut("quick_deploy", quick_deploy) // a global or message shortcut
        .action("home_deploy", from_home)       // a button or menu, by action ID
        .home(home);                            // the App Home tab
}));

// Answer a command, open a modal, and check what it submits.
Ok(Reply::in_channel(format!("Deploying {}…", command.text)))
command.open(&View::modal("Deploy").callback_id("deploy").input(Input::text("version", "Version"))).await?;
let deploy: Deploy = submission.validate().await?;
Ok(ViewResponse::errors([("version", "Start the version with a v.")]))

// Call the Web API with the bot token of the request's workspace.
let client = command.client(); // or SlackClient::from_config()? for SLACK_BOT_TOKEN
let posted = client.chat_post_message("C0123ABC", "Deployed").await?;
client.reactions_add(&posted.channel, &posted.ts, "rocket").await?;
```

Every public item, config key, route and error is in [docs/api.md](docs/api.md), and on [docs.rs](https://docs.rs/laravel-slack).

## Contents

- [Setting up the Slack app](#setting-up-the-slack-app)
- [Registering handlers](#registering-handlers)
- [Answering slash commands](#answering-slash-commands)
- [Handling events](#handling-events)
- [Opening modals](#opening-modals)
- [Handling shortcuts and buttons](#handling-shortcuts-and-buttons)
- [Publishing the Home tab](#publishing-the-home-tab)
- [Calling the Web API](#calling-the-web-api)
- [Installing in many workspaces](#installing-in-many-workspaces)
- [Developing over Socket Mode](#developing-over-socket-mode)
- [Testing your app](#testing-your-app)
- [Trying it out](#trying-it-out)
- [Limits](#limits)
- [Testing the crate](#testing-the-crate)

## Setting up the Slack app

Create the app at [api.slack.com/apps](https://api.slack.com/apps), and send everything Slack sends to one URL, as Bolt does.

```ini
# Basic Information → Signing Secret
SLACK_SIGNING_SECRET=your-signing-secret
# OAuth & Permissions → Bot User OAuth Token, once the app is installed
SLACK_BOT_TOKEN=xoxb-...
```

- Set `https://your-app.com/slack/events` as the Request URL of **Event Subscriptions**, of each **Slash Command**, and of **Interactivity & Shortcuts**. The route answers Slack's `url_verification`. `SLACK_EVENTS_PATH` moves it.
- If Interactivity pointed at a `slack::interactions` route before, point it here too. Clicks on Laravel's `Button::action` still reach their `#[slack::action]`.
- Under **OAuth & Permissions**, add the [bot scopes](docs/api.md#bot-scopes) for what the app does, then install the app.
- The route sits outside the `web` group, with no session and no CSRF check: Slack's signature takes the CSRF token's place. [What it answers](docs/api.md#routes).
- Tokens, secrets and the secret paths of response URLs stay out of the logs. [How](docs/api.md#secrets-in-logs).
- `examples/slack-demo/manifest.yml` sets up the demo app in one paste.

## Registering handlers

Register the provider in `src/app.rs`, with a callback that registers each handler on the app's `Slack`.

```rust
use laravel::Application;
use laravel_slack::{Slack, SlackServiceProvider};

let app = Application::configure().with_providers(|providers| {
    providers.add(SlackServiceProvider::new(handlers));
});

fn handlers(slack: &mut Slack) {
    slack.command("/deploy", deploy).event(mentioned);
}
```

- Handlers that answer Slack run while it waits up to three seconds: those of commands, modals, shortcuts and actions. Event handlers and queued commands run on the queue.
- [Every registration method](docs/api.md#registering-handlers).

## Answering slash commands

A command's handler answers with a `Reply` within three seconds, or runs on the queue and answers later.

```rust
use laravel::slack::{Message, Section};
use laravel_slack::{Command, Reply};

async fn deploy(command: Command) -> laravel::Result<Reply> {
    if command.text.is_empty() {
        return Ok(Reply::ephemeral("Usage: `/deploy <service>`"));
    }

    Ok(Reply::in_channel(
        Message::new(format!("Deploying {}", command.text)).section(Section::new(format!("*{}* is on its way.", command.text))),
    ))
}

async fn report(command: Command) -> laravel::Result<()> {
    let report = build_report(&command.channel_id).await?;

    command.respond(Reply::in_channel(report)).await
}

slack.command("/deploy", deploy).queued_command("/report", report);
```

- `Reply::ephemeral` answers only the user who typed it. `Reply::in_channel` answers the channel, which then sees the command too. `Reply::empty()` sends nothing.
- `queued_command` acknowledges the command at once and runs the handler on the queue. It answers with `respond`, up to five times within 30 minutes.
- A `Command` is serializable, so a job of your own may carry it and `respond` too. The crate encrypts the queued payload, and `Debug` leaves out the response URL, which is a secret.
- [A command's fields](docs/api.md#handler-inputs).

## Handling events

Event handlers run on the queue, once per event ID, so Slack's three seconds never count them.

```rust
use laravel_slack::{AppMention, Event, ReactionAdded};

async fn mentioned(event: Event<AppMention>) -> laravel::Result<()> {
    event.client().reactions_add(&event.channel, &event.ts, "eyes").await?;
    Ok(())
}

async fn reacted(event: Event<ReactionAdded>) -> laravel::Result<()> {
    if event.reaction == "rocket" {
        let channel = event.item.channel.as_deref().unwrap_or_default();
        event.client().chat_post_message(channel, "To the moon!").await?;
    }
    Ok(())
}

slack.event(mentioned).event(reacted).message_subtype("message_changed", edited);
```

- `event` routes by the type its handler takes. `message_subtype` routes one subtype of `MessageEvent`, which otherwise gets every subtype, the app's own `bot_message`s included.
- `Event<E>` dereferences to the event, and has its `event_id`, `event_time`, `workspace` and `client()`.
- Built-in types: `AppMention`, `MessageEvent`, `ReactionAdded`, `MemberJoinedChannel` and `AppHomeOpened`. [Their fields](docs/api.md#events).
- For any other type, implement `EventType` for a struct of yours:

  ```rust
  #[derive(serde::Deserialize)]
  pub struct ChannelCreated {
      pub channel: serde_json::Value,
  }

  impl laravel_slack::EventType for ChannelCreated {
      const TYPE: &'static str = "channel_created";
  }
  ```

- Slack sends an event again when it gets no answer within three seconds. The route keeps each event ID in the cache for an hour, and queues nothing for an event it has seen. When the queue refuses a job, the route answers `500` and forgets the ID, so Slack's retry is taken.

## Opening modals

A modal collects input, and its submission's handler checks it with Laravel's validation within three seconds.

```rust
use laravel::slack::Section;
use laravel::time::civil::Date;
use laravel::validation::Validate;
use laravel_slack::{Command, Input, Reply, View, ViewResponse, ViewSubmission};

fn deploy_modal(channel: &str) -> View {
    View::modal("Deploy")
        .callback_id("deploy")
        .submit("Deploy")
        .private_metadata(channel)
        .section(Section::new("Pick what to ship."))
        .input(Input::select("service", "Service", [("API", "api"), ("Web", "web")]))
        .input(Input::text("version", "Version").placeholder("v1.2.3"))
        .input(Input::date("on", "Date").optional())
}

async fn open(command: Command) -> laravel::Result<Reply> {
    command.open(&deploy_modal(&command.channel_id)).await?;
    Ok(Reply::empty())
}

#[derive(serde::Deserialize, Validate)]
struct Deploy {
    #[validate(required, one_of(["api", "web"]))]
    service: String,
    #[validate(required, starts_with("v"))]
    version: String,
    on: Option<Date>,
}

async fn submitted(submission: ViewSubmission) -> laravel::Result<ViewResponse> {
    let deploy: Deploy = submission.validate().await?;
    if deploy.service == "web" && deploy.on.is_none() {
        return Ok(ViewResponse::errors([("on", "Pick a date for the web.")]));
    }

    submission.client().chat_post_message(&submission.private_metadata, format!("Deploying {}", deploy.service)).await?;
    Ok(ViewResponse::Close)
}

slack.command("/deploy", open).view("deploy", submitted);
```

- A `View` is a modal or a Home tab. Its layout blocks are Laravel's own builders, and `input` takes an `Input`: `text`, `select`, `date` or `users`. [Every builder method](docs/api.md#views).
- An input's block ID names its value and its error, so name it as the field it fills.
- `callback_id` routes the submission. `private_metadata` carries a value of yours, such as a channel. `notify_on_close` sends `view_closed` to `slack.view_closed("deploy", closed)`.
- `validate::<T>()` checks the values against `T`'s `#[validate(..)]` rules, then decodes them into `T`. `decode::<T>()` only decodes.
- When the handler fails with Laravel's `InvalidInput`, from `validate` or `invalid!`, Slack shows each field's first message under its input. Any other error is a `500`, which Slack shows as a failure.

| `ViewResponse` | Slack |
| --- | --- |
| `Close`, the default | Closes the submitted view |
| `Clear` | Closes the whole modal |
| `Update(view)` | Replaces the submitted view |
| `Push(view)` | Shows another view on top, up to three |
| `errors([(block_id, message)])` | Keeps the view open, with each message under its input |

## Handling shortcuts and buttons

Shortcuts and buttons run within three seconds, usually to open a modal.

```rust
use laravel_slack::{BlockAction, Shortcut};

async fn quick_deploy(shortcut: Shortcut) -> laravel::Result<()> {
    shortcut.open(&deploy_modal("")).await?;
    Ok(())
}

async fn from_home(action: BlockAction) -> laravel::Result<()> {
    action.open(&deploy_modal("")).await?;
    Ok(())
}

slack.shortcut("quick_deploy", quick_deploy).action("home_deploy", from_home);
```

- `shortcut` routes global and message shortcuts by the callback ID set in the app's settings. A message shortcut has the `message` and `channel_id`, and `respond` answers in that channel.
- `action` routes buttons and menus by action ID, in a message, a modal or a Home tab. A `BlockAction` has the `value()`, the `view_id` and `view_hash` for `views_update`, and `open` and `respond`.
- Every other click goes on to Laravel's `slack::interactions`, which runs the `#[slack::action]` of a `Button::action` or menu. Laravel's action IDs look like `name#hash`, so give yours no `#`.

## Publishing the Home tab

`slack.home` renders the App Home tab, and publishes it, whenever someone opens it.

```rust
use laravel_slack::{AppHomeOpened, Event, View};

async fn home(opened: Event<AppHomeOpened>) -> laravel::Result<View> {
    Ok(View::home().header("Deploys").section(format!("Welcome back, <@{}>.", opened.user)))
}

slack.home(home);
```

- It runs on the queue, and publishes with `views.publish`. It skips the Messages tab, which sends `app_home_opened` too.
- Turn on the **Home Tab** under **App Home**, and subscribe to `app_home_opened`.

## Calling the Web API

`SlackClient` calls Slack's Web API through Laravel's HTTP client, with typed answers.

```rust
use laravel::slack::{Message, Section};
use laravel_slack::{SlackClient, Upload};

let client = SlackClient::from_config()?; // SLACK_BOT_TOKEN, or SlackClient::new(token)
let posted = client.chat_post_message("C0123ABC", Message::new("Deployed").section(Section::new("*api* is live"))).await?;
client.reactions_add(&posted.channel, &posted.ts, "rocket").await?;
client.upload(Upload::new("report.csv", csv).channel("C0123ABC").comment("This week's deploys")).await?;
```

- Inside a handler, use the input's `client()`, which has the bot token of the request's workspace.
- Each method is the Web API method of the same name, such as `chat_post_message` for `chat.postMessage`. `call` and `call_form` reach any other. [Every method](docs/api.md#the-web-api-client).
- A message is Laravel's `Message`, a string or `Markdown`.
- `client::fake()` answers every call in tests, and each call is an `http_client` span.
- A `429` is tried again after its `Retry-After`, up to three attempts, while the wait fits in the `slack` section's `timeout`, ten seconds by default. A longer wait is `Error::RateLimited`, and a queued handler that fails with it goes back on the queue for that long.
- Slack's `ok: false` is `Error::Api { method, error, needed }`, such as `missing_scope` with the scope it needs. [Every error](docs/api.md#errors).

## Installing in many workspaces

The OAuth install lets other workspaces add the app, and a token store keeps each one's bot token.

```ini
SLACK_CLIENT_ID=1234567890.1234567890
SLACK_CLIENT_SECRET=your-client-secret
SLACK_SCOPES=commands,chat:write,app_mentions:read
```

```rust
// With the `database` feature:
slack.token_store(laravel_slack::DatabaseTokenStore);
```

1. Under **OAuth & Permissions** → **Redirect URLs**, add `https://your-app.com/slack/oauth_redirect`. It must be HTTPS.
2. Under **Manage Distribution**, remove hard-coded information and activate public distribution.
3. Copy the **Client ID** and **Client Secret** from **Basic Information**.

- With `SLACK_CLIENT_ID` set, the provider registers `GET /slack/install` and `GET /slack/oauth_redirect` in the `web` group. Link an **Add to Slack** button to the first.
- The redirect checks the session's `state`, exchanges the code with `oauth.v2.access`, saves the `Installation` in the token store, and sends the browser to `SLACK_INSTALLED_URL`. `exchange(code)` does the exchange for an install flow of your own. [The install's settings](docs/api.md#configuration).
- Each handler's client has the token of its own workspace, found by `team_id`, or by `enterprise_id` alone for an app installed on a whole Enterprise organization. A workspace without an installation gets a client without a token, whose calls Slack refuses with `not_authed`. Without a store, every client has `SLACK_BOT_TOKEN`.
- `app_uninstalled`, and a `tokens_revoked` for the bot, delete the workspace's installation.
- The `database` feature adds `DatabaseTokenStore` and the migration of its `slack_installations` table, which `migrate` runs with yours. Each row is encrypted with `APP_KEY`. Enable your driver's feature too, such as `laravel-rust`'s `database-postgres`, since `laravel-rust` 0.7.0's `database` doesn't build without one.
- To keep the tokens elsewhere, implement `TokenStore` with `#[async_trait]`.

## Developing over Socket Mode

`slack:socket` receives everything over a WebSocket, so the app needs no public URL.

```sh
cargo run -- slack:socket
```

1. Under **Socket Mode**, enable it. Slack then sends nothing to the request URLs.
2. Under **Basic Information** → **App-Level Tokens**, generate a token with the `connections:write` scope, and set `SLACK_APP_TOKEN` to its `xapp-…`.

- It feeds each event, command and interaction to the same handlers as the route, and acknowledges each with the command's reply or the modal's `response_action`.
- It connects again when Slack refreshes the connection, and stops when Socket Mode is turned off or on Ctrl+C. A payload whose handler fails isn't acknowledged, so Slack sends it again.
- Keep `SLACK_SIGNING_SECRET` set. `slack::interactions` takes only signed requests, so the crate signs each `Button::action` click again before it hands it on.
- Apps in Socket Mode can't be listed in the Slack Marketplace.

## Testing your app

Fake Slack with `client::fake()`, and sign the requests you send to the route as Slack does.

```rust
use hmac::{Hmac, KeyInit, Mac};
use laravel::http::client;
use laravel::testing::prelude::*;
use sha2::Sha256;

#[laravel::test]
async fn deploy_answers_in_the_channel(app: Application) {
    let _http = client::fake().with("slack.com/api/*", json!({ "ok": true }));
    let body = "command=%2Fdeploy&text=api&team_id=T1&channel_id=C1&user_id=U1&trigger_id=t&response_url=https%3A%2F%2Fhooks.slack.com%2Fcommands%2F1";
    let timestamp = laravel::now().timestamp().as_second().to_string();
    let mut mac = Hmac::<Sha256>::new_from_slice(b"your-test-signing-secret").unwrap();
    mac.update(format!("v0:{timestamp}:{body}").as_bytes());

    let response = app
        .post("/slack/events")
        .header("content-type", "application/x-www-form-urlencoded")
        .header("x-slack-request-timestamp", &timestamp)
        .header("x-slack-signature", &format!("v0={}", hex::encode(mac.finalize().into_bytes())))
        .body(body)
        .await;

    response.assert_ok();
    assert_eq!(response.json()["response_type"], "in_channel");
}
```

- Set `SLACK_SIGNING_SECRET` to the test's secret.
- Add `hmac = "0.13"`, `sha2 = "0.11"` and `hex = "0.4"` to your dev-dependencies. They're already in Laravel's dependency tree.
- The testing environment runs queued jobs at once, so an event's handler has run when the request returns.

## Trying it out

`examples/slack-demo` is an app set up as this README says, to try in a workspace of your own.

```sh
cargo run --example slack-demo -- slack:socket
```

- `/deploy [service]` opens a modal that Laravel validates, then posts the deploy.
- `/deploys` answers from the queue.
- A mention gets :eyes: and a reply with a Laravel `Button::action`.
- The Home tab lists the last deploys, with a button that opens the modal, as the **Deploy** shortcut does.
- `/` links to the OAuth install.

It keeps everything in memory. CI builds it and `tests/demo.rs` drives it, but this repository's tests never contact Slack. To run it:

1. At [api.slack.com/apps](https://api.slack.com/apps), choose **Create New App** → **From a manifest**. Pick a workspace where you may install apps, such as a free developer sandbox, and paste `examples/slack-demo/manifest.yml`. It turns on Socket Mode.
2. Under **Basic Information**, generate an app-level token with `connections:write`, and copy it and the **Signing Secret**. Under **Install App**, install the app and copy the **Bot User OAuth Token**.
3. In `examples/slack-demo`, run `cp .env.example .env && chmod 600 .env`, and fill in `SLACK_APP_TOKEN`, `SLACK_SIGNING_SECRET` and `SLACK_BOT_TOKEN`.
4. Run the command above there. In Slack, try `/deploy api`, and submit a version without a leading `v` to see Laravel's message under the input, then `v1.0.0`. Try `/deploys`, mention the app and press **Thanks!** in its reply, and press **Deploy** on its **Home** tab.
5. For HTTP and the OAuth install, run a tunnel, such as `cloudflared tunnel --url http://127.0.0.1:8000`, and `cargo run --example slack-demo` for the server. Turn Socket Mode off, set the tunnel's `https://…/slack/events` as each request URL, and add `https://…/slack/oauth_redirect` under **Redirect URLs**. Set `SLACK_CLIENT_ID` and `SLACK_CLIENT_SECRET`.
6. To install in a second workspace, activate public distribution, open the tunnel's `/` there, and press **Add to Slack**.

## Limits

What the crate can't do, or doesn't do yet.

- **No limits check before sending.** Laravel's `Message::check` is private, so a message over Slack's limits fails with Slack's own error, and so does a modal view, with `invalid_arguments`.
- **`Button::action` works in messages only.** `slack::interactions` answers a click in a modal or a Home tab with a `400`, so route those with `slack.action`.
- **Some payloads get an empty answer.** `block_suggestion`, for an `external_select`'s options, and the legacy `interactive_message` and dialogs.
- **Bot tokens only.** The install asks for no `user_scope`, and doesn't rotate tokens.
- **No workflow or assistant events built in.** Workflow steps, custom functions (`function_executed`) and `assistant_thread_started` need an `EventType` of your own.
- **One Socket Mode connection.** No more than one at a time, and no `debug_reconnects`.
- **Other Web API families through `call`.** Message `metadata`, `unfurl` and the rest go through `call` and `call_form`.

## Testing the crate

The unit tests sit next to the code they test, and the integration tests drive the crate through Laravel's test client.

```sh
cargo test --all-features
```

| Tests | Cover |
| --- | --- |
| `src/` | The signature against Slack's own example, command forms, replies, view JSON, state values, `response_action`s, event routes, workspace keys, Socket Mode frames, and a job released for a long `Retry-After` |
| `tests/events.rs` | Signed and refused requests, a cross-site one without a CSRF token, `url_verification`, each event type, retries, a refused queue, the Home tab, and bodies that aren't Slack's |
| `tests/commands.rs` | Commands answered at once and from the queue |
| `tests/modals.rs` | A modal's validation errors and submission, shortcuts, a Home tab button, and `view_closed` |
| `tests/web_api.rs` | Every Web API method against `client::fake()`, Slack's refusals, and `429`s |
| `tests/oauth.rs` | The install, a forged or used `state`, a cancelled install, an organization's install, per-workspace tokens, and uninstalls |
| `tests/token_store.rs` | `DatabaseTokenStore` on SQLite, with the `database` feature |
| `tests/socket.rs` | `slack:socket` against a local WebSocket server, and each acknowledgment |
| `tests/builtin.rs` | Laravel's `Button::action` and `Select`, through this crate's route and `slack::interactions`' own |
| `tests/leaks.rs` | No secret in any span or log line, at any level |
| `tests/demo.rs` | The demo app |

## License

MIT. See [LICENSE](LICENSE).
