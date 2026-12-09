use std::fmt;

use serde_json::Value;

use crate::interactions::payload::text;
use crate::{Error, Reply, SlackClient, View, ViewInfo, Workspace};

/// A button or menu used with an action ID that [`Slack::action`](crate::Slack::action) routes,
/// in a message, a modal, or an App Home tab.
///
/// Laravel's own `Button::action` buttons don't come here: their clicks go on to
/// `laravel::slack::interactions`, which runs their `#[slack::action]`. Those work in messages
/// only, and this works anywhere, such as for a Home tab button that opens a modal.
pub struct BlockAction {
    /// The element's action ID.
    pub action_id: String,
    /// The block's ID.
    pub block_id: Option<String>,
    /// Who used it.
    pub user_id: String,
    /// The installation it comes from.
    pub workspace: Workspace,
    /// What [`open`](Self::open) opens a modal with.
    pub trigger_id: String,
    /// The view the element is in, for a modal or a Home tab.
    pub view_id: Option<String>,
    /// The view's version, for `views.update`.
    pub view_hash: Option<String>,
    /// The message's channel, for an element in a message.
    pub channel_id: Option<String>,
    /// The message's timestamp, for an element in a message.
    pub message_ts: Option<String>,
    value: Option<Value>,
    response_url: Option<String>,
    client: SlackClient,
}

impl BlockAction {
    pub(crate) fn from_payload(payload: &Value, action: &Value, client: SlackClient) -> Self {
        Self {
            action_id: text(&action["action_id"]).unwrap_or_default(),
            block_id: text(&action["block_id"]),
            user_id: text(&payload["user"]["id"]).unwrap_or_default(),
            workspace: crate::interactions::payload::workspace(payload),
            trigger_id: text(&payload["trigger_id"]).unwrap_or_default(),
            view_id: text(&payload["view"]["id"]),
            view_hash: text(&payload["view"]["hash"]),
            channel_id: text(&payload["container"]["channel_id"]),
            message_ts: text(&payload["container"]["message_ts"]),
            value: crate::interactions::submission::value(action),
            response_url: text(&payload["response_url"]),
            client,
        }
    }

    /// The button's value, or the option, date, user or conversation picked.
    #[must_use]
    pub fn value(&self) -> Option<&str> {
        self.value.as_ref().and_then(Value::as_str)
    }

    /// A Web API client with the bot token of the workspace.
    #[must_use]
    pub const fn client(&self) -> &SlackClient {
        &self.client
    }

    /// Open a modal for the person who used the element.
    ///
    /// # Errors
    ///
    /// Returns Slack's refusal, such as `expired_trigger_id`.
    pub async fn open(&self, view: &View) -> Result<ViewInfo, Error> {
        self.client.views_open(&self.trigger_id, view).await
    }

    /// Answer through the response URL, for an element in a message.
    ///
    /// # Errors
    ///
    /// Fails for an element in a view, which has no response URL, and when Slack refuses the
    /// answer.
    pub async fn respond(&self, reply: Reply) -> laravel::Result<()> {
        crate::api::client::respond(self.response_url.as_deref(), &reply).await
    }
}

impl fmt::Debug for BlockAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BlockAction")
            .field("action_id", &self.action_id)
            .field("block_id", &self.block_id)
            .field("user_id", &self.user_id)
            .field("workspace", &self.workspace)
            .field("view_id", &self.view_id)
            .field("value", &self.value)
            .finish_non_exhaustive()
    }
}
