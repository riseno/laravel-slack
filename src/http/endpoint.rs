use laravel::axum::body::Bytes;
use laravel::axum::http::HeaderMap;
use laravel::container::Inject;
use laravel::http::{IntoResponse, Json, Response, StatusCode};
use serde_json::{Map, Value, json};

use crate::Slack;
use crate::slack::malformed;

/// The one request URL Slack sends the app's events, slash commands and interactions to.
///
/// [`SlackServiceProvider`](crate::SlackServiceProvider) registers it at `POST /slack/events`,
/// which `SLACK_EVENTS_PATH` moves, outside the `web` group, so it has no session and no CSRF
/// check. Set the same URL as the **Request URL** of **Event Subscriptions**, of each slash
/// command, and of **Interactivity & Shortcuts**.
///
/// Each request must carry Slack's signature, made with `SLACK_SIGNING_SECRET` within the last five
/// minutes. The endpoint answers `url_verification` with its challenge and queues each event's
/// handlers, once per event ID, so Slack's retries don't run them again. Buttons and menus whose
/// action ID no [`Slack::action`] routes go on to Laravel's `slack::interactions`, which runs the
/// `#[slack::action]` of a `Button::action`.
///
/// # Errors
///
/// Returns a `401` for a request Slack didn't sign, a `400` for one that isn't Slack's, and a
/// `500` when `SLACK_SIGNING_SECRET` isn't set, a handler fails, or the queue refuses a job.
pub async fn events(
    slack: Inject<Slack>,
    headers: HeaderMap,
    body: Bytes,
) -> laravel::Result<Response> {
    crate::http::signature::verify(&crate::http::signature::secret()?, &headers, &body)?;

    let json = headers
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("application/json"));
    let answer = if json {
        let envelope: Value = serde_json::from_slice(&body).map_err(|_| malformed())?;
        match envelope["type"].as_str() {
            Some("url_verification") => Some(json!({ "challenge": envelope["challenge"] })),
            Some("event_callback") => {
                if let Some(retry) = headers.get("x-slack-retry-num") {
                    tracing::debug!(retry = ?retry, reason = ?headers.get("x-slack-retry-reason"), "Slack sent an event again");
                }
                slack.receive_event(envelope).await?;
                None
            }
            _ => None,
        }
    } else {
        let form: Map<String, Value> = serde_urlencoded::from_bytes::<Vec<(String, String)>>(&body)
            .map_err(|_| malformed())?
            .into_iter()
            .map(|(name, value)| (name, value.into()))
            .collect();
        if let Some(payload) = form.get("payload").and_then(Value::as_str) {
            let payload = serde_json::from_str(payload).map_err(|_| malformed())?;
            slack.receive_interaction(payload).await?
        } else if form.contains_key("command") {
            let command = serde_json::from_value(Value::Object(form)).map_err(|_| malformed())?;
            slack.receive_command(command).await?
        } else if form.contains_key("ssl_check") {
            None
        } else {
            return Err(malformed());
        }
    };

    Ok(match answer {
        Some(answer) => Json(answer).into_response(),
        None => StatusCode::OK.into_response(),
    })
}
