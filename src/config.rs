use std::fmt;

use laravel::config::Section;

/// What this crate reads from the environment, next to Laravel's own `slack` section, which holds
/// `SLACK_BOT_TOKEN`, `SLACK_SIGNING_SECRET`, `SLACK_CLIENT_ID` and `SLACK_CLIENT_SECRET`.
///
/// The `Debug` output never includes `app_token`.
#[derive(Clone, Section)]
pub struct SlackAppConfig {
    /// The app-level token, `xapp-…`, that `slack:socket` connects with, read from
    /// `SLACK_APP_TOKEN`.
    #[env("SLACK_APP_TOKEN")]
    pub app_token: Option<String>,
    /// The one route Slack sends events, slash commands and interactions to, read from
    /// `SLACK_EVENTS_PATH`.
    #[env("SLACK_EVENTS_PATH", default = "/slack/events")]
    pub events_path: String,
    /// The route that sends a browser to Slack's consent screen, read from `SLACK_INSTALL_PATH`.
    #[env("SLACK_INSTALL_PATH", default = "/slack/install")]
    pub install_path: String,
    /// The route Slack sends the browser back to, read from `SLACK_REDIRECT_PATH`.
    #[env("SLACK_REDIRECT_PATH", default = "/slack/oauth_redirect")]
    pub redirect_path: String,
    /// The full URL of the redirect route, when the app has several Redirect URLs, read from
    /// `SLACK_REDIRECT_URI`. Without it, Slack uses the first one.
    #[env("SLACK_REDIRECT_URI")]
    pub redirect_uri: Option<String>,
    /// The bot scopes the install asks for, read from `SLACK_SCOPES`, as in
    /// `commands,chat:write,app_mentions:read`.
    #[env("SLACK_SCOPES", separator = ",")]
    pub scopes: Vec<String>,
    /// Where the browser goes after an install, read from `SLACK_INSTALLED_URL`.
    #[env("SLACK_INSTALLED_URL", default = "/")]
    pub installed_url: String,
}

impl fmt::Debug for SlackAppConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SlackAppConfig")
            .field("app_token", &self.app_token.as_ref().map(|_| "[redacted]"))
            .field("events_path", &self.events_path)
            .field("install_path", &self.install_path)
            .field("redirect_path", &self.redirect_path)
            .field("redirect_uri", &self.redirect_uri)
            .field("scopes", &self.scopes)
            .field("installed_url", &self.installed_url)
            .finish()
    }
}
