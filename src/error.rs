use std::time::Duration;

use laravel::http::client;

/// Why a call to Slack's Web API failed.
///
/// `?` converts it into a `laravel::Error`. No variant holds a token, and a response URL's or an
/// upload URL's failure doesn't hold the URL, which is a secret.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// Slack answered `ok: false`, such as `channel_not_found` or `missing_scope`.
    #[error("Slack refused `{method}`: {error}")]
    Api {
        /// The Web API method, such as `chat.postMessage`.
        method: String,
        /// Slack's error code.
        error: String,
        /// The scope Slack asked for, with `missing_scope`.
        needed: Option<String>,
    },
    /// Slack answered `429` and its `Retry-After` was longer than the request may wait.
    #[error("Slack rate-limited `{method}`; try again in {}s", retry_after.map_or(0, |wait| wait.as_secs()))]
    RateLimited {
        /// The Web API method.
        method: String,
        /// How long Slack asked to wait, from `Retry-After`.
        retry_after: Option<Duration>,
    },
    /// No answer arrived, or the answer wasn't JSON.
    #[error("couldn't call Slack's `{method}`: {source}")]
    Http {
        /// The Web API method.
        method: String,
        /// The HTTP client's error.
        source: client::Error,
    },
    /// Slack's answer doesn't have the fields this crate reads.
    #[error("Slack's answer to `{method}` doesn't decode: {source}")]
    Decode {
        /// The Web API method.
        method: String,
        /// What's missing or of the wrong type.
        source: serde_json::Error,
    },
    /// The call can't be made as asked: it needs a token that isn't configured, such as
    /// `SLACK_APP_TOKEN` for Socket Mode, or its form arguments aren't flat.
    #[error("{0}")]
    NotConfigured(String),
}

impl Error {
    /// The error for a failed request to `method`, which tells a rate limit from other failures.
    pub(crate) fn from_http(method: &str, error: client::Error) -> Self {
        match error.response() {
            Some(response) if response.status() == 429 => Self::RateLimited {
                method: method.to_owned(),
                retry_after: response
                    .header("retry-after")
                    .and_then(|seconds| seconds.trim().parse().ok())
                    .map(Duration::from_secs),
            },
            _ => Self::Http {
                method: method.to_owned(),
                source: error,
            },
        }
    }
}
