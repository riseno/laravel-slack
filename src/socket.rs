use laravel::container::Inject;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use laravel::console::{Console, command};
use laravel::task;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message as Frame;

use crate::{Error, Slack, SlackAppConfig, SlackClient};

/// How long to wait before connecting again after a connection fails.
const RECONNECT_AFTER: Duration = Duration::from_secs(2);

/// Receive the app's events, slash commands and interactions over Socket Mode, without a public URL
#[command("slack:socket", long_running)]
pub async fn socket(console: &mut Console) -> laravel::Result<u8> {
    let token = laravel::config()
        .section::<SlackAppConfig>()
        .app_token
        .clone()
        .filter(|token| token.starts_with("xapp-"))
        .ok_or_else(|| {
            Error::NotConfigured(
                "Socket Mode needs an app-level token; set `SLACK_APP_TOKEN` to its `xapp-…`"
                    .into(),
            )
        })?;
    let shutdown = console.trap_shutdown()?;
    let slack = laravel::resolve::<Slack>().await?;
    let client = SlackClient::new(token);

    loop {
        let url = client.apps_connections_open().await?;
        task::select! {
            ended = connection(&slack, &url) => match ended {
                Ok(Ended::Disabled) => {
                    console.warn("Socket Mode was turned off in the app's settings.");
                    return Ok(0);
                }
                Ok(Ended::Refresh) => console.info("Slack refreshed the connection; connecting again."),
                Err(error) => {
                    console.warn(format!("The Socket Mode connection failed: {error}"));
                    task::sleep(RECONNECT_AFTER).await;
                }
            },
            () = shutdown.wait() => return Ok(0),
        }
    }
}

/// Why a connection ended.
enum Ended {
    /// Socket Mode is off, so there's nothing to connect to.
    Disabled,
    /// Slack closed it, or asked for a new one.
    Refresh,
}

/// Serve one connection: handle each envelope in a task of its own, and send its
/// acknowledgment when it's done.
async fn connection(
    slack: &Inject<Slack>,
    url: &str,
) -> Result<Ended, tokio_tungstenite::tungstenite::Error> {
    let (socket, _) = tokio_tungstenite::connect_async(url).await?;
    let (mut sink, mut frames) = socket.split();
    let (acks, mut answered) = mpsc::unbounded_channel::<Value>();

    loop {
        task::select! {
            frame = frames.next() => {
                let text = match frame {
                    Some(Ok(Frame::Text(text))) => text,
                    Some(Ok(Frame::Close(_))) | None => return Ok(Ended::Refresh),
                    Some(Ok(_)) => continue,
                    Some(Err(error)) => return Err(error),
                };
                match Received::parse(&text) {
                    Received::Hello => tracing::info!("Connected to Slack in Socket Mode"),
                    Received::Disconnect(reason) => {
                        tracing::info!(reason, "Slack ended the Socket Mode connection");
                        return Ok(if reason == "link_disabled" { Ended::Disabled } else { Ended::Refresh });
                    }
                    Received::Envelope(envelope) => {
                        let (slack, acks) = (slack.clone(), acks.clone());
                        task::spawn(async move {
                            if let Some(ack) = envelope.handle(&slack).await {
                                let _ = acks.send(ack);
                            }
                        });
                    }
                    Received::Other => {}
                }
            }
            Some(ack) = answered.recv() => sink.send(Frame::text(ack.to_string())).await?,
        }
    }
}

/// A frame Slack sends over the WebSocket.
#[derive(Debug)]
enum Received {
    Hello,
    Disconnect(String),
    Envelope(Envelope),
    Other,
}

/// A payload, as it would arrive over HTTP, wrapped with the ID its acknowledgment echoes.
#[derive(Debug, Deserialize)]
struct Envelope {
    envelope_id: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    payload: Value,
}

impl Received {
    fn parse(text: &str) -> Self {
        let Ok(frame) = serde_json::from_str::<Value>(text) else {
            return Self::Other;
        };
        match frame["type"].as_str() {
            Some("hello") => Self::Hello,
            Some("disconnect") => {
                Self::Disconnect(frame["reason"].as_str().unwrap_or_default().to_owned())
            }
            _ => serde_json::from_value(frame).map_or(Self::Other, Self::Envelope),
        }
    }
}

impl Envelope {
    /// Hand the payload to the handlers HTTP requests go to, and return the acknowledgment, with
    /// the answer as its payload. A payload that fails isn't acknowledged, so Slack sends an
    /// event again, as it does after a `500`.
    async fn handle(self, slack: &Slack) -> Option<Value> {
        let answer = match self.kind.as_str() {
            "events_api" => slack.receive_event(self.payload).await.map(|()| None),
            "slash_commands" => match serde_json::from_value(self.payload) {
                Ok(command) => slack.receive_command(command).await,
                Err(_) => Err(crate::slack::malformed()),
            },
            "interactive" => slack.receive_interaction(self.payload).await,
            _ => Ok(None),
        };
        match answer {
            Ok(answer) => Some(ack(&self.envelope_id, answer)),
            Err(error) => {
                laravel::report(error);
                None
            }
        }
    }
}

fn ack(envelope_id: &str, payload: Option<Value>) -> Value {
    let mut ack = json!({ "envelope_id": envelope_id });
    if let Some(payload) = payload {
        ack["payload"] = payload;
    }
    ack
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_slacks_frames() {
        let hello = r#"{"type":"hello","connection_info":{"app_id":"A1"},"num_connections":1,"debug_info":{"approximate_connection_time":3600}}"#;
        let envelope = r#"{"payload":{"command":"/deploy"},"envelope_id":"dbdd0ef3","type":"slash_commands","accepts_response_payload":true}"#;

        assert!(matches!(Received::parse(hello), Received::Hello));
        assert!(matches!(
            Received::parse(r#"{"type":"disconnect","reason":"refresh_requested"}"#),
            Received::Disconnect(reason) if reason == "refresh_requested"
        ));
        let Received::Envelope(envelope) = Received::parse(envelope) else {
            panic!("an envelope");
        };
        assert_eq!(
            (envelope.envelope_id.as_str(), envelope.kind.as_str()),
            ("dbdd0ef3", "slash_commands")
        );
        assert_eq!(envelope.payload["command"], "/deploy");
        assert!(matches!(Received::parse("not json"), Received::Other));
    }

    #[test]
    fn acknowledgments_echo_the_envelope_and_carry_the_answer() {
        assert_eq!(ack("e1", None), json!({ "envelope_id": "e1" }));
        assert_eq!(
            ack("e2", Some(json!({ "response_action": "clear" }))),
            json!({ "envelope_id": "e2", "payload": { "response_action": "clear" } })
        );
    }
}
