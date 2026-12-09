use laravel::validation::{InvalidInput, Validate};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::interactions::payload::text;
use crate::{SlackClient, View, Workspace};

/// The fields of a state value that hold what was entered, by element type.
const VALUE_FIELDS: [&str; 12] = [
    "value",
    "selected_date",
    "selected_time",
    "selected_date_time",
    "selected_user",
    "selected_users",
    "selected_conversation",
    "selected_conversations",
    "selected_channel",
    "selected_channels",
    "rich_text_value",
    "files",
];

/// A modal someone submitted, which a handler that [`Slack::view`](crate::Slack::view) registers
/// answers with a [`ViewResponse`] within three seconds.
///
/// [`values`](Self::values) holds each input's value under its block ID, the way
/// [`Input`](crate::Input) names them: a string for text, a menu's option value, a date or a user,
/// and a list for a multi-select. Empty inputs are left out.
#[derive(Debug)]
pub struct ViewSubmission {
    /// The view's callback ID.
    pub callback_id: String,
    /// The view's ID.
    pub view_id: String,
    /// The view's version, for `views.update`.
    pub hash: Option<String>,
    /// The view's private metadata.
    pub private_metadata: String,
    /// Who submitted it.
    pub user_id: String,
    /// The installation it comes from.
    pub workspace: Workspace,
    /// What `views.push` takes, to show another view on top.
    pub trigger_id: Option<String>,
    values: Map<String, Value>,
    client: SlackClient,
}

impl ViewSubmission {
    pub(crate) fn from_payload(payload: &Value, client: SlackClient) -> Self {
        let view = &payload["view"];
        Self {
            callback_id: text(&view["callback_id"]).unwrap_or_default(),
            view_id: text(&view["id"]).unwrap_or_default(),
            hash: text(&view["hash"]),
            private_metadata: text(&view["private_metadata"]).unwrap_or_default(),
            user_id: text(&payload["user"]["id"]).unwrap_or_default(),
            workspace: crate::interactions::payload::workspace(payload),
            trigger_id: text(&payload["trigger_id"]),
            values: values(&view["state"]["values"]),
            client,
        }
    }

    /// Each input's value under its block ID.
    #[must_use]
    pub const fn values(&self) -> &Map<String, Value> {
        &self.values
    }

    /// The text of the input with this block ID.
    #[must_use]
    pub fn value(&self, block_id: &str) -> Option<&str> {
        self.values.get(block_id).and_then(Value::as_str)
    }

    /// The values as a struct whose fields are named as the block IDs.
    ///
    /// # Errors
    ///
    /// Fails when a value is missing or of another type.
    pub fn decode<T: DeserializeOwned>(&self) -> serde_json::Result<T> {
        serde_json::from_value(Value::Object(self.values.clone()))
    }

    /// Check the values against `T`'s `#[validate(..)]` rules, with Laravel's validation, then
    /// decode them.
    ///
    /// Return its error with `?`, and Slack shows each message under its input, as a
    /// [`ViewResponse::errors`] does:
    ///
    /// ```
    /// use laravel::validation::Validate;
    /// use laravel_slack::{ViewResponse, ViewSubmission};
    ///
    /// #[derive(serde::Deserialize, Validate)]
    /// struct Deploy {
    ///     #[validate(required)]
    ///     service: String,
    ///     #[validate(max_length(200))]
    ///     notes: Option<String>,
    /// }
    ///
    /// async fn submitted(submission: ViewSubmission) -> laravel::Result<ViewResponse> {
    ///     let deploy: Deploy = submission.validate().await?;
    ///
    ///     Ok(ViewResponse::Close)
    /// }
    /// ```
    ///
    /// # Errors
    ///
    /// Returns the [`InvalidInput`] of the fields that fail, or the error of a rule that can't run.
    pub async fn validate<T: DeserializeOwned + Validate>(&self) -> laravel::Result<T> {
        T::declared_rules().validate(&self.values).await?;

        self.decode()
            .map_err(|error| laravel::abort_with(422, error.to_string()))
    }

    /// A Web API client with the bot token of the submission's workspace.
    #[must_use]
    pub const fn client(&self) -> &SlackClient {
        &self.client
    }
}

/// How Slack answers a submitted modal.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub enum ViewResponse {
    /// Close the submitted view, and show the one under it, if any.
    #[default]
    Close,
    /// Close the whole modal.
    Clear,
    /// Replace the submitted view.
    Update(View),
    /// Show another view on top of the submitted one.
    Push(View),
    /// Keep the view open with a message under each input, by its block ID.
    Errors(Map<String, Value>),
}

impl ViewResponse {
    /// Keep the view open with these `(block ID, message)` errors.
    pub fn errors<B: Into<String>, M: Into<String>>(
        errors: impl IntoIterator<Item = (B, M)>,
    ) -> Self {
        Self::Errors(
            errors
                .into_iter()
                .map(|(block_id, message)| (block_id.into(), message.into().into()))
                .collect(),
        )
    }

    /// The answer's JSON, or `None` for a plain acknowledgment.
    pub(crate) fn to_json(&self) -> Option<Value> {
        Some(match self {
            Self::Close => return None,
            Self::Clear => json!({ "response_action": "clear" }),
            Self::Update(view) => json!({ "response_action": "update", "view": view }),
            Self::Push(view) => json!({ "response_action": "push", "view": view }),
            Self::Errors(errors) => json!({ "response_action": "errors", "errors": errors }),
        })
    }
}

/// Each field's first message, which Slack shows under the input with that block ID.
impl From<&InvalidInput> for ViewResponse {
    fn from(invalid: &InvalidInput) -> Self {
        Self::errors(
            invalid
                .errors()
                .iter()
                .filter_map(|(field, messages)| Some((field.as_str(), messages.first()?.as_str()))),
        )
    }
}

/// A modal someone closed, which Slack sends only for views made with
/// [`View::notify_on_close`](crate::View::notify_on_close).
#[derive(Debug)]
pub struct ViewClosed {
    /// The view's callback ID.
    pub callback_id: String,
    /// The view's ID.
    pub view_id: String,
    /// The view's private metadata.
    pub private_metadata: String,
    /// Whether the whole modal closed, rather than one view of it.
    pub is_cleared: bool,
    /// Who closed it.
    pub user_id: String,
    /// The installation it comes from.
    pub workspace: Workspace,
    client: SlackClient,
}

impl ViewClosed {
    pub(crate) fn from_payload(payload: &Value, client: SlackClient) -> Self {
        let view = &payload["view"];
        Self {
            callback_id: text(&view["callback_id"]).unwrap_or_default(),
            view_id: text(&view["id"]).unwrap_or_default(),
            private_metadata: text(&view["private_metadata"]).unwrap_or_default(),
            is_cleared: payload["is_cleared"].as_bool().unwrap_or(false),
            user_id: text(&payload["user"]["id"]).unwrap_or_default(),
            workspace: crate::interactions::payload::workspace(payload),
            client,
        }
    }

    /// A Web API client with the bot token of the workspace.
    #[must_use]
    pub const fn client(&self) -> &SlackClient {
        &self.client
    }
}

/// `state.values`, as each block's value under its block ID.
fn values(state: &Value) -> Map<String, Value> {
    let Some(blocks) = state.as_object() else {
        return Map::new();
    };
    blocks
        .iter()
        .filter_map(|(block_id, actions)| {
            let action = actions.as_object()?.values().next()?;
            Some((block_id.clone(), value(action)?))
        })
        .collect()
}

/// What an element holds: a state value's entry, or a `block_actions` action.
pub(crate) fn value(action: &Value) -> Option<Value> {
    let entered = if let Some(option) = action.get("selected_option") {
        option.get("value").cloned()
    } else if let Some(Value::Array(options)) = action.get("selected_options") {
        Some(
            options
                .iter()
                .map(|option| option["value"].clone())
                .collect(),
        )
    } else {
        VALUE_FIELDS
            .iter()
            .find_map(|field| action.get(*field))
            .cloned()
    };
    entered.filter(|value| !value.is_null())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_keyed_by_block_and_leave_out_empty_inputs() {
        let state = json!({
            "notes": { "notes": { "type": "plain_text_input", "value": "hotfix" } },
            "empty": { "empty": { "type": "plain_text_input", "value": null } },
            "service": { "service": { "type": "static_select", "selected_option": { "text": {}, "value": "api" } } },
            "none": { "none": { "type": "static_select", "selected_option": null } },
            "on": { "on": { "type": "datepicker", "selected_date": "2026-12-08" } },
            "owner": { "owner": { "type": "users_select", "selected_user": "U1" } },
            "tags": { "tags": { "type": "multi_static_select", "selected_options": [{ "value": "a" }, { "value": "b" }] } },
        });

        assert_eq!(
            Value::Object(values(&state)),
            json!({ "notes": "hotfix", "service": "api", "on": "2026-12-08", "owner": "U1", "tags": ["a", "b"] })
        );
    }

    #[test]
    fn responses_carry_their_action() {
        assert_eq!(ViewResponse::Close.to_json(), None);
        assert_eq!(
            ViewResponse::Clear.to_json(),
            Some(json!({ "response_action": "clear" }))
        );
        assert_eq!(
            ViewResponse::from(
                &InvalidInput::new()
                    .with("service", "Pick one.")
                    .with("service", "Really.")
            )
            .to_json(),
            Some(json!({ "response_action": "errors", "errors": { "service": "Pick one." } }))
        );
        assert_eq!(
            ViewResponse::Push(View::modal("Next")).to_json().unwrap()["view"]["title"]["text"],
            "Next"
        );
    }
}
