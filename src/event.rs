use std::ops::Deref;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::{SlackClient, Workspace};

/// An Events API event type, such as [`AppMention`] for `app_mention`.
///
/// Implement it for a struct of your own to handle another type:
///
/// ```
/// use laravel_slack::EventType;
///
/// #[derive(serde::Deserialize)]
/// pub struct ChannelCreated {
///     pub channel: serde_json::Value,
/// }
///
/// impl EventType for ChannelCreated {
///     const TYPE: &'static str = "channel_created";
/// }
/// ```
pub trait EventType: DeserializeOwned + Send + 'static {
    /// The event's `type`.
    const TYPE: &'static str;
}

/// An event a handler that [`Slack::event`](crate::Slack::event) registers receives, on the queue.
///
/// It dereferences to the event itself, as in `event.text` for an [`AppMention`].
#[derive(Debug)]
pub struct Event<E> {
    /// The event.
    pub event: E,
    /// The event's ID, unique across workspaces.
    pub event_id: String,
    /// When Slack sent the event, in seconds since the epoch.
    pub event_time: i64,
    /// The installation the event is for.
    pub workspace: Workspace,
    /// The app's ID.
    pub api_app_id: Option<String>,
    client: SlackClient,
}

impl<E> Event<E> {
    /// A Web API client with the bot token of the event's workspace.
    #[must_use]
    pub const fn client(&self) -> &SlackClient {
        &self.client
    }
}

impl<E> Deref for Event<E> {
    type Target = E;

    fn deref(&self) -> &E {
        &self.event
    }
}

/// The outer event, around the event of a `type`.
#[derive(Deserialize)]
pub(crate) struct Envelope {
    pub(crate) event: Value,
    pub(crate) event_id: String,
    #[serde(default)]
    event_time: i64,
    team_id: Option<String>,
    enterprise_id: Option<String>,
    api_app_id: Option<String>,
    #[serde(default)]
    authorizations: Vec<Workspace>,
}

impl Envelope {
    /// The installation the event is visible to, as its first authorization says.
    pub(crate) fn workspace(&self) -> Workspace {
        self.authorizations
            .first()
            .cloned()
            .unwrap_or_else(|| Workspace {
                enterprise_id: self.enterprise_id.clone(),
                team_id: self.team_id.clone(),
                is_enterprise_install: false,
            })
    }

    /// The keys that route the event: its type, and for a message with a subtype, the type and
    /// subtype, as in `message:bot_message`.
    pub(crate) fn routes(&self) -> Vec<String> {
        let kind = self.event["type"].as_str().unwrap_or_default();
        let mut routes = vec![kind.to_owned()];
        if let Some(subtype) = self.event["subtype"].as_str() {
            routes.push(format!("{kind}:{subtype}"));
        }
        routes
    }

    pub(crate) fn into_event<E: DeserializeOwned>(
        self,
        client: SlackClient,
    ) -> serde_json::Result<Event<E>> {
        Ok(Event {
            workspace: self.workspace(),
            event: serde_json::from_value(self.event)?,
            event_id: self.event_id,
            event_time: self.event_time,
            api_app_id: self.api_app_id,
            client,
        })
    }
}

/// `app_mention`: someone mentioned the app, with the `app_mentions:read` scope.
#[derive(Debug, Clone, Deserialize)]
pub struct AppMention {
    /// Who mentioned the app.
    pub user: String,
    /// The message, with the mention as `<@U0123ABC>`.
    pub text: String,
    /// The message's timestamp.
    pub ts: String,
    /// The channel.
    pub channel: String,
    /// The thread the message is in.
    pub thread_ts: Option<String>,
}

impl EventType for AppMention {
    const TYPE: &'static str = "app_mention";
}

/// `message`: a message in a channel the app is in, with the `channels:history`, `groups:history`,
/// `im:history` or `mpim:history` scope. Also the shape of the messages `conversations.history`
/// returns.
///
/// [`Slack::event`](crate::Slack::event) gets messages of every subtype, including the app's own
/// `bot_message`s, and [`Slack::message_subtype`](crate::Slack::message_subtype) gets one subtype.
#[derive(Debug, Clone, Deserialize)]
pub struct MessageEvent {
    /// Who posted it. Some subtypes have no user.
    pub user: Option<String>,
    /// The message's text.
    pub text: Option<String>,
    /// The message's timestamp.
    pub ts: String,
    /// The channel. History messages have none.
    pub channel: Option<String>,
    /// The kind of conversation: `channel`, `group`, `im` or `mpim`.
    pub channel_type: Option<String>,
    /// The thread the message is in.
    pub thread_ts: Option<String>,
    /// The subtype, as in `bot_message` or `message_changed`, or `None` for a plain message.
    pub subtype: Option<String>,
    /// The bot that posted it.
    pub bot_id: Option<String>,
    /// The rest of Slack's message object.
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl EventType for MessageEvent {
    const TYPE: &'static str = "message";
}

/// `reaction_added`: someone reacted to an item, with the `reactions:read` scope.
#[derive(Debug, Clone, Deserialize)]
pub struct ReactionAdded {
    /// Who reacted.
    pub user: String,
    /// The emoji's name, as in `thumbsup`.
    pub reaction: String,
    /// Who posted the item.
    pub item_user: Option<String>,
    /// What they reacted to.
    pub item: ReactionItem,
}

/// The item of a [`ReactionAdded`].
#[derive(Debug, Clone, Deserialize)]
pub struct ReactionItem {
    /// `message`, `file` or `file_comment`.
    #[serde(rename = "type")]
    pub kind: String,
    /// The message's channel.
    pub channel: Option<String>,
    /// The message's timestamp.
    pub ts: Option<String>,
}

impl EventType for ReactionAdded {
    const TYPE: &'static str = "reaction_added";
}

/// `member_joined_channel`: someone joined a channel the app is in, with the `channels:read` or
/// `groups:read` scope.
#[derive(Debug, Clone, Deserialize)]
pub struct MemberJoinedChannel {
    /// Who joined.
    pub user: String,
    /// The channel.
    pub channel: String,
    /// `C` for a public channel, `G` for a private one.
    pub channel_type: Option<String>,
    /// The joining user's workspace.
    pub team: Option<String>,
    /// Who invited them.
    pub inviter: Option<String>,
}

impl EventType for MemberJoinedChannel {
    const TYPE: &'static str = "member_joined_channel";
}

/// `app_home_opened`: someone opened the app's Home or Messages tab.
#[derive(Debug, Clone, Deserialize)]
pub struct AppHomeOpened {
    /// Who opened it.
    pub user: String,
    /// The direct message with the app.
    pub channel: String,
    /// `home` or `messages`.
    pub tab: String,
}

impl EventType for AppHomeOpened {
    const TYPE: &'static str = "app_home_opened";
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn routes_messages_by_type_and_subtype() {
        let envelope: Envelope = serde_json::from_value(json!({
            "event_id": "Ev1",
            "team_id": "T1",
            "event": { "type": "message", "subtype": "bot_message", "ts": "1.2", "bot_id": "B1" },
            "authorizations": [{ "enterprise_id": "E1", "team_id": "T1", "is_enterprise_install": true }],
        }))
        .unwrap();

        assert_eq!(envelope.routes(), ["message", "message:bot_message"]);
        assert_eq!(envelope.workspace().key(), ("E1", ""));
        let event: Event<MessageEvent> = envelope.into_event(SlackClient::anonymous()).unwrap();
        assert_eq!(
            (event.subtype.as_deref(), event.bot_id.as_deref()),
            (Some("bot_message"), Some("B1"))
        );
    }
}
