use std::fmt;
use std::sync::LazyLock;

use laravel::http::client::{Backoff, Client, reqwest};
use laravel::time::ToSpan;
use serde::de::{DeserializeOwned, IgnoredAny};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Error;

const API: &str = "https://slack.com/api/";

/// How many times a call is attempted while Slack answers `429`.
const ATTEMPTS: u32 = 3;

/// Laravel's HTTP client, so `client::fake()` answers every call, as the framework's own Slack
/// channel builds it: no redirects, so a token only reaches Slack, and no retries of its own.
static HTTP: LazyLock<Client> = LazyLock::new(|| {
    Client::new().configure_transport(|transport| {
        transport
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
    })
});

/// Slack's Web API, called with one workspace's token.
///
/// Each method is the Web API method of the same name, such as
/// [`chat_post_message`](Self::chat_post_message) for `chat.postMessage`. [`call`](Self::call)
/// calls any other. A `429` is attempted again after its `Retry-After`, up to three times while
/// the wait fits in the `slack` config section's `timeout`, ten seconds by default, and is [`Error::RateLimited`] after that.
///
/// The `Debug` output never includes the token.
#[derive(Clone)]
pub struct SlackClient {
    token: Option<String>,
}

impl SlackClient {
    /// A client that calls with this token, such as a workspace's bot token, `xoxb-…`.
    pub fn new(token: impl Into<String>) -> Self {
        Self {
            token: Some(token.into()),
        }
    }

    /// A client with `SLACK_BOT_TOKEN`, for an app in one workspace.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NotConfigured`] when `SLACK_BOT_TOKEN` isn't set.
    pub fn from_config() -> Result<Self, Error> {
        laravel::config()
            .slack
            .bot_token
            .clone()
            .filter(|token| !token.is_empty())
            .map(Self::new)
            .ok_or_else(|| {
                Error::NotConfigured("set `SLACK_BOT_TOKEN`, or install the app with OAuth".into())
            })
    }

    /// A client without a token, for `oauth.v2.access`.
    pub(crate) const fn anonymous() -> Self {
        Self { token: None }
    }

    /// Call any Web API method with JSON arguments, and decode its answer.
    ///
    /// ```no_run
    /// # async fn example(slack: &laravel_slack::SlackClient) -> laravel::Result<()> {
    /// let answer: serde_json::Value = slack.call("bookmarks.list", serde_json::json!({ "channel_id": "C1" })).await?;
    /// # Ok(()) }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`Error::Api`] when Slack answers `ok: false`, and the other variants when no
    /// answer of the right shape arrives.
    pub async fn call<T: DeserializeOwned>(
        &self,
        method: &str,
        arguments: impl Serialize,
    ) -> Result<T, Error> {
        let arguments = serde_json::to_value(arguments).map_err(|source| decode(method, source))?;
        self.send(method, Arguments::Json(arguments)).await
    }

    /// Call a Web API method that takes form arguments only, such as `users.info`. Slack ignores
    /// a JSON body for these.
    ///
    /// # Errors
    ///
    /// As [`call`](Self::call).
    pub async fn call_form<T: DeserializeOwned>(
        &self,
        method: &str,
        arguments: impl Serialize,
    ) -> Result<T, Error> {
        let arguments = serde_urlencoded::to_string(arguments).map_err(|error| {
            Error::NotConfigured(format!("`{method}`'s arguments aren't a form: {error}"))
        })?;
        self.send(method, Arguments::Form(arguments)).await
    }

    /// `auth.test`: the workspace, user and bot that the token belongs to.
    ///
    /// # Errors
    ///
    /// As [`call`](Self::call), such as `invalid_auth` for a revoked token.
    pub async fn auth_test(&self) -> Result<AuthTest, Error> {
        self.call("auth.test", serde_json::json!({})).await
    }

    /// `reactions.add`: react to the message at `timestamp` with the emoji `name`, as in
    /// `"thumbsup"`.
    ///
    /// # Errors
    ///
    /// As [`call`](Self::call), such as `already_reacted`.
    pub async fn reactions_add(
        &self,
        channel: &str,
        timestamp: &str,
        name: &str,
    ) -> Result<(), Error> {
        let arguments =
            serde_json::json!({ "channel": channel, "timestamp": timestamp, "name": name });
        self.call::<IgnoredAny>("reactions.add", arguments)
            .await
            .map(drop)
    }

    /// `apps.connections.open`: a Socket Mode WebSocket URL, with an app-level token.
    pub(crate) async fn apps_connections_open(&self) -> Result<String, Error> {
        #[derive(Deserialize)]
        struct Opened {
            url: String,
        }

        let opened: Opened = self
            .call("apps.connections.open", serde_json::json!({}))
            .await?;
        Ok(opened.url)
    }

    async fn send<T: DeserializeOwned>(
        &self,
        method: &str,
        arguments: Arguments,
    ) -> Result<T, Error> {
        let mut request = HTTP
            .post(format!("{API}{method}"))
            .timeout(laravel::config().slack.timeout)
            .retry(ATTEMPTS, Backoff::exponential(1.second()))
            .retry_when(|error, _| {
                error
                    .response()
                    .is_some_and(|response| response.status() == 429)
            });
        if let Some(token) = &self.token {
            request = request.token(token);
        }
        request = match arguments {
            Arguments::Json(body) => request.json(body),
            Arguments::Form(body) => request.body(body, "application/x-www-form-urlencoded"),
        };

        let response = request
            .send()
            .await
            .map_err(|error| Error::from_http(method, error))?;
        let answer: Value = response
            .json()
            .map_err(|error| Error::from_http(method, error))?;
        if answer["ok"] != true {
            return Err(Error::Api {
                method: method.to_owned(),
                error: answer["error"]
                    .as_str()
                    .unwrap_or("unknown_error")
                    .to_owned(),
                needed: answer["needed"].as_str().map(str::to_owned),
            });
        }

        serde_json::from_value(answer).map_err(|source| decode(method, source))
    }
}

impl fmt::Debug for SlackClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SlackClient")
            .field("token", &self.token.as_ref().map(|_| "[redacted]"))
            .finish()
    }
}

enum Arguments {
    Json(Value),
    Form(String),
}

fn decode(method: &str, source: serde_json::Error) -> Error {
    Error::Decode {
        method: method.to_owned(),
        source,
    }
}

/// `auth.test`'s answer.
#[derive(Debug, Clone, Deserialize)]
pub struct AuthTest {
    /// The workspace's URL, as in `https://acme.slack.com/`.
    pub url: String,
    /// The workspace's name.
    pub team: String,
    /// The token's user, the bot user for a bot token.
    pub user: String,
    /// The workspace's ID.
    pub team_id: String,
    /// The user's ID.
    pub user_id: String,
    /// The bot's ID, for a bot token.
    pub bot_id: Option<String>,
    /// The Enterprise organization's ID.
    pub enterprise_id: Option<String>,
    /// Whether the app is installed on the whole organization.
    #[serde(default)]
    pub is_enterprise_install: bool,
}

/// Post `reply` to a response URL, as `laravel::slack::Interaction` replies, whose own `respond`
/// is private. An empty reply sends nothing. The URL is a secret, so `redact_url` keeps its path
/// out of the HTTP client's span and log, and no error holds the HTTP client's error.
pub(crate) async fn respond(url: Option<&str>, reply: &crate::Reply) -> laravel::Result<()> {
    let Some(body) = reply.to_json() else {
        return Ok(());
    };
    let url = url
        .ok_or_else(|| laravel::Error::msg("this Slack request has no response URL to reply to"))?;
    let response = HTTP
        .post(url)
        .redact_url()
        .json(body)
        .timeout(laravel::config().slack.timeout)
        .send()
        .await
        .map_err(|_| {
            laravel::Error::msg("couldn't send the reply to Slack: no response arrived")
        })?;
    if !response.successful() {
        return Err(laravel::Error::msg(format!(
            "Slack refused the reply with HTTP {}: {}",
            response.status().as_u16(),
            response.text()
        )));
    }

    Ok(())
}

/// Upload bytes to a `files.getUploadURLExternal` URL, which is a secret as a response URL is.
pub(crate) async fn upload(url: &str, content: Vec<u8>) -> Result<(), Error> {
    let failed = |reason: String| Error::Api {
        method: "files.getUploadURLExternal".into(),
        error: reason,
        needed: None,
    };
    let response = HTTP
        .post(url)
        .redact_url()
        .body(content, "application/octet-stream")
        .timeout(laravel::config().slack.timeout)
        .send()
        .await
        .map_err(|_| failed("the upload got no response".into()))?;
    if !response.successful() {
        return Err(failed(format!(
            "the upload got HTTP {}",
            response.status().as_u16()
        )));
    }

    Ok(())
}
