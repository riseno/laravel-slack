use laravel::container::Inject;
use laravel::http::{Query, Redirect};
use laravel::session::Session;
use laravel::slack::Webhook;
use serde::Deserialize;
use url::Url;

use crate::{Installation, Slack, SlackAppConfig, SlackClient, Workspace};

/// The session key of the install's `state`.
const STATE: &str = "laravel_slack_oauth_state";

/// `GET /slack/install`: send the browser to Slack's consent screen for `SLACK_SCOPES`, with a
/// random `state` in the session.
///
/// [`SlackServiceProvider`](crate::SlackServiceProvider) registers it in the `web` group when
/// `SLACK_CLIENT_ID` is set. Link to it from an **Add to Slack** button.
///
/// # Errors
///
/// Fails when `SLACK_CLIENT_ID` isn't set.
pub async fn install(session: Session) -> laravel::Result<Redirect> {
    let config = laravel::config();
    let app = config.section::<SlackAppConfig>();
    let state = laravel::str::random(40);
    session.put(STATE, &state);

    let mut url = Url::parse(&laravel::slack::authorize_url(&state, &app.scopes)?)?;
    if let Some(redirect_uri) = &app.redirect_uri {
        url.query_pairs_mut()
            .append_pair("redirect_uri", redirect_uri);
    }

    Ok(Redirect::to(String::from(url)))
}

/// What Slack's consent screen sends the browser back with.
#[laravel::query]
pub struct Callback {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

/// `GET /slack/oauth_redirect`: check the `state`, exchange the code for the workspace's bot
/// token, save the installation in the [`TokenStore`](crate::TokenStore), and send the browser to
/// `SLACK_INSTALLED_URL`.
///
/// # Errors
///
/// Returns a `403` when the `state` isn't the session's, a `400` when the user cancelled, and a
/// `500` when the app has no token store or Slack refuses the code.
pub async fn redirect(
    slack: Inject<Slack>,
    session: Session,
    Query(callback): Query<Callback>,
) -> laravel::Result<Redirect> {
    let expected = session.pull::<String>(STATE);
    laravel::abort_unless(expected.is_some() && expected == callback.state, 403)?;
    if let Some(error) = &callback.error {
        return Err(laravel::abort_with(
            400,
            format!("The Slack install didn't finish: {error}"),
        ));
    }
    let code = callback
        .code
        .as_deref()
        .ok_or_else(|| laravel::abort(400))?;
    let store = slack.tokens().ok_or_else(|| {
        laravel::Error::msg(
            "installing the Slack app needs a token store; call `slack.token_store(..)`",
        )
    })?;

    let installation = exchange(code).await?;
    store.save(&installation).await?;
    tracing::info!(workspace = ?installation.workspace, "Installed the Slack app");

    Ok(Redirect::to(
        laravel::config()
            .section::<SlackAppConfig>()
            .installed_url
            .clone(),
    ))
}

/// Exchange an OAuth code from Slack's consent screen for the installation, with
/// `oauth.v2.access`, for an install flow of your own.
///
/// It's `laravel::slack::install`, mirrored: that one's `Installation` has no organization, and an
/// organization's install, whose `team` is `null`, doesn't decode. This one sends
/// `SLACK_REDIRECT_URI`, too, when it's set, as Slack asks when the app has several Redirect URLs.
///
/// # Errors
///
/// Fails when `SLACK_CLIENT_ID` or `SLACK_CLIENT_SECRET` isn't set, and with Slack's refusal, such
/// as `invalid_code`.
pub async fn exchange(code: &str) -> laravel::Result<Installation> {
    let config = laravel::config();
    let present = |value: &Option<String>| value.clone().filter(|value| !value.is_empty());
    let (Some(client_id), Some(client_secret)) = (
        present(&config.slack.client_id),
        present(&config.slack.client_secret),
    ) else {
        return Err(laravel::Error::msg(
            "the Slack install needs your app's credentials; set `SLACK_CLIENT_ID` and `SLACK_CLIENT_SECRET`",
        ));
    };
    let mut form = vec![
        ("code", code.to_owned()),
        ("client_id", client_id),
        ("client_secret", client_secret),
    ];
    if let Some(redirect_uri) = &config.section::<SlackAppConfig>().redirect_uri {
        form.push(("redirect_uri", redirect_uri.clone()));
    }

    let access: Access = SlackClient::anonymous()
        .call_form("oauth.v2.access", form)
        .await?;
    Ok(access.into())
}

#[derive(Deserialize)]
struct Access {
    access_token: String,
    #[serde(default)]
    scope: String,
    bot_user_id: String,
    app_id: String,
    team: Option<Named>,
    enterprise: Option<Named>,
    #[serde(default)]
    is_enterprise_install: bool,
    authed_user: Option<Named>,
    incoming_webhook: Option<IncomingWebhook>,
}

#[derive(Deserialize)]
struct Named {
    id: String,
    name: Option<String>,
}

#[derive(Deserialize)]
struct IncomingWebhook {
    channel_id: String,
    channel: String,
    url: String,
}

impl From<Access> for Installation {
    fn from(access: Access) -> Self {
        let (team_id, team_name) = access
            .team
            .map_or((None, None), |team| (Some(team.id), team.name));
        let (enterprise_id, enterprise_name) =
            access.enterprise.map_or((None, None), |enterprise| {
                (Some(enterprise.id), enterprise.name)
            });
        Self {
            bot_token: access.access_token,
            bot_user_id: access.bot_user_id,
            scopes: access
                .scope
                .split(',')
                .filter(|scope| !scope.is_empty())
                .map(str::to_owned)
                .collect(),
            app_id: access.app_id,
            workspace: Workspace {
                enterprise_id,
                team_id,
                is_enterprise_install: access.is_enterprise_install,
            },
            team_name,
            enterprise_name,
            user_id: access.authed_user.map(|user| user.id).unwrap_or_default(),
            webhook: access.incoming_webhook.map(|webhook| Webhook {
                channel_id: webhook.channel_id,
                channel: webhook.channel,
                url: webhook.url,
            }),
        }
    }
}
