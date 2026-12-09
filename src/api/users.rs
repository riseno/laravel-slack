use serde::Deserialize;
use serde_json::{Map, Value};

use crate::{Error, SlackClient};

/// A member of a workspace.
#[derive(Debug, Clone, Deserialize)]
pub struct User {
    /// The user's ID, as in `U0123ABC`.
    pub id: String,
    /// The user's workspace.
    pub team_id: Option<String>,
    /// The user's handle.
    pub name: Option<String>,
    /// The user's full name.
    pub real_name: Option<String>,
    /// The user's time zone, as in `Europe/Amsterdam`.
    pub tz: Option<String>,
    /// Whether the user is a bot.
    #[serde(default)]
    pub is_bot: bool,
    /// Whether the user was deactivated.
    #[serde(default)]
    pub deleted: bool,
    /// The user's profile.
    #[serde(default)]
    pub profile: Profile,
    /// The rest of Slack's user object.
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// The parts of a user's profile most apps read.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Profile {
    /// The user's email address, with the `users:read.email` scope.
    pub email: Option<String>,
    /// The name the user chose to show.
    pub display_name: Option<String>,
    /// The user's full name.
    pub real_name: Option<String>,
}

#[derive(Deserialize)]
struct One {
    user: User,
}

/// The `users.*` methods.
impl SlackClient {
    /// `users.info`: one user.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Api`] for Slack's refusal, such as `user_not_found`.
    pub async fn users_info(&self, user: &str) -> Result<User, Error> {
        let one: One = self.call_form("users.info", [("user", user)]).await?;
        Ok(one.user)
    }

    /// `users.lookupByEmail`: the user with this email address, with the `users:read.email`
    /// scope.
    ///
    /// # Errors
    ///
    /// As [`users_info`](Self::users_info), such as `users_not_found`.
    pub async fn users_lookup_by_email(&self, email: &str) -> Result<User, Error> {
        let one: One = self
            .call_form("users.lookupByEmail", [("email", email)])
            .await?;
        Ok(one.user)
    }
}
