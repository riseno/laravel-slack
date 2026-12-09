# laravel-slack

Interactive Slack apps for [Laravel Rust](https://laravel.com/rust), in the way [Bolt](https://docs.slack.dev/tools/bolt-js) builds them: slash commands, the Events API, modals with validation, shortcuts, App Home, a typed Web API client, the OAuth install for many workspaces, and Socket Mode for development without a public URL. It sits next to the framework's own [`laravel::slack`](https://laravel.com/rust/docs/slack), which sends Block Kit messages as notifications and runs the `#[slack::action]` behind their buttons and menus, and both work in the same app.

Requires Rust 1.99 or newer and `laravel-rust` 0.3.0:

```toml
laravel-slack = "0.2"
```

laravel-slack 0.1.x is for `laravel-rust` 0.2.

Register the provider in `src/app.rs`, with a callback that registers your handlers:

```rust
use laravel_slack::{AppMention, Command, Event, Reply, Slack, SlackServiceProvider};

.with_providers(|providers| {
    providers.add(SlackServiceProvider::new(slack));
})

fn slack(slack: &mut Slack) {
    slack.command("/deploy", deploy).event(mentioned);
}

async fn deploy(command: Command) -> laravel::Result<Reply> {
    Ok(Reply::in_channel(format!("Deploying {}…", command.text)))
}

async fn mentioned(event: Event<AppMention>) -> laravel::Result<()> {
    event.client().reactions_add(&event.channel, &event.ts, "eyes").await?;
    Ok(())
}
```

## How it fits with `laravel::slack`

The crate reuses what the framework makes public, and mirrors what it keeps private:

| From `laravel::slack` | Used for |
| --- | --- |
| `Message`, `Section`, `Button`, `Select`, the other blocks, `markdown!`, `mention`, `link` | Every message the Web API client posts, every command reply, and the layout blocks of a modal or Home tab. Strings are escaped as in a notification |
| `slack::interactions` | Every click on a `Button::action` or menu with a `#[slack::action]`: the crate's request URL hands those `block_actions` on to it, so they run as they do today |
| `slack::authorize_url` | The consent screen URL of the OAuth install |
| `SLACK_BOT_TOKEN`, `SLACK_SIGNING_SECRET`, `SLACK_CLIENT_ID`, `SLACK_CLIENT_SECRET` and the request `timeout` | The framework's `slack` config section, read as it is |
| Laravel's HTTP client, queue, cache, validation, session, crypt and database | Every call to Slack, the handlers that run later, the event IDs already seen, modal validation, the OAuth `state`, the queued payloads and the stored tokens |

| Mirrored | Why |
| --- | --- |
| The `v0` signature check, five minutes either way | `verify` is private in `laravel-rust-notifications` 0.3.0, `src/slack/interaction.rs`, and so is the HMAC helper it calls, `laravel_core::crypt::hmac`, which the `laravel` facade doesn't re-export |
| Posting to a response URL | `Interaction::respond` is private in the same file, and `Interaction` only comes from a button click |
| The `oauth.v2.access` exchange | `slack::install`'s `Installation` has no Enterprise organization, and an organization's install, whose `team` is `null`, doesn't decode into it (`src/slack/install.rs`) |

Two things it can't reuse: a message's limits check, `Message::check`, is `pub(crate)` (`src/slack/check.rs`), so a message over Slack's limits that the Web API client posts fails with Slack's own error rather than before it's sent. And `Button::action` buttons only run in messages: `slack::interactions` answers a click in a modal or a Home tab, whose container has no channel, with a `400`. Route those by action ID with [`Slack::action`](#shortcuts-and-actions) instead.

## Setting up the Slack app

Create the app at [api.slack.com/apps](https://api.slack.com/apps). The provider registers one route, `POST /slack/events`, for everything Slack sends over HTTP, as Bolt does, so the same URL goes in each place:

| App settings | Request URL |
| --- | --- |
| **Event Subscriptions** → Enable Events | `https://your-app.com/slack/events`. Slack checks it with a `url_verification`, which the route answers |
| **Slash Commands** → each command | `https://your-app.com/slack/events` |
| **Interactivity & Shortcuts** → Interactivity | `https://your-app.com/slack/events`, which also takes the clicks of Laravel's `Button::action`. If you pointed it at a `slack::interactions` route before, point it here: that route keeps working, but only gets what Slack sends it |

Copy the **Signing Secret** from **Basic Information** into `SLACK_SIGNING_SECRET`. Then add the bot scopes for what the app does, under **OAuth & Permissions**, and install the app, which gives the bot token for `SLACK_BOT_TOKEN`:

| Feature | Bot scopes | Also |
| --- | --- | --- |
| Slash commands, shortcuts | `commands` | Create each command; create each shortcut under **Interactivity & Shortcuts** with its callback ID |
| `app_mention` | `app_mentions:read` | Subscribe to the bot event `app_mention` |
| `message` | `channels:history`, `groups:history`, `im:history`, `mpim:history`, for the conversations you subscribe to | Subscribe to `message.channels`, `message.groups`, `message.im` or `message.mpim` |
| `reaction_added` | `reactions:read` | Subscribe to `reaction_added` |
| `member_joined_channel` | `channels:read`, `groups:read` | Subscribe to `member_joined_channel` |
| App Home | none | Turn on the **Home Tab** under **App Home**, and subscribe to `app_home_opened` |
| Uninstalls, with a token store | none | Subscribe to `app_uninstalled` and `tokens_revoked` |
| `chat.*` | `chat:write`, and `chat:write.public` to post in public channels the app isn't in | Turn on the **Messages Tab** to post to a user ID |
| `conversations.list`, `conversations.info` | `channels:read`, `groups:read`, `im:read`, `mpim:read` | |
| `conversations.history`, `conversations.replies` | `channels:history`, `groups:history`, `im:history`, `mpim:history` | |
| `conversations.join` | `channels:join` | |
| `conversations.open` | `im:write`, `mpim:write` | |
| `users.info`, `users.lookupByEmail` | `users:read`, and `users:read.email` for the email | |
| `reactions.add` | `reactions:write` | |
| `files.*` | `files:write` | |
| Modals, `views.*`, `auth.test` | none | Turn on **Interactivity** |

`examples/slack-demo/manifest.yml` is a manifest that sets up the demo app in one paste.

```ini
SLACK_SIGNING_SECRET=your-signing-secret
SLACK_BOT_TOKEN=xoxb-...
# Moves the route. The default.
SLACK_EVENTS_PATH=/slack/events
```

## Slash commands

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
```

`slack.command("/deploy", deploy)` answers within Slack's three seconds: `Reply::ephemeral` for the user who typed it, `Reply::in_channel` for the channel, which then sees the command too, or `Reply::empty()`. A `Command` has the `text`, `user_id`, `channel_id`, `team_id`, `enterprise_id`, `trigger_id` and `api_app_id` Slack sends, `client()` with the bot token of its workspace, and `open(&view)` for a modal.

For work that takes longer, `slack.queued_command("/report", report)` acknowledges the command at once and runs `report` on the queue, which answers through the command's response URL, up to five times within 30 minutes:

```rust
async fn report(command: Command) -> laravel::Result<()> {
    let report = build_report(&command.channel_id).await?;

    command.respond(Reply::in_channel(report)).await
}
```

A `Command` is serializable, so a job of your own may carry it and `respond` from there too. Its `Debug` output leaves the response URL out, which is a secret, and the crate encrypts the queued payload, as `laravel::slack` encrypts an action's.

## Events

```rust
use laravel_slack::{Event, MessageEvent, ReactionAdded};

async fn reacted(event: Event<ReactionAdded>) -> laravel::Result<()> {
    if event.reaction == "rocket" {
        let channel = event.item.channel.as_deref().unwrap_or_default();
        event.client().chat_post_message(channel, "To the moon!").await?;
    }
    Ok(())
}

slack.event(reacted).message_subtype("message_changed", edited);
```

`slack.event` routes by the type its handler takes, and runs the handler on the queue. The route acknowledges the event first, so Slack's three seconds don't count the handler. `Event<E>` dereferences to the event, and has its `event_id`, `event_time`, `workspace`, and `client()` with the bot token of that workspace.

| Type | Event |
| --- | --- |
| `AppMention` | `app_mention` |
| `MessageEvent` | `message`, with every subtype, including the app's own `bot_message`s. `message_subtype` routes one subtype |
| `ReactionAdded` | `reaction_added` |
| `MemberJoinedChannel` | `member_joined_channel` |
| `AppHomeOpened` | `app_home_opened`, which [`slack.home`](#app-home) handles for you |

Any other type is a struct of yours that implements `EventType`:

```rust
#[derive(serde::Deserialize)]
pub struct ChannelCreated {
    pub channel: serde_json::Value,
}

impl laravel_slack::EventType for ChannelCreated {
    const TYPE: &'static str = "channel_created";
}
```

Slack sends an event again when the route doesn't answer within three seconds, with `X-Slack-Retry-Num`. The route keeps each event ID for an hour in the cache, and an event it has seen queues nothing. When the queue refuses a job, the route answers `500` and forgets the ID, so Slack's retry is taken. `app_rate_limited` is acknowledged.

## Modals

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
    #[validate(required, one_of("api", "web"))]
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

A `View` is a modal or a Home tab. Its `header`, `section`, `divider`, `context`, `actions` and `block` take Laravel's own builders, and `input` takes an `Input`: `text`, with `multiline`, `select` of `(label, value)` options, `date`, and `users`, each with `placeholder`, `initial`, `optional` and `hint`. An input's block ID names its value and its error, so name it as the field it fills. `callback_id` routes the submission, `private_metadata` carries a value of yours, such as a channel, and `notify_on_close` sends `view_closed`. The client opens it with `views_open(trigger_id, &view)`, `views_push`, `views_update(view_id, hash, &view)` and `views_publish`.

`slack.view("deploy", submitted)` answers the submission of modals with that callback ID within three seconds. `ViewSubmission::values()` holds each input's value under its block ID, a string for text, a menu's option value, a date or a user, and a list for a multi-select, with empty inputs left out. `validate::<T>()` checks them against `T`'s `#[validate(..)]` rules with Laravel's validation, then decodes them into `T`, and `decode::<T>()` only decodes.

| `ViewResponse` | Slack |
| --- | --- |
| `Close`, the default | Closes the submitted view |
| `Clear` | Closes the whole modal |
| `Update(view)` | Replaces the submitted view |
| `Push(view)` | Shows another view on top, up to three |
| `Errors(..)`, from `ViewResponse::errors([(block_id, message)])` | Keeps the view open with each message under its input |

When the handler fails with Laravel's `InvalidInput`, as `validate` does or `laravel::validation::invalid!` returns, the route answers with `response_action: errors`, each field's first message under the input of that block ID. Any other error is a `500`, which Slack shows as a failure. `slack.view_closed("deploy", closed)` gets `ViewClosed`, with `is_cleared` when the whole modal closed.

## Shortcuts and actions

```rust
async fn quick_deploy(shortcut: Shortcut) -> laravel::Result<()> {
    shortcut.open(&deploy_modal("")).await?;
    Ok(())
}

slack.shortcut("quick_deploy", quick_deploy).action("home_deploy", from_home);
```

`slack.shortcut` routes global and message shortcuts by the callback ID set in the app's settings, and runs the handler within three seconds, usually to open a modal. A message shortcut's `Shortcut` has the `message` and `channel_id`, and `respond` answers in that channel.

`slack.action` routes `block_actions` by action ID: a button or menu in a message, a modal or a Home tab, whose `BlockAction` has the `value()`, the `view_id` and `view_hash` for `views_update`, and `open` and `respond`. Every other click goes on to Laravel's `slack::interactions`, which runs the `#[slack::action]` of a `Button::action` or a menu, as it does without this crate. Laravel's buttons have action IDs of the form `name#hash`, so give yours no `#`.

## App Home

```rust
use laravel_slack::{AppHomeOpened, Event, View};

async fn home(opened: Event<AppHomeOpened>) -> laravel::Result<View> {
    Ok(View::home().header("Deploys").section(format!("Welcome back, <@{}>.", opened.user)))
}

slack.home(home);
```

When someone opens the app's Home tab, `slack.home` renders the view on the queue and publishes it with `views.publish`. It skips the Messages tab, which sends `app_home_opened` too.

## The Web API client

```rust
use laravel::slack::{Message, Section};
use laravel_slack::{SlackClient, Upload};

let slack = SlackClient::from_config()?; // SLACK_BOT_TOKEN, or SlackClient::new(token)
let posted = slack.chat_post_message("C0123ABC", Message::new("Deployed").section(Section::new("*api* is live"))).await?;
slack.reactions_add(&posted.channel, &posted.ts, "rocket").await?;
slack.upload(Upload::new("report.csv", csv).channel("C0123ABC").comment("This week's deploys")).await?;
```

Inside a handler, use the input's `client()`, which has the bot token of the workspace the request came from.

| Method | Calls |
| --- | --- |
| `chat_post_message(channel, message)`, `chat_post_ephemeral(channel, user, message)`, `chat_update(channel, ts, message)`, `chat_delete(channel, ts)`, `chat_schedule_message(channel, post_at, message)` | `chat.postMessage`, `chat.postEphemeral`, `chat.update`, `chat.delete`, `chat.scheduleMessage`, with Laravel's `Message`, a string or `Markdown` |
| `conversations_list(types, cursor)`, `conversations_history(channel, cursor)`, `conversations_replies(channel, ts, cursor)` | One page of 200, as a `Page` with its `next_cursor` |
| `conversations_info(channel)`, `conversations_join(channel)`, `conversations_open(&[user])` | `conversations.info`, `.join` and `.open` |
| `users_info(user)`, `users_lookup_by_email(email)` | `users.info`, `users.lookupByEmail` |
| `reactions_add(channel, ts, name)` | `reactions.add` |
| `upload(upload)`, or `files_get_upload_url_external(filename, length)` and `files_complete_upload_external(file_id, &upload)` | Slack's upload flow: the URL, the bytes, then the share |
| `views_open`, `views_push`, `views_update`, `views_publish` | `views.*` |
| `auth_test()` | `auth.test` |
| `call(method, json)`, `call_form(method, form)` | Any other method, decoded into your own type |

Each call goes through Laravel's HTTP client, so `client::fake()` answers it in tests and each is an `http_client` span. A `429` is attempted again after its `Retry-After`, up to three attempts, while the wait fits in the `slack` section's `timeout`, ten seconds by default. A longer wait is `Error::RateLimited { retry_after }`, and a handler on the queue that fails with it is released back onto the queue for that long instead of failing. Slack's `ok: false` is `Error::Api { method, error, needed }`, such as `channel_not_found` or `missing_scope` with the scope it needs.

## Installing in many workspaces

```ini
SLACK_CLIENT_ID=1234567890.1234567890
SLACK_CLIENT_SECRET=your-client-secret
SLACK_SCOPES=commands,chat:write,app_mentions:read
# When the app has more than one Redirect URL.
SLACK_REDIRECT_URI=https://your-app.com/slack/oauth_redirect
# Where the browser goes after the install. The default.
SLACK_INSTALLED_URL=/
```

```rust
// With the `database` feature:
slack.token_store(laravel_slack::DatabaseTokenStore);
```

With `SLACK_CLIENT_ID` set, the provider registers `GET /slack/install` and `GET /slack/oauth_redirect` in the `web` group, which `SLACK_INSTALL_PATH` and `SLACK_REDIRECT_PATH` move. The first puts a random `state` in the session and sends the browser to Slack's consent screen for `SLACK_SCOPES`. The second checks the `state`, a `403` otherwise, answers a cancelled install with a `400`, exchanges the code with `oauth.v2.access`, saves the `Installation` in the token store and redirects to `SLACK_INSTALLED_URL`. Link to the first from an **Add to Slack** button. `laravel_slack::exchange(code)` makes the exchange for an install flow of your own.

1. Under **OAuth & Permissions** → **Redirect URLs**, add `https://your-app.com/slack/oauth_redirect`. It must be HTTPS.
2. Under **Manage Distribution**, remove hard-coded information and activate public distribution, so other workspaces can install the app.
3. Copy the **Client ID** and **Client Secret** from **Basic Information**.

A `TokenStore` saves, finds and deletes an `Installation`: its bot token, bot user, scopes, app, `workspace`, the installing user, and the incoming webhook when the app asks for `incoming-webhook`. With a store, each request's handler gets a client with the token of its own workspace, found by the request's `team_id`, or by its `enterprise_id` alone for an app installed on a whole Enterprise organization. A workspace without an installation gets a client without a token, whose calls Slack refuses with `not_authed`. Without a store, every client has `SLACK_BOT_TOKEN`. `app_uninstalled`, and a `tokens_revoked` for the bot, delete the workspace's installation.

The `database` feature adds `DatabaseTokenStore` and the migration of its `slack_installations` table, which `migrate` runs with your own. Each row is keyed by its organization and workspace, and holds the installation encrypted with `APP_KEY`. Enable the feature and your driver's, such as `laravel-rust`'s `database-postgres`, as `laravel-rust` 0.3.0's `database` doesn't build without a driver. Implement `TokenStore` with `#[async_trait]` to keep the tokens elsewhere.

## Socket Mode

```sh
cargo run -- slack:socket
```

`slack:socket` connects with an app-level token, calls `apps.connections.open` for a WebSocket URL, and feeds each event, slash command and interaction into the same handlers as the route, then sends its acknowledgment, with the command's reply or the modal's `response_action` as its payload. It connects again when Slack refreshes the connection, and stops when Socket Mode is turned off in the app's settings, or on Ctrl+C. A payload whose handler fails isn't acknowledged, so Slack sends an event again, as after a `500`.

1. Under **Socket Mode**, enable it. Slack then sends nothing to the request URLs.
2. Under **Basic Information** → **App-Level Tokens**, generate a token with the `connections:write` scope, and set `SLACK_APP_TOKEN` to its `xapp-…`.

Socket Mode payloads aren't signed, but `slack::interactions` takes only a signed request, so the crate signs each `Button::action` click again with `SLACK_SIGNING_SECRET` before it hands it on. Keep the secret set in Socket Mode for Laravel's buttons. Apps in Socket Mode can't be listed in the Slack Marketplace.

## The route's answers

The route is registered with `routing.routes(..)`, outside the `web` group, so it has no session and `PreventRequestForgery` doesn't check it: the signature takes the CSRF token's place, and Slack never gets the `403` with `TokenMismatch` that a missing CSRF token gets.

| Response | When |
| --- | --- |
| `200 OK`, with JSON | A command's reply, a modal's `response_action`, or `url_verification`'s challenge |
| `200 OK`, empty | Everything else Slack sent, including what no handler routes, which logs a warning |
| `401` | No signature, a wrong one, or a timestamp more than five minutes from the application's clock |
| `400` | A body that isn't Slack's |
| `500` | `SLACK_SIGNING_SECRET` isn't set, a handler failed, or the queue refused a job |

## Logging

The crate never logs a token, the signing secret, a signature, or what an OAuth exchange sends or answers, and the `Debug` output of `SlackClient`, `Installation`, `Command`, `SlackAppConfig` and `UploadUrl` leaves them out. Laravel's HTTP client puts each request's URL in its `http_client` span and its `debug` log, but never its headers or body, so the token, which goes in the `Authorization` header, and the client secret and code, which go in the body, stay out of both. A response URL and an upload URL are secrets in their paths, so the crate posts to them with `redact_url`, which keeps only `https://hooks.slack.com` or `https://files.slack.com` in the span and the log, as `laravel::slack` does for its own replies. `tests/leaks.rs` reads every span and log line of an install, signed requests, failing calls and `slack:socket`, at every level, and finds none of the secrets.

## Testing your app

Fake Slack with `client::fake()`, and sign the requests you send to the route as Slack does:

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

Set `SLACK_SIGNING_SECRET` to the test's secret, and add `hmac = "0.13"`, `sha2 = "0.11"` and `hex = "0.4"` to your dev-dependencies; they're already in Laravel's dependency tree. The testing environment runs queued jobs at once, so an event's handler has run when the request returns.

## Trying it out

`examples/slack-demo` is an app set up as this README says: `/deploy [service]` opens a modal whose submission Laravel validates, and posts the deploy in the channel; `/deploys` answers later from the queue; a mention gets :eyes: and a reply with a Laravel `Button::action`; the Home tab lists the last deploys with a button that opens the modal, as the global shortcut **Deploy** does; and `/` links to the OAuth install. It keeps deploys and installs in memory. CI builds it, and `tests/demo.rs` drives it through Laravel's test client. To try it in a workspace of your own, which this repository's tests never contact:

1. At [api.slack.com/apps](https://api.slack.com/apps), **Create New App** → **From a manifest**, pick a workspace where you may install apps, such as a free developer sandbox, and paste `examples/slack-demo/manifest.yml`. It turns on Socket Mode.
2. Under **Basic Information**, generate an app-level token with `connections:write`, and copy it and the **Signing Secret**. Under **Install App**, install the app and copy the **Bot User OAuth Token**.
3. In `examples/slack-demo`, `cp .env.example .env && chmod 600 .env`, and fill in `SLACK_APP_TOKEN`, `SLACK_SIGNING_SECRET` and `SLACK_BOT_TOKEN`.
4. Run `cargo run --example slack-demo -- slack:socket` there. Then, in Slack: `/deploy api`, submit the modal with a version that doesn't start with `v` to see Laravel's message under the input, then with `v1.0.0`; `/deploys`; mention the app in a channel it's in, and press **Thanks!** in its reply; open the app's **Home** tab, and press **Deploy**.
5. For HTTP and the OAuth install, run a tunnel, such as `cloudflared tunnel --url http://127.0.0.1:8000`, and `cargo run --example slack-demo` for the server. Turn Socket Mode off, set the tunnel's `https://…/slack/events` as the request URL of **Event Subscriptions**, each slash command and **Interactivity**, add `https://…/slack/oauth_redirect` under **Redirect URLs**, and set `SLACK_CLIENT_ID` and `SLACK_CLIENT_SECRET`. To install in a second workspace, activate public distribution under **Manage Distribution**, then open the tunnel's `/` there and press **Add to Slack**.

## Not supported yet

- `block_suggestion`, the options of an `external_select`, and the legacy `interactive_message` and dialog payloads: they're acknowledged with nothing.
- User tokens: the install asks for bot scopes only and keeps the bot token, without `user_scope`.
- Token rotation, `oauth.v2.access`'s refresh tokens.
- Workflow steps and custom functions, `function_executed`, and the assistant (`assistant_thread_started`) events, beyond a struct of your own that implements `EventType`.
- More than one Socket Mode connection at once, and `debug_reconnects`.
- A limits check of modal views: Slack refuses one over its limits with `invalid_arguments`.
- Message `metadata`, `unfurl` and the other Web API families, which `call` and `call_form` reach.

## Testing the crate

The unit tests sit next to the code they test: the signature against Slack's own example and its five minutes either way, a slash command's form, replies, the view builder's JSON, state values, `response_action`s, event routes, workspace keys, Socket Mode's frames and acknowledgments, and a queued handler released for as long as a long `Retry-After` asks. `tests/events.rs` posts signed requests through Laravel's test client: refused signatures, a cross-site one with no CSRF token, `url_verification`, an event of each type, retries of one event, an event the queue refused, the Home tab, and bodies that aren't Slack's. `tests/commands.rs` answers commands at once and from the queue, `tests/modals.rs` opens a modal, submits it with Laravel's validation errors and the handler's own, then for real, and runs shortcuts, a Home tab button and `view_closed`. `tests/web_api.rs` calls every Web API method against `client::fake()`, Slack's refusals, a `429` waited out and one that's too long. `tests/oauth.rs` installs with a fake token exchange, refuses a forged or used `state` and a cancelled install, decodes an organization's install, gives each workspace's request its own token, and forgets an uninstalled one. `tests/token_store.rs`, with the `database` feature, keeps installations encrypted in SQLite. `tests/socket.rs` runs `slack:socket` against a local WebSocket server that sends a hello, an envelope of each kind and the disconnect, and checks each acknowledgment. `tests/builtin.rs` clicks Laravel's `Button::action` and `Select` through the crate's route and through `slack::interactions`' own, in one app. `tests/leaks.rs` reads every span and log line, and `tests/demo.rs` drives the demo app.

## License

MIT. See [LICENSE](LICENSE).
