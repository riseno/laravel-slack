use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use laravel::axum::body::Bytes;
use laravel::axum::http::HeaderMap;
use laravel::time::ToSpan;
use laravel::validation::InvalidInput;
use serde_json::Value;

use crate::event::Envelope;
use crate::job::RunListener;
use crate::{
    AppHomeOpened, BlockAction, Command, Event, EventType, MessageEvent, Reply, Shortcut,
    SlackClient, TokenStore, View, ViewClosed, ViewResponse, ViewSubmission, Workspace,
};

type Pending<T> = Pin<Box<dyn Future<Output = laravel::Result<T>> + Send>>;
type Handler<I, O = ()> = Arc<dyn Fn(I) -> Pending<O> + Send + Sync>;

fn handler<I, O, F, Fut>(handler: F) -> Handler<I, O>
where
    F: Fn(I) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = laravel::Result<O>> + Send + 'static,
{
    Arc::new(move |input| Box::pin(handler(input)))
}

/// How long an event's ID is remembered, to drop Slack's retries of it. Slack retries three times
/// within about five minutes.
// ponytail: an hour covers Slack's own retries; "Delayed Events" retries hourly for a day, so an
// app that turns it on and may be slow to answer would remember IDs for 25 hours instead.
const SEEN_FOR_HOURS: i64 = 1;

/// The app's slash commands, event handlers, modals, shortcuts and actions, as a Bolt app has.
///
/// [`SlackServiceProvider::new`](crate::SlackServiceProvider::new) hands one to your callback,
/// which registers each handler:
///
/// ```no_run
/// use laravel_slack::{AppMention, Command, Event, Reply, Slack};
///
/// async fn deploy(command: Command) -> laravel::Result<Reply> {
///     Ok(Reply::in_channel(format!("Deploying {}…", command.text)))
/// }
///
/// async fn mentioned(event: Event<AppMention>) -> laravel::Result<()> {
///     event.client().reactions_add(&event.channel, &event.ts, "eyes").await?;
///     Ok(())
/// }
///
/// fn slack(slack: &mut Slack) {
///     slack.command("/deploy", deploy).event(mentioned);
/// }
/// ```
///
/// Handlers that answer Slack, those of commands, modals, shortcuts and actions, run while Slack
/// waits up to three seconds. Event handlers and queued commands run on the queue. Each handler's
/// input has a [`SlackClient`] with the bot token of the workspace it came from.
#[derive(Default)]
pub struct Slack {
    commands: HashMap<String, Handler<Command, Reply>>,
    queued_commands: HashMap<String, Handler<Command>>,
    events: HashMap<String, Vec<Handler<(Envelope, SlackClient)>>>,
    views: HashMap<String, Handler<ViewSubmission, ViewResponse>>,
    closed: HashMap<String, Handler<ViewClosed>>,
    shortcuts: HashMap<String, Handler<Shortcut>>,
    actions: HashMap<String, Handler<BlockAction>>,
    tokens: Option<Arc<dyn TokenStore>>,
}

impl Slack {
    /// Answer the slash command `name`, as in `/deploy`, within three seconds.
    pub fn command<F, Fut>(&mut self, name: &str, answer: F) -> &mut Self
    where
        F: Fn(Command) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<Reply>> + Send + 'static,
    {
        self.commands.insert(name.to_owned(), handler(answer));
        self
    }

    /// Acknowledge the slash command `name` at once, and run `handle` on the queue, which answers
    /// through [`Command::respond`].
    pub fn queued_command<F, Fut>(&mut self, name: &str, handle: F) -> &mut Self
    where
        F: Fn(Command) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<()>> + Send + 'static,
    {
        self.queued_commands
            .insert(name.to_owned(), handler(handle));
        self
    }

    /// Handle events of the type the handler takes, as in `Event<AppMention>`, on the queue.
    pub fn event<E, F, Fut>(&mut self, handle: F) -> &mut Self
    where
        E: EventType,
        F: Fn(Event<E>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<()>> + Send + 'static,
    {
        self.route_event(E::TYPE.to_owned(), handle)
    }

    /// Handle the messages of one subtype, as in `bot_message` or `message_changed`, on the queue.
    pub fn message_subtype<F, Fut>(&mut self, subtype: &str, handle: F) -> &mut Self
    where
        F: Fn(Event<MessageEvent>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<()>> + Send + 'static,
    {
        self.route_event(format!("{}:{subtype}", MessageEvent::TYPE), handle)
    }

    /// Publish the view `render` returns as the App Home tab of whoever opens it, with
    /// `views.publish`, on the queue.
    pub fn home<F, Fut>(&mut self, render: F) -> &mut Self
    where
        F: Fn(Event<AppHomeOpened>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<View>> + Send + 'static,
    {
        let render = Arc::new(render);
        self.event(move |opened: Event<AppHomeOpened>| {
            let render = Arc::clone(&render);
            async move {
                if opened.tab != "home" {
                    return Ok(());
                }
                let (client, user) = (opened.client().clone(), opened.user.clone());
                let view = render(opened).await?;
                client.views_publish(&user, &view).await?;
                Ok(())
            }
        })
    }

    /// Answer the submission of modals with this callback ID, within three seconds.
    ///
    /// When `answer` fails with Laravel's `InvalidInput`, such as from
    /// [`ViewSubmission::validate`] or `invalid!`, Slack shows its messages under the inputs.
    pub fn view<F, Fut>(&mut self, callback_id: &str, answer: F) -> &mut Self
    where
        F: Fn(ViewSubmission) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<ViewResponse>> + Send + 'static,
    {
        self.views.insert(callback_id.to_owned(), handler(answer));
        self
    }

    /// Handle the closing of modals with this callback ID, made with
    /// [`View::notify_on_close`].
    pub fn view_closed<F, Fut>(&mut self, callback_id: &str, handle: F) -> &mut Self
    where
        F: Fn(ViewClosed) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<()>> + Send + 'static,
    {
        self.closed.insert(callback_id.to_owned(), handler(handle));
        self
    }

    /// Handle the global or message shortcut with this callback ID, within three seconds.
    pub fn shortcut<F, Fut>(&mut self, callback_id: &str, handle: F) -> &mut Self
    where
        F: Fn(Shortcut) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<()>> + Send + 'static,
    {
        self.shortcuts
            .insert(callback_id.to_owned(), handler(handle));
        self
    }

    /// Handle the buttons and menus with this action ID, within three seconds. Others go on to
    /// Laravel's `slack::interactions`.
    pub fn action<F, Fut>(&mut self, action_id: &str, handle: F) -> &mut Self
    where
        F: Fn(BlockAction) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<()>> + Send + 'static,
    {
        self.actions.insert(action_id.to_owned(), handler(handle));
        self
    }

    /// Keep each workspace's bot token in `store`, for an app installed in many workspaces.
    pub fn token_store(&mut self, store: impl TokenStore) -> &mut Self {
        self.tokens = Some(Arc::new(store));
        self
    }

    /// The token store, if there's one.
    #[must_use]
    pub fn tokens(&self) -> Option<&dyn TokenStore> {
        self.tokens.as_deref()
    }

    /// A client with the bot token of `workspace`: from the token store, or `SLACK_BOT_TOKEN`
    /// without one. A workspace without a token gets a client without one, whose calls Slack
    /// refuses with `not_authed`.
    ///
    /// # Errors
    ///
    /// Returns the token store's error.
    pub async fn client_for(&self, workspace: &Workspace) -> laravel::Result<SlackClient> {
        let client = match &self.tokens {
            Some(store) => store
                .find(workspace)
                .await?
                .map(|installation| SlackClient::new(installation.bot_token)),
            None => SlackClient::from_config().ok(),
        };

        Ok(client.unwrap_or_else(|| {
            tracing::warn!(?workspace, "No Slack bot token for the workspace");
            SlackClient::anonymous()
        }))
    }

    fn route_event<E, F, Fut>(&mut self, route: String, handle: F) -> &mut Self
    where
        E: EventType,
        F: Fn(Event<E>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<()>> + Send + 'static,
    {
        let handle = Arc::new(handle);
        let typed: Handler<(Envelope, SlackClient)> = Arc::new(move |(envelope, client)| {
            let handle = Arc::clone(&handle);
            Box::pin(async move { handle(envelope.into_event::<E>(client)?).await })
        });
        self.events.entry(route).or_default().push(typed);
        self
    }

    /// Answer a slash command: its reply's JSON, or `None` for an empty answer.
    pub(crate) async fn receive_command(&self, command: Command) -> laravel::Result<Option<Value>> {
        if self.queued_commands.contains_key(&command.command) {
            RunListener::queue(None, &command).await?;
            return Ok(None);
        }
        let Some(answer) = self.commands.get(&command.command) else {
            tracing::warn!(command = command.command, "A Slack command has no handler");
            return Ok(None);
        };
        let client = self.client_for(&command.workspace()).await?;

        Ok(answer(command.with_client(client)).await?.to_json())
    }

    /// Queue the handlers of an `event_callback`, once per event ID.
    pub(crate) async fn receive_event(&self, mut envelope: Value) -> laravel::Result<()> {
        // The deprecated verification token stays out of the queue...
        if let Some(fields) = envelope.as_object_mut() {
            fields.remove("token");
        }
        let parsed: Envelope = serde_json::from_value(envelope.clone()).map_err(|_| malformed())?;
        let seen = format!("laravel-slack:event:{}", parsed.event_id);
        if !laravel::cache::add(&seen, true, SEEN_FOR_HOURS.hours()).await? {
            tracing::debug!(
                event_id = parsed.event_id,
                "Dropped a Slack event that was already received"
            );
            return Ok(());
        }

        let queued = async {
            self.forget_uninstalled(&parsed).await?;
            for route in parsed.routes() {
                for index in 0..self.events.get(&route).map_or(0, Vec::len) {
                    RunListener::queue(Some((route.clone(), index)), &envelope).await?;
                }
            }
            laravel::Result::Ok(())
        };
        if let Err(error) = queued.await {
            // So Slack's retry of the event isn't dropped as a duplicate...
            laravel::cache::forget(&seen).await?;
            return Err(error);
        }

        Ok(())
    }

    /// Forget the token of a workspace that uninstalled the app or revoked its bot token.
    async fn forget_uninstalled(&self, envelope: &Envelope) -> laravel::Result<()> {
        let revoked = match envelope.event["type"].as_str() {
            Some("app_uninstalled") => true,
            Some("tokens_revoked") => envelope.event["tokens"]["bot"]
                .as_array()
                .is_some_and(|bots| !bots.is_empty()),
            _ => false,
        };
        match &self.tokens {
            Some(store) if revoked => store.delete(&envelope.workspace()).await,
            _ => Ok(()),
        }
    }

    /// Run a queued handler.
    pub(crate) async fn run_event(
        &self,
        route: &str,
        index: usize,
        envelope: Value,
    ) -> laravel::Result<()> {
        let Some(handle) = self
            .events
            .get(route)
            .and_then(|handlers| handlers.get(index))
        else {
            tracing::warn!(route, "A queued Slack event has no handler any more");
            return Ok(());
        };
        let envelope: Envelope = serde_json::from_value(envelope).map_err(|_| malformed())?;
        let client = self.client_for(&envelope.workspace()).await?;

        handle((envelope, client)).await
    }

    /// Run a queued slash command.
    pub(crate) async fn run_command(&self, command: Command) -> laravel::Result<()> {
        let Some(handle) = self.queued_commands.get(&command.command) else {
            tracing::warn!(
                command = command.command,
                "A queued Slack command has no handler any more"
            );
            return Ok(());
        };
        let client = self.client_for(&command.workspace()).await?;

        handle(command.with_client(client)).await
    }

    /// Answer an interaction: its answer's JSON, or `None` for an empty one.
    pub(crate) async fn receive_interaction(
        &self,
        payload: Value,
    ) -> laravel::Result<Option<Value>> {
        let workspace = crate::interactions::payload::workspace(&payload);
        let client = || self.client_for(&workspace);
        let callback_id = payload["callback_id"]
            .as_str()
            .or_else(|| payload["view"]["callback_id"].as_str())
            .unwrap_or_default();

        match payload["type"].as_str().unwrap_or_default() {
            "block_actions" => {
                let action = &payload["actions"][0];
                match self
                    .actions
                    .get(action["action_id"].as_str().unwrap_or_default())
                {
                    Some(handle) => {
                        handle(BlockAction::from_payload(&payload, action, client().await?)).await?
                    }
                    None => forward(&payload).await?,
                }
            }
            "shortcut" | "message_action" => match self.shortcuts.get(callback_id) {
                Some(handle) => handle(Shortcut::from_payload(&payload, client().await?)).await?,
                None => tracing::warn!(callback_id, "A Slack shortcut has no handler"),
            },
            "view_submission" => match self.views.get(callback_id) {
                Some(answer) => {
                    let submission = ViewSubmission::from_payload(&payload, client().await?);
                    return match answer(submission).await {
                        Ok(response) => Ok(response.to_json()),
                        Err(error) => match error.downcast_ref::<InvalidInput>() {
                            Some(invalid) => Ok(ViewResponse::from(invalid).to_json()),
                            None => Err(error),
                        },
                    };
                }
                None => tracing::warn!(callback_id, "A Slack modal's submission has no handler"),
            },
            "view_closed" => {
                if let Some(handle) = self.closed.get(callback_id) {
                    handle(ViewClosed::from_payload(&payload, client().await?)).await?;
                }
            }
            _ => {}
        }

        Ok(None)
    }
}

impl fmt::Debug for Slack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fn names<'a>(routes: impl Iterator<Item = &'a String>) -> Vec<&'a str> {
            let mut names: Vec<&str> = routes.map(String::as_str).collect();
            names.sort_unstable();
            names
        }
        f.debug_struct("Slack")
            .field(
                "commands",
                &names(self.commands.keys().chain(self.queued_commands.keys())),
            )
            .field("events", &names(self.events.keys()))
            .field("views", &names(self.views.keys()))
            .field("shortcuts", &names(self.shortcuts.keys()))
            .field("actions", &names(self.actions.keys()))
            .field("token_store", &self.tokens.is_some())
            .finish_non_exhaustive()
    }
}

pub(crate) fn malformed() -> laravel::Error {
    laravel::abort_with(400, "the Slack request is malformed")
}

/// Hand a `block_actions` payload to `laravel::slack::interactions`, which runs the
/// `#[slack::action]` behind a Laravel `Button::action` or menu. It takes only a signed request,
/// and a Socket Mode payload isn't one, so the payload is signed again with
/// `SLACK_SIGNING_SECRET`, as Slack signs it.
async fn forward(payload: &Value) -> laravel::Result<()> {
    let body =
        serde_urlencoded::to_string([("payload", payload.to_string())]).map_err(|_| malformed())?;
    let timestamp = laravel::now().timestamp().as_second().to_string();
    let signature = crate::http::signature::sign(
        &crate::http::signature::secret()?,
        &timestamp,
        body.as_bytes(),
    );
    let mut headers = HeaderMap::new();
    headers.insert(
        "content-type",
        "application/x-www-form-urlencoded"
            .parse()
            .expect("a valid header"),
    );
    headers.insert(
        "x-slack-request-timestamp",
        timestamp.parse().expect("a valid header"),
    );
    headers.insert(
        "x-slack-signature",
        signature.parse().expect("a valid header"),
    );

    laravel::slack::interactions(headers, Bytes::from(body))
        .await
        .map(drop)
}
