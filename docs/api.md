# laravel-slack reference

Every public item, with the configuration, routes, errors and scopes. Each is at the crate root, as `laravel_slack::Name`, and [docs.rs](https://docs.rs/laravel-slack) has the full docs. The [README](../README.md) shows how to use them.

- [Configuration](#configuration)
- [Routes](#routes)
- [Registering handlers](#registering-handlers)
- [Handler inputs](#handler-inputs)
- [Events](#events)
- [Views](#views)
- [The Web API client](#the-web-api-client)
- [Installs and tokens](#installs-and-tokens)
- [Errors](#errors)
- [Bot scopes](#bot-scopes)
- [How it fits with `laravel::slack`](#how-it-fits-with-laravelslack)
- [Secrets in logs](#secrets-in-logs)

## Configuration

Laravel's own `slack` section holds the first four, and `SlackAppConfig` reads the rest.

| Env var | Default | For |
| --- | --- | --- |
| `SLACK_SIGNING_SECRET` | none | Checking Slack's signature on every request. Required, and never empty |
| `SLACK_BOT_TOKEN` | none | The client without a token store, `xoxb-…` |
| `SLACK_CLIENT_ID`, `SLACK_CLIENT_SECRET` | none | The OAuth install. With a client ID, the install routes are registered |
| `SLACK_APP_TOKEN` | none | `slack:socket`'s app-level token, `xapp-…`, with `connections:write` |
| `SLACK_EVENTS_PATH` | `/slack/events` | The events route |
| `SLACK_INSTALL_PATH` | `/slack/install` | The install route |
| `SLACK_REDIRECT_PATH` | `/slack/oauth_redirect` | The OAuth redirect route |
| `SLACK_REDIRECT_URI` | none | The full redirect URL, when the app has several Redirect URLs |
| `SLACK_SCOPES` | none | The bot scopes the install asks for, comma-separated |
| `SLACK_INSTALLED_URL` | `/` | Where the browser goes after an install |

The `slack` section's `timeout`, ten seconds by default, is each Web API call's timeout, and the longest `429` wait the client sits out.

| Feature | Adds |
| --- | --- |
| `database` | `DatabaseTokenStore` and the migration of its `slack_installations` table. Enable your driver too, such as `laravel-rust`'s `database-postgres`, since `laravel-rust` 0.3.0's `database` doesn't build without one |

## Routes

`SlackServiceProvider::new(|slack| ..)` registers these routes and the `slack:socket` command, plus the `slack_installations` migration with the `database` feature.

| Route | Handler | Group |
| --- | --- | --- |
| `POST /slack/events` | `events`: events, slash commands and interactions | None, so no session and no CSRF check. The signature takes the CSRF token's place |
| `GET /slack/install` | `install`: Slack's consent screen, with a random `state` in the session | `web`, when `SLACK_CLIENT_ID` is set |
| `GET /slack/oauth_redirect` | `redirect(Query<Callback>)`: checks the `state`, then exchanges the code and saves the installation | `web`, when `SLACK_CLIENT_ID` is set |

What the events route answers:

| Response | When |
| --- | --- |
| `200`, with JSON | A command's reply, a modal's `response_action`, or `url_verification`'s challenge |
| `200`, empty | Everything else, including what no handler routes, which logs a warning |
| `401` | No signature, a wrong one, or a timestamp more than five minutes from the application's clock |
| `400` | A body that isn't Slack's |
| `500` | `SLACK_SIGNING_SECRET` isn't set, a handler failed, or the queue refused a job |

`redirect` answers a forged or used `state` with a `403`, a cancelled install with a `400`, and a `500` without a token store or when Slack refuses the code. `install` fails without `SLACK_CLIENT_ID`.

## Registering handlers

`Slack` holds the handlers, and the provider's callback gets it as `&mut Slack`. Each method returns `&mut Self`.

| Method | Handler | Runs |
| --- | --- | --- |
| `command(name, f)` | `Fn(Command) -> Result<Reply>` | Within Slack's three seconds |
| `queued_command(name, f)` | `Fn(Command) -> Result<()>`, which answers with `respond` | On the queue, after an empty acknowledgment |
| `event(f)` | `Fn(Event<E>) -> Result<()>`, routed by `E::TYPE` | On the queue, once per event ID |
| `message_subtype(subtype, f)` | `Fn(Event<MessageEvent>) -> Result<()>` | On the queue |
| `home(f)` | `Fn(Event<AppHomeOpened>) -> Result<View>`, published with `views.publish` | On the queue, for the Home tab only |
| `view(callback_id, f)` | `Fn(ViewSubmission) -> Result<ViewResponse>` | Within three seconds. An `InvalidInput` error becomes `response_action: errors` |
| `view_closed(callback_id, f)` | `Fn(ViewClosed) -> Result<()>` | Within three seconds |
| `shortcut(callback_id, f)` | `Fn(Shortcut) -> Result<()>` | Within three seconds |
| `action(action_id, f)` | `Fn(BlockAction) -> Result<()>` | Within three seconds. Other clicks go on to `laravel::slack::interactions` |
| `token_store(store)` | An `impl TokenStore` | |

`tokens()` returns the token store, and `client_for(&workspace)` a client with the workspace's bot token: from the store, or `SLACK_BOT_TOKEN` without one.

## Handler inputs

Each input's `client()` is a `SlackClient` with the bot token of the workspace the request came from. No input's `Debug` output includes a response URL or a token.

| Type | Fields | Methods |
| --- | --- | --- |
| `Command` | `command`, `text`, `user_id`, `channel_id`, `team_id`, `enterprise_id`, `is_enterprise_install`, `trigger_id`, `api_app_id` | `workspace()`, `client()`, `open(&view)`, `respond(reply)`, up to five times within 30 minutes. Serializable, so your own job may carry it |
| `Reply` | | `ephemeral(message)`, `in_channel(message)`, `empty()`. `Default` is empty |
| `ViewSubmission` | `callback_id`, `view_id`, `hash`, `private_metadata`, `user_id`, `workspace`, `trigger_id` | `values()`, `value(block_id)`, `decode::<T>()`, `validate::<T>()`, `client()` |
| `ViewResponse` | | `Close` (the default), `Clear`, `Update(view)`, `Push(view)`, `Errors(map)` from `errors([(block_id, message)])`, and `From<&InvalidInput>` |
| `ViewClosed` | `callback_id`, `view_id`, `private_metadata`, `is_cleared`, `user_id`, `workspace` | `client()` |
| `Shortcut` | `callback_id`, `user_id`, `workspace`, `trigger_id`, `channel_id`, `message` | `is_message_shortcut()`, `client()`, `open(&view)`, `respond(reply)` |
| `BlockAction` | `action_id`, `block_id`, `user_id`, `workspace`, `trigger_id`, `view_id`, `view_hash`, `channel_id`, `message_ts` | `value()`, `client()`, `open(&view)`, `respond(reply)` |

`ViewSubmission::values()` holds each input's value under its block ID: a string for text, a menu's option value, a date or a user, and a list for a multi-select. Empty inputs are left out. `validate::<T>()` checks them with `T`'s `#[validate(..)]` rules, then decodes them.

## Events

`Event<E>` has `event`, `event_id`, `event_time`, `workspace`, `api_app_id` and `client()`, and dereferences to `event`.

| Type | Event | Fields |
| --- | --- | --- |
| `AppMention` | `app_mention` | `user`, `text`, `ts`, `channel`, `thread_ts` |
| `MessageEvent` | `message`, every subtype, the app's own `bot_message`s included | `user`, `text`, `ts`, `channel`, `channel_type`, `thread_ts`, `subtype`, `bot_id`, `other` |
| `ReactionAdded` | `reaction_added` | `user`, `reaction`, `item_user`, `item`: a `ReactionItem` with `kind`, `channel` and `ts` |
| `MemberJoinedChannel` | `member_joined_channel` | `user`, `channel`, `channel_type`, `team`, `inviter` |
| `AppHomeOpened` | `app_home_opened` | `user`, `channel`, `tab` |

`EventType` is the trait each of them implements, with `const TYPE: &'static str`. Implement it for a `Deserialize` struct of your own to handle another type. `app_uninstalled`, and a `tokens_revoked` for the bot, delete the workspace's installation from the token store.

## Views

| Type | Methods |
| --- | --- |
| `View` | `modal(title)`, `home()`. Then `callback_id`, `submit`, `close`, `private_metadata`, `notify_on_close`, and the blocks: `header`, `section`, `divider`, `context`, `actions`, `block`, `input`. `to_json()`, and `Serialize` |
| `Input` | `text(block_id, label)`, `select(block_id, label, [(label, value)])`, `date(..)`, `users(..)`. Then `multiline`, `placeholder`, `initial`, `optional`, `hint` |
| `ViewInfo` | `id`, `hash`, `other`: the view Slack shows |

The layout blocks are Laravel's `laravel::slack` builders, escaped as a message's are. An input's block ID names its value and its error.

## The Web API client

`SlackClient::new(token)` calls with a token, and `SlackClient::from_config()` with `SLACK_BOT_TOKEN`. Its `Debug` output never includes the token.

| Method | Slack method | Returns |
| --- | --- | --- |
| `chat_post_message(channel, message)` | `chat.postMessage` | `Posted { channel, ts }` |
| `chat_post_ephemeral(channel, user, message)` | `chat.postEphemeral` | The `message_ts` |
| `chat_update(channel, ts, message)` | `chat.update` | `Posted` |
| `chat_delete(channel, ts)` | `chat.delete` | `()` |
| `chat_schedule_message(channel, post_at, message)` | `chat.scheduleMessage`, with a `Timestamp` | `Scheduled { channel, scheduled_message_id, post_at }` |
| `conversations_list(types, cursor)` | `conversations.list` | `Page<Conversation>` |
| `conversations_history(channel, cursor)` | `conversations.history` | `Page<MessageEvent>` |
| `conversations_replies(channel, ts, cursor)` | `conversations.replies` | `Page<MessageEvent>` |
| `conversations_info(channel)`, `conversations_join(channel)` | `conversations.info`, `conversations.join` | `Conversation` |
| `conversations_open(&[user])` | `conversations.open` | `Conversation` |
| `users_info(user)`, `users_lookup_by_email(email)` | `users.info`, `users.lookupByEmail` | `User` |
| `reactions_add(channel, ts, name)` | `reactions.add` | `()` |
| `upload(upload)` | The whole upload flow | `File` |
| `files_get_upload_url_external(filename, length)` | `files.getUploadURLExternal` | `UploadUrl { upload_url, file_id }` |
| `files_complete_upload_external(file_id, &upload)` | `files.completeUploadExternal` | `File` |
| `views_open(trigger_id, &view)`, `views_push(trigger_id, &view)` | `views.open`, `views.push` | `ViewInfo` |
| `views_update(view_id, hash, &view)` | `views.update` | `ViewInfo` |
| `views_publish(user_id, &view)` | `views.publish` | `ViewInfo` |
| `auth_test()` | `auth.test` | `AuthTest` |
| `call(method, json)`, `call_form(method, form)` | Any other method | Your own `DeserializeOwned` type |

A message is Laravel's `Message`, a string, or `Markdown`. The types it returns:

| Type | Fields |
| --- | --- |
| `Page<T>` | `items`, and `next_cursor` for the next call, or `None` on the last page. Each call asks for 200 items |
| `Conversation` | `id`, `name`, `is_private`, `is_im`, `is_member`, `other` |
| `User` | `id`, `team_id`, `name`, `real_name`, `tz`, `is_bot`, `deleted`, `profile`, `other` |
| `Profile` | `email`, `display_name`, `real_name` |
| `Upload` | `new(filename, content)`, then `title`, `channel`, `comment`, `thread` |
| `File` | `id`, `title`, `other` |
| `AuthTest` | `url`, `team`, `user`, `team_id`, `user_id`, `bot_id`, `enterprise_id`, `is_enterprise_install` |

Each call goes through Laravel's HTTP client, so `client::fake()` answers it, and is an `http_client` span. A `429` is tried again after its `Retry-After`, up to three attempts, while the wait fits in the `timeout`.

## Installs and tokens

| Item | What it is |
| --- | --- |
| `install`, `redirect`, `Callback` | The install routes' handlers, and the query the consent screen sends back |
| `exchange(code)` | `oauth.v2.access` for an install flow of your own. It sends `SLACK_REDIRECT_URI` when that's set |
| `Installation` | `bot_token`, `bot_user_id`, `scopes`, `app_id`, `workspace`, `team_name`, `enterprise_name`, `user_id`, `webhook`. Its `Debug` output has no `bot_token` |
| `Workspace` | `enterprise_id`, `team_id`, `is_enterprise_install`. `team(team_id)` makes one, and `key()` is the installation's key: the organization alone for an organization's install |
| `TokenStore` | `save(&installation)`, `find(&workspace)`, `delete(&workspace)`. Implement it with `#[async_trait]` |
| `DatabaseTokenStore` | With the `database` feature: the `slack_installations` table, each row encrypted with `APP_KEY`, on the default connection |

## Errors

`Error` is why a Web API call failed, and `?` turns it into a `laravel::Error`. It's `#[non_exhaustive]`.

| Variant | When |
| --- | --- |
| `Api { method, error, needed }` | Slack answered `ok: false`, such as `channel_not_found`, or `missing_scope` with the scope it `needed` |
| `RateLimited { method, retry_after }` | A `429` whose wait doesn't fit in the `timeout`. A queued handler that fails with it is released for `retry_after` |
| `Http { method, source }` | No answer, or one that isn't JSON |
| `Decode { method, source }` | An answer without the fields the crate reads |
| `NotConfigured(message)` | A missing token, such as `SLACK_BOT_TOKEN` or `SLACK_APP_TOKEN`, or form arguments that aren't flat |

No variant holds a token, a response URL or an upload URL.

## Bot scopes

| Feature | Bot scopes | Also |
| --- | --- | --- |
| Slash commands, shortcuts | `commands` | Create each command, and each shortcut with its callback ID |
| `app_mention` | `app_mentions:read` | Subscribe to `app_mention` |
| `message` | `channels:history`, `groups:history`, `im:history`, `mpim:history` | Subscribe to `message.channels`, `message.groups`, `message.im` or `message.mpim` |
| `reaction_added` | `reactions:read` | Subscribe to `reaction_added` |
| `member_joined_channel` | `channels:read`, `groups:read` | Subscribe to `member_joined_channel` |
| App Home | none | Turn on the **Home Tab**, and subscribe to `app_home_opened` |
| Uninstalls, with a token store | none | Subscribe to `app_uninstalled` and `tokens_revoked` |
| `chat.*` | `chat:write`, and `chat:write.public` for public channels the app isn't in | Turn on the **Messages Tab** to post to a user ID |
| `conversations.list`, `.info` | `channels:read`, `groups:read`, `im:read`, `mpim:read` | |
| `conversations.history`, `.replies` | `channels:history`, `groups:history`, `im:history`, `mpim:history` | |
| `conversations.join` | `channels:join` | |
| `conversations.open` | `im:write`, `mpim:write` | |
| `users.info`, `users.lookupByEmail` | `users:read`, and `users:read.email` for the email | |
| `reactions.add` | `reactions:write` | |
| `files.*` | `files:write` | |
| Modals, `views.*`, `auth.test` | none | Turn on **Interactivity** |

## How it fits with `laravel::slack`

| Reused from `laravel::slack` | For |
| --- | --- |
| `Message`, `Section`, `Button`, `Select`, the other blocks, `markdown!`, `mention`, `link` | Every message, reply, and modal or Home tab block |
| `slack::interactions` | Every click on a `Button::action` or menu with a `#[slack::action]`, which the events route hands on |
| `slack::authorize_url` | The consent screen's URL |
| The `slack` config section | `SLACK_BOT_TOKEN`, `SLACK_SIGNING_SECRET`, `SLACK_CLIENT_ID`, `SLACK_CLIENT_SECRET` and the `timeout` |

| Mirrored | Because |
| --- | --- |
| The `v0` signature check, five minutes either way | `verify` and the HMAC helper it calls, `laravel_core::crypt::hmac`, are private in `laravel-rust-notifications` 0.3.0 |
| Posting to a response URL | `Interaction::respond` is private, and `Interaction` only comes from a button click |
| The `oauth.v2.access` exchange | `slack::install`'s `Installation` has no Enterprise organization, and an organization's install, whose `team` is `null`, doesn't decode into it |

## Secrets in logs

The crate never logs a token, the signing secret, a signature, or what an OAuth exchange sends or answers. The `Debug` output of `SlackClient`, `Installation`, `Command`, `SlackAppConfig` and `UploadUrl` leaves them out. Laravel's HTTP client logs each request's URL but never its headers or body, where the token, client secret and code go. Response URLs and upload URLs hold secrets in their paths, so the crate posts to them with `redact_url`, which keeps only `https://hooks.slack.com` or `https://files.slack.com`. `tests/leaks.rs` checks every span and log line for them.
