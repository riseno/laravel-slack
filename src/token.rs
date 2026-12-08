use std::fmt;

use async_trait::async_trait;
use laravel::slack::Webhook;
use serde::{Deserialize, Serialize};

/// The installation a request comes from: a workspace, or a whole Enterprise organization.
///
/// An app installed on an organization gets requests from each of its workspaces with
/// `is_enterprise_install`, and one token for all of them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Workspace {
    /// The Enterprise organization, as in `E0123ABC`.
    pub enterprise_id: Option<String>,
    /// The workspace, as in `T0123ABC`.
    pub team_id: Option<String>,
    /// Whether the app is installed on the whole organization.
    pub is_enterprise_install: bool,
}

impl Workspace {
    /// The workspace `team_id`.
    pub fn team(team_id: impl Into<String>) -> Self {
        Self {
            team_id: Some(team_id.into()),
            ..Self::default()
        }
    }

    /// The installation's key: the organization alone for an organization's install, or the
    /// organization and the workspace, with `""` for what's missing.
    #[must_use]
    pub fn key(&self) -> (&str, &str) {
        let enterprise = self.enterprise_id.as_deref().unwrap_or_default();
        let team = if self.is_enterprise_install {
            ""
        } else {
            self.team_id.as_deref().unwrap_or_default()
        };
        (enterprise, team)
    }
}

/// An install of the app, from `oauth.v2.access`: its bot token, and where it's installed.
///
/// `laravel::slack::install` exchanges a code too, but its `Installation` has no organization and
/// can't decode an organization's install, whose `team` is `null`, so this crate keeps its own.
/// The `Debug` output never includes `bot_token`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installation {
    /// The bot token, `xoxb-…`.
    pub bot_token: String,
    /// The app's bot user in the workspace.
    pub bot_user_id: String,
    /// The scopes granted to `bot_token`.
    pub scopes: Vec<String>,
    /// The app's ID.
    pub app_id: String,
    /// Where the app is installed.
    pub workspace: Workspace,
    /// The workspace's name, without an organization's install.
    pub team_name: Option<String>,
    /// The organization's name.
    pub enterprise_name: Option<String>,
    /// The user who installed the app.
    pub user_id: String,
    /// The incoming webhook made on the consent screen, with the `incoming-webhook` scope.
    #[serde(with = "webhook")]
    pub webhook: Option<Webhook>,
}

impl fmt::Debug for Installation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Installation")
            .field("bot_token", &"[redacted]")
            .field("bot_user_id", &self.bot_user_id)
            .field("scopes", &self.scopes)
            .field("app_id", &self.app_id)
            .field("workspace", &self.workspace)
            .field("team_name", &self.team_name)
            .field("enterprise_name", &self.enterprise_name)
            .field("user_id", &self.user_id)
            .field("webhook", &self.webhook)
            .finish()
    }
}

/// Laravel's `Webhook` has no serde, so it's stored as its three fields.
mod webhook {
    use laravel::slack::Webhook;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    struct Stored {
        channel_id: String,
        channel: String,
        url: String,
    }

    pub(super) fn serialize<S: Serializer>(
        webhook: &Option<Webhook>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        webhook
            .as_ref()
            .map(|webhook| Stored {
                channel_id: webhook.channel_id.clone(),
                channel: webhook.channel.clone(),
                url: webhook.url.clone(),
            })
            .serialize(serializer)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Webhook>, D::Error> {
        Ok(
            Option::<Stored>::deserialize(deserializer)?.map(|stored| Webhook {
                channel_id: stored.channel_id,
                channel: stored.channel,
                url: stored.url,
            }),
        )
    }
}

/// Where an app installed in many workspaces keeps each one's bot token.
///
/// Give a store to [`Slack::token_store`](crate::Slack::token_store), and the OAuth install
/// saves each installation in it, and each request's handler gets a client with the token of the
/// workspace it came from. Without a store, every client uses `SLACK_BOT_TOKEN`.
///
/// With the `database` feature, [`DatabaseTokenStore`](crate::DatabaseTokenStore) keeps them
/// encrypted in a table. Implement the trait with `#[async_trait]` to keep them elsewhere.
#[async_trait]
pub trait TokenStore: Send + Sync + 'static {
    /// Save an installation, replacing the workspace's earlier one.
    async fn save(&self, installation: &Installation) -> laravel::Result<()>;

    /// The workspace's installation, if it has one.
    async fn find(&self, workspace: &Workspace) -> laravel::Result<Option<Installation>>;

    /// Forget the workspace's installation, as when the app is uninstalled.
    async fn delete(&self, workspace: &Workspace) -> laravel::Result<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_organizations_install_is_keyed_by_the_organization_alone() {
        let workspace = Workspace {
            enterprise_id: Some("E1".into()),
            team_id: Some("T1".into()),
            is_enterprise_install: false,
        };

        assert_eq!(workspace.key(), ("E1", "T1"));
        assert_eq!(
            Workspace {
                is_enterprise_install: true,
                ..workspace
            }
            .key(),
            ("E1", "")
        );
        assert_eq!(Workspace::team("T2").key(), ("", "T2"));
    }
}
