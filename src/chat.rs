use laravel::slack::Message;
use laravel::time::Timestamp;
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::{Map, Value};

use crate::{Error, SlackClient};

/// A message Slack posted, by its channel and timestamp.
#[derive(Debug, Clone, Deserialize)]
pub struct Posted {
    /// The channel's ID.
    pub channel: String,
    /// The message's timestamp, or `ts`, which identifies it in the channel.
    pub ts: String,
}

/// A message `chat.scheduleMessage` will post.
#[derive(Debug, Clone, Deserialize)]
pub struct Scheduled {
    /// The channel's ID.
    pub channel: String,
    /// The ID that `chat.deleteScheduledMessage` takes.
    pub scheduled_message_id: String,
    /// When Slack posts it, in seconds since the epoch.
    pub post_at: i64,
}

/// The `chat.*` methods. Each takes Laravel's [`Message`], a string or `slack::Markdown`, whose
/// blocks are the framework's Block Kit builders.
impl SlackClient {
    /// `chat.postMessage`: post `message` to a channel, or to a user's direct messages with the app.
    ///
    /// ```no_run
    /// use laravel::slack::{Message, Section};
    /// # async fn example(slack: &laravel_slack::SlackClient) -> laravel::Result<()> {
    /// let posted = slack
    ///     .chat_post_message("C0123ABC", Message::new("Deployed").section(Section::new("*forge* is live.")))
    ///     .await?;
    /// slack.chat_post_message("C0123ABC", Message::new("Logs attached").thread(&posted.ts)).await?;
    /// # Ok(()) }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`Error::Api`] for Slack's refusal, such as `channel_not_found` or `not_in_channel`.
    pub async fn chat_post_message(
        &self,
        channel: &str,
        message: impl Into<Message>,
    ) -> Result<Posted, Error> {
        self.call(
            "chat.postMessage",
            with(message, [("channel", channel.into())]),
        )
        .await
    }

    /// `chat.postEphemeral`: post `message` that only `user` sees in the channel, and return its
    /// timestamp.
    ///
    /// # Errors
    ///
    /// As [`chat_post_message`](Self::chat_post_message), such as `user_not_in_channel`.
    pub async fn chat_post_ephemeral(
        &self,
        channel: &str,
        user: &str,
        message: impl Into<Message>,
    ) -> Result<String, Error> {
        #[derive(Deserialize)]
        struct Answer {
            message_ts: String,
        }

        let arguments = with(
            message,
            [("channel", channel.into()), ("user", user.into())],
        );
        let answer: Answer = self.call("chat.postEphemeral", arguments).await?;
        Ok(answer.message_ts)
    }

    /// `chat.update`: replace the message at `ts` with `message`.
    ///
    /// # Errors
    ///
    /// As [`chat_post_message`](Self::chat_post_message), such as `cant_update_message`.
    pub async fn chat_update(
        &self,
        channel: &str,
        ts: &str,
        message: impl Into<Message>,
    ) -> Result<Posted, Error> {
        let arguments = with(message, [("channel", channel.into()), ("ts", ts.into())]);
        self.call("chat.update", arguments).await
    }

    /// `chat.delete`: delete the message at `ts`.
    ///
    /// # Errors
    ///
    /// As [`chat_post_message`](Self::chat_post_message), such as `message_not_found`.
    pub async fn chat_delete(&self, channel: &str, ts: &str) -> Result<(), Error> {
        let arguments = serde_json::json!({ "channel": channel, "ts": ts });
        self.call::<IgnoredAny>("chat.delete", arguments)
            .await
            .map(drop)
    }

    /// `chat.scheduleMessage`: post `message` at `post_at`, up to 120 days ahead.
    ///
    /// # Errors
    ///
    /// As [`chat_post_message`](Self::chat_post_message), such as `time_in_past`.
    pub async fn chat_schedule_message(
        &self,
        channel: &str,
        post_at: Timestamp,
        message: impl Into<Message>,
    ) -> Result<Scheduled, Error> {
        let arguments = with(
            message,
            [
                ("channel", channel.into()),
                ("post_at", post_at.as_second().into()),
            ],
        );
        self.call("chat.scheduleMessage", arguments).await
    }
}

/// The message's JSON, with the method's other arguments.
fn with<const N: usize>(
    message: impl Into<Message>,
    arguments: [(&str, Value); N],
) -> Map<String, Value> {
    let Ok(Value::Object(mut body)) = serde_json::to_value(message.into()) else {
        unreachable!("a message serializes to an object");
    };
    body.extend(arguments.map(|(name, value)| (name.to_owned(), value)));
    body
}
