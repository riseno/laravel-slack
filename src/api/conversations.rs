use serde::Deserialize;
use serde_json::{Map, Value};

use crate::{Error, MessageEvent, SlackClient};

/// How many items a page asks for, as Slack recommends.
const LIMIT: &str = "200";

/// A channel, private channel, or direct message conversation.
#[derive(Debug, Clone, Deserialize)]
pub struct Conversation {
    /// The conversation's ID, as in `C0123ABC`.
    pub id: String,
    /// The channel's name, without `#`. Direct messages have none.
    pub name: Option<String>,
    /// Whether it's a private channel.
    #[serde(default)]
    pub is_private: bool,
    /// Whether it's a direct message.
    #[serde(default)]
    pub is_im: bool,
    /// Whether the app is a member.
    #[serde(default)]
    pub is_member: bool,
    /// The rest of Slack's conversation object.
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// One page of a list, with the cursor of the next.
#[derive(Debug, Clone)]
pub struct Page<T> {
    /// The page's items.
    pub items: Vec<T>,
    /// The `cursor` of the next page, or `None` on the last.
    pub next_cursor: Option<String>,
}

#[derive(Deserialize)]
struct Paged<T> {
    #[serde(alias = "channels", alias = "messages")]
    items: Vec<T>,
    #[serde(default)]
    response_metadata: Metadata,
}

#[derive(Default, Deserialize)]
struct Metadata {
    #[serde(default)]
    next_cursor: String,
}

impl<T> From<Paged<T>> for Page<T> {
    fn from(paged: Paged<T>) -> Self {
        let cursor = paged.response_metadata.next_cursor;
        Self {
            items: paged.items,
            next_cursor: (!cursor.is_empty()).then_some(cursor),
        }
    }
}

/// A list's arguments, with the page's size and cursor.
fn paged<'a>(
    mut arguments: Vec<(&'a str, &'a str)>,
    cursor: Option<&'a str>,
) -> Vec<(&'a str, &'a str)> {
    arguments.push(("limit", LIMIT));
    arguments.extend(cursor.map(|cursor| ("cursor", cursor)));
    arguments
}

#[derive(Deserialize)]
struct One {
    channel: Conversation,
}

/// The `conversations.*` methods. The lists take the previous page's
/// [`next_cursor`](Page::next_cursor), or `None` for the first page.
impl SlackClient {
    /// `conversations.list`: the workspace's conversations of `types`, as in
    /// `"public_channel,private_channel"`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Api`] for Slack's refusal, such as `missing_scope`.
    pub async fn conversations_list(
        &self,
        types: &str,
        cursor: Option<&str>,
    ) -> Result<Page<Conversation>, Error> {
        self.call_form::<Paged<_>>("conversations.list", paged(vec![("types", types)], cursor))
            .await
            .map(Into::into)
    }

    /// `conversations.info`: one conversation.
    ///
    /// # Errors
    ///
    /// As [`conversations_list`](Self::conversations_list), such as `channel_not_found`.
    pub async fn conversations_info(&self, channel: &str) -> Result<Conversation, Error> {
        let one: One = self
            .call_form("conversations.info", [("channel", channel)])
            .await?;
        Ok(one.channel)
    }

    /// `conversations.history`: the conversation's messages, newest first.
    ///
    /// # Errors
    ///
    /// As [`conversations_list`](Self::conversations_list), such as `not_in_channel`.
    pub async fn conversations_history(
        &self,
        channel: &str,
        cursor: Option<&str>,
    ) -> Result<Page<MessageEvent>, Error> {
        self.call_form::<Paged<_>>(
            "conversations.history",
            paged(vec![("channel", channel)], cursor),
        )
        .await
        .map(Into::into)
    }

    /// `conversations.replies`: the thread of the message at `ts`, the parent first.
    ///
    /// # Errors
    ///
    /// As [`conversations_list`](Self::conversations_list), such as `thread_not_found`.
    pub async fn conversations_replies(
        &self,
        channel: &str,
        ts: &str,
        cursor: Option<&str>,
    ) -> Result<Page<MessageEvent>, Error> {
        let arguments = paged(vec![("channel", channel), ("ts", ts)], cursor);
        self.call_form::<Paged<_>>("conversations.replies", arguments)
            .await
            .map(Into::into)
    }

    /// `conversations.join`: add the app to a public channel.
    ///
    /// # Errors
    ///
    /// As [`conversations_list`](Self::conversations_list), such as `is_archived`.
    pub async fn conversations_join(&self, channel: &str) -> Result<Conversation, Error> {
        let one: One = self
            .call(
                "conversations.join",
                serde_json::json!({ "channel": channel }),
            )
            .await?;
        Ok(one.channel)
    }

    /// `conversations.open`: the direct message with one user, or a group direct message with
    /// several, opening it if needed.
    ///
    /// # Errors
    ///
    /// As [`conversations_list`](Self::conversations_list), such as `user_not_found`.
    pub async fn conversations_open(&self, users: &[&str]) -> Result<Conversation, Error> {
        let one: One = self
            .call(
                "conversations.open",
                serde_json::json!({ "users": users.join(",") }),
            )
            .await?;
        Ok(one.channel)
    }
}
