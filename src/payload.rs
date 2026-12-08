//! What Slack's payloads share: form fields that arrive as strings, and where a request comes from.

use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::Workspace;

/// A flag, which a slash command's form sends as `"true"` or `"false"`.
pub(crate) fn flag<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    Ok(match Value::deserialize(deserializer)? {
        Value::Bool(flag) => flag,
        Value::String(flag) => flag == "true",
        _ => false,
    })
}

/// An ID that a form sends empty when there's none, such as `enterprise_id`.
pub(crate) fn blank<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    Ok(Option::<String>::deserialize(deserializer)?.filter(|id| !id.is_empty()))
}

/// A string field of a payload, if it's there.
pub(crate) fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

/// Where an interaction payload comes from: its `team` and `enterprise`, which are `null` for an
/// organization's install and outside an organization.
pub(crate) fn workspace(payload: &Value) -> Workspace {
    let id = |field: &str| text(&payload[field]["id"]);
    Workspace {
        enterprise_id: id("enterprise"),
        team_id: id("team").or_else(|| text(&payload["user"]["team_id"])),
        is_enterprise_install: payload["is_enterprise_install"].as_bool().unwrap_or(false),
    }
}
