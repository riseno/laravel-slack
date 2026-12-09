use std::sync::Arc;

use laravel::config::{Config, Env};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;

use crate::{Slack, SlackAppConfig};

/// Reads [`SlackAppConfig`], registers the app's [`Slack`] handlers, `slack:socket`, and the
/// routes Slack and browsers call:
///
/// | Route | For |
/// | --- | --- |
/// | `POST {SLACK_EVENTS_PATH}`, `/slack/events` | [Events, slash commands and interactions](crate::events), outside the `web` group |
/// | `GET {SLACK_INSTALL_PATH}`, `/slack/install` | The OAuth [install](crate::install), in the `web` group, when `SLACK_CLIENT_ID` is set |
/// | `GET {SLACK_REDIRECT_PATH}`, `/slack/oauth_redirect` | Slack's [redirect](crate::redirect) back, in the `web` group, when `SLACK_CLIENT_ID` is set |
///
/// With the `database` feature, it also registers the `slack_installations` migration.
///
/// Register it in `src/app.rs`, with a callback that registers your handlers:
///
/// ```no_run
/// use laravel::Application;
/// use laravel_slack::{Command, Reply};
///
/// async fn deploy(command: Command) -> laravel::Result<Reply> {
///     Ok(Reply::ephemeral(format!("Deploying {}…", command.text)))
/// }
///
/// let app = Application::configure().with_providers(|providers| {
///     providers.add(laravel_slack::SlackServiceProvider::new(|slack| {
///         slack.command("/deploy", deploy);
///     }));
/// });
/// # let _ = app;
/// ```
#[derive(Clone)]
pub struct SlackServiceProvider {
    handlers: Arc<dyn Fn(&mut Slack) + Send + Sync>,
}

impl SlackServiceProvider {
    /// A provider whose callback registers the app's handlers on its [`Slack`].
    pub fn new(handlers: impl Fn(&mut Slack) + Send + Sync + 'static) -> Self {
        Self {
            handlers: Arc::new(handlers),
        }
    }
}

impl ServiceProvider for SlackServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        app.discover(env!("CARGO_CRATE_NAME"));

        let mut slack = Slack::default();
        (self.handlers)(&mut slack);
        app.instance(slack);

        let paths = app.config().section::<SlackAppConfig>().clone();
        let installs = app
            .config()
            .slack
            .client_id
            .as_deref()
            .is_some_and(|id| !id.is_empty());
        let events_path = paths.events_path.clone();
        app.routing().routes(move |route| {
            route.post(&events_path, crate::events);
        });
        if installs {
            app.routing().web(move |route| {
                route.get(&paths.install_path, crate::install);
                route.get(&paths.redirect_path, crate::redirect);
            });
        }

        #[cfg(feature = "database")]
        app.migrations().add(crate::models::database::migrations());
    }
}
