use std::fmt;

use serde_json::Value;

use crate::interactions::payload::text;
use crate::{Error, MessageEvent, Reply, SlackClient, View, ViewInfo, Workspace};

/// A global shortcut, from Slack's shortcuts menu, or a message shortcut, from a message's menu.
///
/// A handler that [`Slack::shortcut`](crate::Slack::shortcut) registers runs before Slack's three
/// seconds are up, usually to [`open`](Self::open) a modal. The `Debug` output never includes the
/// response URL.
pub struct Shortcut {
    /// The shortcut's callback ID, set in the app's settings.
    pub callback_id: String,
    /// Who used it.
    pub user_id: String,
    /// The installation it comes from.
    pub workspace: Workspace,
    /// What [`open`](Self::open) opens a modal with.
    pub trigger_id: String,
    /// The message's channel, for a message shortcut.
    pub channel_id: Option<String>,
    /// The message, for a message shortcut.
    pub message: Option<MessageEvent>,
    response_url: Option<String>,
    client: SlackClient,
}

impl Shortcut {
    pub(crate) fn from_payload(payload: &Value, client: SlackClient) -> Self {
        Self {
            callback_id: text(&payload["callback_id"]).unwrap_or_default(),
            user_id: text(&payload["user"]["id"]).unwrap_or_default(),
            workspace: crate::interactions::payload::workspace(payload),
            trigger_id: text(&payload["trigger_id"]).unwrap_or_default(),
            channel_id: text(&payload["channel"]["id"]),
            message: serde_json::from_value(payload["message"].clone()).ok(),
            response_url: text(&payload["response_url"]),
            client,
        }
    }

    /// Whether it's a message shortcut.
    #[must_use]
    pub const fn is_message_shortcut(&self) -> bool {
        self.message.is_some()
    }

    /// A Web API client with the bot token of the shortcut's workspace.
    #[must_use]
    pub const fn client(&self) -> &SlackClient {
        &self.client
    }

    /// Open a modal for the person who used the shortcut.
    ///
    /// # Errors
    ///
    /// Returns Slack's refusal, such as `expired_trigger_id`.
    pub async fn open(&self, view: &View) -> Result<ViewInfo, Error> {
        self.client.views_open(&self.trigger_id, view).await
    }

    /// Answer in the message's channel through the response URL, for a message shortcut.
    ///
    /// # Errors
    ///
    /// Fails for a global shortcut, which has no response URL, and when Slack refuses the answer.
    pub async fn respond(&self, reply: Reply) -> laravel::Result<()> {
        crate::api::client::respond(self.response_url.as_deref(), &reply).await
    }
}

impl fmt::Debug for Shortcut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Shortcut")
            .field("callback_id", &self.callback_id)
            .field("user_id", &self.user_id)
            .field("workspace", &self.workspace)
            .field("channel_id", &self.channel_id)
            .finish_non_exhaustive()
    }
}
