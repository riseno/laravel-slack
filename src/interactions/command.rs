use std::fmt;

use laravel::slack::Message;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Error, SlackClient, View, ViewInfo, Workspace};

/// A slash command someone typed, such as `/deploy api`.
///
/// A handler that [`Slack::command`](crate::Slack::command) registers answers with a [`Reply`]
/// within Slack's three seconds. One that [`Slack::queued_command`](crate::Slack::queued_command)
/// registers runs on the queue, and answers through [`respond`](Self::respond), which Slack takes
/// up to five times within 30 minutes. The command is serializable, so a job of your own may
/// carry it and respond too.
///
/// The `Debug` output never includes the response URL.
#[derive(Clone, Serialize, Deserialize)]
pub struct Command {
    /// The command, as in `/deploy`.
    pub command: String,
    /// What was typed after the command.
    #[serde(default)]
    pub text: String,
    /// Who typed it.
    pub user_id: String,
    /// The conversation it was typed in.
    pub channel_id: String,
    /// The workspace.
    pub team_id: String,
    /// The Enterprise organization.
    #[serde(default, deserialize_with = "crate::interactions::payload::blank")]
    pub enterprise_id: Option<String>,
    /// Whether the app is installed on the whole organization.
    #[serde(default, deserialize_with = "crate::interactions::payload::flag")]
    pub is_enterprise_install: bool,
    /// What [`open`](Self::open) opens a modal with, within three seconds.
    pub trigger_id: String,
    /// The app's ID.
    #[serde(default, deserialize_with = "crate::interactions::payload::blank")]
    pub api_app_id: Option<String>,
    response_url: String,
    #[serde(skip, default = "SlackClient::anonymous")]
    client: SlackClient,
}

impl Command {
    /// The installation the command comes from.
    #[must_use]
    pub fn workspace(&self) -> Workspace {
        Workspace {
            enterprise_id: self.enterprise_id.clone(),
            team_id: Some(self.team_id.clone()),
            is_enterprise_install: self.is_enterprise_install,
        }
    }

    /// A Web API client with the bot token of the command's workspace.
    #[must_use]
    pub const fn client(&self) -> &SlackClient {
        &self.client
    }

    /// Open a modal for the person who typed the command.
    ///
    /// # Errors
    ///
    /// Returns Slack's refusal, such as `expired_trigger_id` three seconds after the command.
    pub async fn open(&self, view: &View) -> Result<ViewInfo, Error> {
        self.client.views_open(&self.trigger_id, view).await
    }

    /// Answer through the command's response URL, without a token.
    ///
    /// # Errors
    ///
    /// Fails when Slack refuses the answer, such as after five answers or 30 minutes.
    pub async fn respond(&self, reply: Reply) -> laravel::Result<()> {
        crate::api::client::respond(Some(&self.response_url), &reply).await
    }

    pub(crate) fn with_client(mut self, client: SlackClient) -> Self {
        self.client = client;
        self
    }
}

impl fmt::Debug for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Command")
            .field("command", &self.command)
            .field("text", &self.text)
            .field("user_id", &self.user_id)
            .field("channel_id", &self.channel_id)
            .field("team_id", &self.team_id)
            .field("enterprise_id", &self.enterprise_id)
            .finish_non_exhaustive()
    }
}

/// The answer to a slash command: a message that only its user sees, one the whole channel sees,
/// or nothing.
///
/// ```
/// use laravel::slack::{Message, Section};
/// use laravel_slack::Reply;
///
/// let private = Reply::ephemeral("Deploying `api`…");
/// let public = Reply::in_channel(Message::new("Deployed").section(Section::new("*api* is live.")));
/// ```
#[derive(Debug, Clone, Default)]
pub struct Reply {
    message: Option<Message>,
    in_channel: bool,
}

impl Reply {
    /// A message only the user who typed the command sees.
    pub fn ephemeral(message: impl Into<Message>) -> Self {
        Self {
            message: Some(message.into()),
            in_channel: false,
        }
    }

    /// A message the whole channel sees, under the command, which the channel sees too.
    pub fn in_channel(message: impl Into<Message>) -> Self {
        Self {
            message: Some(message.into()),
            in_channel: true,
        }
    }

    /// No message: Slack only learns the command arrived.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// The answer's JSON, or `None` for an empty answer.
    pub(crate) fn to_json(&self) -> Option<Value> {
        let mut json = serde_json::to_value(self.message.as_ref()?).ok()?;
        json["response_type"] = if self.in_channel {
            "in_channel"
        } else {
            "ephemeral"
        }
        .into();
        Some(json)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_the_form_slack_sends() {
        let form = "token=gIkuvaNzQIHg97ATvDxqgjtO&team_id=T0001&team_domain=example&enterprise_id=&channel_id=C2147483705&channel_name=test&user_id=U2147483697&user_name=Steve&command=%2Fweather&text=94070&response_url=https%3A%2F%2Fhooks.slack.com%2Fcommands%2F1234%2F5678&trigger_id=13345224609.738474920.8088930838d88f008e0&api_app_id=A123456&is_enterprise_install=false";
        let fields: serde_json::Map<String, Value> =
            serde_urlencoded::from_str::<Vec<(String, String)>>(form)
                .unwrap()
                .into_iter()
                .map(|(name, value)| (name, value.into()))
                .collect();

        let command: Command = serde_json::from_value(fields.into()).unwrap();

        assert_eq!(
            (command.command.as_str(), command.text.as_str()),
            ("/weather", "94070")
        );
        assert_eq!(command.workspace(), Workspace::team("T0001"));
        assert_eq!(command.api_app_id.as_deref(), Some("A123456"));
        assert!(!format!("{command:?}").contains("hooks.slack.com"));
    }

    #[test]
    fn replies_say_who_sees_them() {
        assert_eq!(
            Reply::ephemeral("hi").to_json(),
            Some(json!({ "text": "hi", "response_type": "ephemeral" }))
        );
        assert_eq!(
            Reply::in_channel("hi").to_json().unwrap()["response_type"],
            "in_channel"
        );
        assert_eq!(Reply::empty().to_json(), None);
    }
}
