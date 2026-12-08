use laravel::slack::{Block, ContextElement, Element, Elements, Message, Section};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Map, Value, json};

use crate::{Error, SlackClient};

/// A modal or an App Home tab, built from blocks.
///
/// The layout blocks, such as [`section`](Self::section) and [`actions`](Self::actions), are
/// Laravel's own `laravel::slack` builders, escaped as a message's are. [`input`](Self::input)
/// adds the [`Input`] blocks a modal collects values with.
///
/// ```
/// use laravel::slack::Section;
/// use laravel_slack::{Input, View};
///
/// let modal = View::modal("Deploy")
///     .callback_id("deploy")
///     .submit("Deploy")
///     .section(Section::new("Pick what to ship."))
///     .input(Input::select("service", "Service", [("API", "api"), ("Web", "web")]))
///     .input(Input::date("on", "Date").optional())
///     .input(Input::text("notes", "Notes").multiline().optional());
/// ```
#[derive(Debug, Clone)]
pub struct View {
    fields: Map<String, Value>,
    blocks: Vec<Value>,
}

impl View {
    /// A modal with this title, of up to 24 characters.
    pub fn modal(title: impl Into<String>) -> Self {
        Self::of("modal").field("title", plain(title))
    }

    /// An App Home tab, which [`Slack::home`](crate::Slack::home) publishes.
    #[must_use]
    pub fn home() -> Self {
        Self::of("home")
    }

    fn of(kind: &str) -> Self {
        Self {
            fields: Map::from_iter([("type".into(), kind.into())]),
            blocks: Vec::new(),
        }
    }

    /// The ID that routes the modal's submission to [`Slack::view`](crate::Slack::view).
    #[must_use]
    pub fn callback_id(self, id: impl Into<String>) -> Self {
        self.field("callback_id", id.into())
    }

    /// The label of the button that submits the modal. A modal with inputs needs one.
    #[must_use]
    pub fn submit(self, label: impl Into<String>) -> Self {
        self.field("submit", plain(label))
    }

    /// The label of the button that closes the modal, "Cancel" by default.
    #[must_use]
    pub fn close(self, label: impl Into<String>) -> Self {
        self.field("close", plain(label))
    }

    /// Text that comes back with the submission, such as the ID of the record the modal edits.
    #[must_use]
    pub fn private_metadata(self, metadata: impl Into<String>) -> Self {
        self.field("private_metadata", metadata.into())
    }

    /// Send a `view_closed` to [`Slack::view_closed`](crate::Slack::view_closed) when the user
    /// closes the modal.
    #[must_use]
    pub fn notify_on_close(self) -> Self {
        self.field("notify_on_close", true)
    }

    /// Add a header block.
    #[must_use]
    pub fn header(self, text: impl Into<String>) -> Self {
        self.with_blocks_of(Message::default().header(text))
    }

    /// Add a section block, from a [`Section`] or the text for one.
    #[must_use]
    pub fn section(self, section: impl Into<Section>) -> Self {
        self.with_blocks_of(Message::default().section(section))
    }

    /// Add a divider.
    #[must_use]
    pub fn divider(self) -> Self {
        self.with_blocks_of(Message::default().divider())
    }

    /// Add a context block of small text and images.
    #[must_use]
    pub fn context(self, elements: impl Elements<ContextElement>) -> Self {
        self.with_blocks_of(Message::default().context(elements))
    }

    /// Add an actions block of buttons and menus.
    ///
    /// A `Button::action` here isn't routed: Laravel's `slack::interactions` only runs the actions
    /// of buttons in messages. Give a button in a view an action ID that
    /// [`Slack::action`](crate::Slack::action) routes instead, as a JSON [`block`](Self::block).
    #[must_use]
    pub fn actions(self, elements: impl Elements<Element>) -> Self {
        self.with_blocks_of(Message::default().actions(elements))
    }

    /// Add any block, including JSON.
    #[must_use]
    pub fn block(self, block: impl Into<Block>) -> Self {
        self.with_blocks_of(Message::default().block(block))
    }

    /// Add an input block.
    #[must_use]
    pub fn input(mut self, input: Input) -> Self {
        self.blocks.push(input.to_json());
        self
    }

    /// The view's JSON, which `views.open` and the other `views.*` methods take.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let mut view = self.fields.clone();
        view.insert("blocks".into(), self.blocks.clone().into());
        Value::Object(view)
    }

    fn field(mut self, name: &str, value: impl Into<Value>) -> Self {
        self.fields.insert(name.into(), value.into());
        self
    }

    /// The blocks of a message built with Laravel's builders, whose JSON is the same in a view.
    fn with_blocks_of(mut self, message: Message) -> Self {
        if let Ok(Value::Object(mut message)) = serde_json::to_value(message)
            && let Some(Value::Array(blocks)) = message.remove("blocks")
        {
            self.blocks.extend(blocks);
        }
        self
    }
}

impl Serialize for View {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.to_json().serialize(serializer)
    }
}

/// An input block, which a modal's submission returns the value of.
///
/// The block's ID names its value in
/// [`ViewSubmission::values`](crate::ViewSubmission::values) and its error in
/// [`ViewResponse::errors`](crate::ViewResponse::errors), so name it as the field it fills.
#[derive(Debug, Clone)]
pub struct Input {
    block_id: String,
    label: String,
    element: Map<String, Value>,
    optional: bool,
    hint: Option<String>,
}

impl Input {
    /// A plain-text input.
    pub fn text(block_id: impl Into<String>, label: impl Into<String>) -> Self {
        Self::of("plain_text_input", block_id, label)
    }

    /// A menu of `(label, value)` options, whose value the submission returns.
    pub fn select<L: Into<String>, V: Into<String>>(
        block_id: impl Into<String>,
        label: impl Into<String>,
        options: impl IntoIterator<Item = (L, V)>,
    ) -> Self {
        let options: Vec<Value> = options
            .into_iter()
            .map(|(label, value)| json!({ "text": plain(label), "value": value.into() }))
            .collect();
        Self::of("static_select", block_id, label).element("options", options)
    }

    /// A date picker, whose value is a date as in `2026-12-08`.
    pub fn date(block_id: impl Into<String>, label: impl Into<String>) -> Self {
        Self::of("datepicker", block_id, label)
    }

    /// A menu of the workspace's users, whose value is a user ID.
    pub fn users(block_id: impl Into<String>, label: impl Into<String>) -> Self {
        Self::of("users_select", block_id, label)
    }

    fn of(kind: &str, block_id: impl Into<String>, label: impl Into<String>) -> Self {
        let block_id = block_id.into();
        Self {
            element: Map::from_iter([
                ("type".into(), kind.into()),
                ("action_id".into(), block_id.clone().into()),
            ]),
            block_id,
            label: label.into(),
            optional: false,
            hint: None,
        }
    }

    /// Let a text input take several lines.
    #[must_use]
    pub fn multiline(self) -> Self {
        self.element("multiline", true)
    }

    /// Grey text shown while the input is empty.
    #[must_use]
    pub fn placeholder(self, text: impl Into<String>) -> Self {
        self.element("placeholder", plain(text))
    }

    /// The value the input starts with: text, a menu option's value, a date or a user ID.
    #[must_use]
    pub fn initial(self, value: impl Into<String>) -> Self {
        let value = value.into();
        match self.element["type"].as_str() {
            Some("static_select") => {
                let option = self.element["options"]
                    .as_array()
                    .and_then(|options| {
                        options
                            .iter()
                            .find(|option| option["value"] == value.as_str())
                    })
                    .cloned();
                match option {
                    Some(option) => self.element("initial_option", option),
                    None => self,
                }
            }
            Some("datepicker") => self.element("initial_date", value),
            Some("users_select") => self.element("initial_user", value),
            _ => self.element("initial_value", value),
        }
    }

    /// Let the modal submit without a value.
    #[must_use]
    pub const fn optional(mut self) -> Self {
        self.optional = true;
        self
    }

    /// Small text under the input.
    #[must_use]
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    fn element(mut self, name: &str, value: impl Into<Value>) -> Self {
        self.element.insert(name.into(), value.into());
        self
    }

    fn to_json(&self) -> Value {
        let mut block = json!({
            "type": "input",
            "block_id": self.block_id,
            "label": plain(&self.label),
            "element": self.element,
            "optional": self.optional,
        });
        if let Some(hint) = &self.hint {
            block["hint"] = plain(hint);
        }
        block
    }
}

fn plain(text: impl Into<String>) -> Value {
    json!({ "type": "plain_text", "text": text.into() })
}

/// A view Slack shows, by its ID.
#[derive(Debug, Clone, Deserialize)]
pub struct ViewInfo {
    /// The view's ID, which `views.update` takes.
    pub id: String,
    /// The view's version, which `views.update` takes to refuse a stale update.
    pub hash: Option<String>,
    /// The rest of Slack's view object.
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

#[derive(Deserialize)]
struct Shown {
    view: ViewInfo,
}

/// The `views.*` methods.
impl SlackClient {
    /// `views.open`: open `view` as a modal, within three seconds of the interaction that sent
    /// `trigger_id`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Api`] for Slack's refusal, such as `expired_trigger_id` or
    /// `invalid_arguments`.
    pub async fn views_open(&self, trigger_id: &str, view: &View) -> Result<ViewInfo, Error> {
        let shown: Shown = self
            .call(
                "views.open",
                json!({ "trigger_id": trigger_id, "view": view }),
            )
            .await?;
        Ok(shown.view)
    }

    /// `views.push`: show `view` on top of the open modal, up to three deep.
    ///
    /// # Errors
    ///
    /// As [`views_open`](Self::views_open), such as `push_limit_reached`.
    pub async fn views_push(&self, trigger_id: &str, view: &View) -> Result<ViewInfo, Error> {
        let shown: Shown = self
            .call(
                "views.push",
                json!({ "trigger_id": trigger_id, "view": view }),
            )
            .await?;
        Ok(shown.view)
    }

    /// `views.update`: replace the view `view_id` with `view`. With the `hash` Slack last sent,
    /// Slack refuses the update when the view changed since, with `hash_conflict`.
    ///
    /// # Errors
    ///
    /// As [`views_open`](Self::views_open), such as `not_found`.
    pub async fn views_update(
        &self,
        view_id: &str,
        hash: Option<&str>,
        view: &View,
    ) -> Result<ViewInfo, Error> {
        let mut arguments = json!({ "view_id": view_id, "view": view });
        if let Some(hash) = hash {
            arguments["hash"] = hash.into();
        }
        let shown: Shown = self.call("views.update", arguments).await?;
        Ok(shown.view)
    }

    /// `views.publish`: show `view` as `user_id`'s App Home tab.
    ///
    /// # Errors
    ///
    /// As [`views_open`](Self::views_open).
    pub async fn views_publish(&self, user_id: &str, view: &View) -> Result<ViewInfo, Error> {
        let shown: Shown = self
            .call("views.publish", json!({ "user_id": user_id, "view": view }))
            .await?;
        Ok(shown.view)
    }
}

#[cfg(test)]
mod tests {
    use laravel::slack::{Button, Section};

    use super::*;

    #[test]
    fn a_modal_holds_laravels_blocks_and_inputs() {
        let modal = View::modal("Deploy")
            .callback_id("deploy")
            .submit("Ship")
            .private_metadata("42")
            .notify_on_close()
            .section(Section::new("Ship *<b>*"))
            .actions([Button::link("Docs", "https://forge.test")])
            .input(
                Input::text("notes", "Notes")
                    .multiline()
                    .placeholder("Why?")
                    .initial("hotfix"),
            )
            .input(
                Input::select("service", "Service", [("API", "api"), ("Web", "web")])
                    .initial("web"),
            )
            .input(
                Input::date("on", "Date")
                    .initial("2026-12-08")
                    .optional()
                    .hint("Today by default"),
            )
            .input(Input::users("owner", "Owner").initial("U1"));

        let json = modal.to_json();
        assert_eq!(json["type"], "modal");
        assert_eq!(
            json["title"],
            json!({ "type": "plain_text", "text": "Deploy" })
        );
        assert_eq!(json["submit"]["text"], "Ship");
        assert_eq!(
            (
                &json["callback_id"],
                &json["private_metadata"],
                &json["notify_on_close"]
            ),
            (&json!("deploy"), &json!("42"), &json!(true))
        );
        assert_eq!(json["blocks"][0]["text"]["text"], "Ship *&lt;b&gt;*");
        assert_eq!(
            json["blocks"][1]["elements"][0]["url"],
            "https://forge.test"
        );
        assert_eq!(
            json["blocks"][2],
            json!({
                "type": "input",
                "block_id": "notes",
                "label": { "type": "plain_text", "text": "Notes" },
                "optional": false,
                "element": {
                    "type": "plain_text_input",
                    "action_id": "notes",
                    "multiline": true,
                    "placeholder": { "type": "plain_text", "text": "Why?" },
                    "initial_value": "hotfix",
                },
            })
        );
        assert_eq!(
            json["blocks"][3]["element"]["initial_option"]["value"],
            "web"
        );
        assert_eq!(
            json["blocks"][3]["element"]["options"][0]["text"]["text"],
            "API"
        );
        assert_eq!(json["blocks"][4]["element"]["initial_date"], "2026-12-08");
        assert_eq!(
            (
                &json["blocks"][4]["optional"],
                &json["blocks"][4]["hint"]["text"]
            ),
            (&json!(true), &json!("Today by default"))
        );
        assert_eq!(json["blocks"][5]["element"]["initial_user"], "U1");
    }

    #[test]
    fn a_home_tab_has_no_title() {
        let home = View::home().header("Welcome").divider();

        assert_eq!(
            home.to_json(),
            json!({
                "type": "home",
                "blocks": [
                    { "type": "header", "text": { "type": "plain_text", "text": "Welcome" } },
                    { "type": "divider" },
                ],
            })
        );
    }
}
