//! A Slack app set up the way the README says, to try the crate in a workspace of your own. The
//! README's "Trying it out" shows how to run it, over Socket Mode or behind a tunnel.
//!
//! `/deploy [service]` opens a modal, whose submission Laravel's validation checks, and posts the
//! deploy in the channel. `/deploys` answers later, from the queue, with the last deploys. A
//! mention of the app gets :eyes: and a reply in the thread with a Laravel `Button::action`. The
//! App Home lists the last deploys, with a button that opens the modal, as the `deploy` shortcut
//! does. `/` links to the OAuth install. Deploys and installs live in memory until it stops.

use std::process::ExitCode;

use laravel::foundation::ApplicationBuilder;
use laravel::prelude::*;

fn main() -> ExitCode {
    configure().run()
}

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_providers(|providers| {
            providers.add(laravel_slack::SlackServiceProvider::new(app::handlers));
        })
        .with_services(|app| {
            app.instance(deploys::Deploys::default());
        })
        // cloudflared or ngrok, on this machine, serves the app over HTTPS.
        .with_middleware(|middleware, _| {
            middleware.trust_proxies(["127.0.0.1"]);
        })
        .with_routing(|routing, _| {
            routing.routes(|route| {
                route.get("/", pages::home);
            });
        })
}

mod deploys {
    use std::collections::VecDeque;
    use std::sync::Mutex;

    /// How many deploys the Home tab and `/deploys` list.
    const KEPT: usize = 10;

    /// A deploy someone submitted.
    #[derive(Debug, Clone)]
    pub struct Deploy {
        pub user: String,
        pub service: String,
        pub version: String,
    }

    /// The last deploys, newest first.
    #[derive(Default)]
    pub struct Deploys(Mutex<VecDeque<Deploy>>);

    impl Deploys {
        pub fn all(&self) -> Vec<Deploy> {
            self.0.lock().unwrap().iter().cloned().collect()
        }

        pub fn push(&self, deploy: Deploy) {
            tracing::info!(
                service = deploy.service,
                version = deploy.version,
                "Deploy submitted"
            );
            let mut deploys = self.0.lock().unwrap();
            deploys.push_front(deploy);
            deploys.truncate(KEPT);
        }
    }
}

mod installs {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use async_trait::async_trait;
    use laravel_slack::{Installation, TokenStore, Workspace};

    /// Each workspace's install in memory, or `SLACK_BOT_TOKEN` for one installed by hand. With the
    /// `database` feature, `laravel_slack::DatabaseTokenStore` keeps them across restarts.
    #[derive(Default)]
    pub struct Installs(Mutex<HashMap<(String, String), Installation>>);

    fn key(workspace: &Workspace) -> (String, String) {
        let (enterprise, team) = workspace.key();
        (enterprise.to_owned(), team.to_owned())
    }

    #[async_trait]
    impl TokenStore for Installs {
        async fn save(&self, installation: &Installation) -> laravel::Result<()> {
            let mut installs = self.0.lock().unwrap();
            installs.insert(key(&installation.workspace), installation.clone());
            Ok(())
        }

        async fn find(&self, workspace: &Workspace) -> laravel::Result<Option<Installation>> {
            if let Some(installation) = self.0.lock().unwrap().get(&key(workspace)) {
                return Ok(Some(installation.clone()));
            }
            let token = laravel::config()
                .slack
                .bot_token
                .clone()
                .filter(|token| !token.is_empty());
            Ok(token.map(|bot_token| Installation {
                bot_token,
                bot_user_id: String::new(),
                scopes: Vec::new(),
                app_id: String::new(),
                workspace: workspace.clone(),
                team_name: None,
                enterprise_name: None,
                user_id: String::new(),
                webhook: None,
            }))
        }

        async fn delete(&self, workspace: &Workspace) -> laravel::Result<()> {
            self.0.lock().unwrap().remove(&key(workspace));
            Ok(())
        }
    }
}

mod app {
    use laravel::slack::{self, Button, Interaction, Message, Section};
    use laravel::time::civil::Date;
    use laravel::validation::Validate;
    use laravel_slack::{
        AppHomeOpened, AppMention, BlockAction, Command, Event, Input, Reply, Shortcut, Slack,
        View, ViewResponse, ViewSubmission,
    };
    use serde::{Deserialize, Serialize};
    use serde_json::json;

    use super::deploys::{Deploy, Deploys};

    pub fn handlers(slack: &mut Slack) {
        slack
            .token_store(super::installs::Installs::default())
            .command("/deploy", deploy)
            .queued_command("/deploys", list)
            .view("deploy", submitted)
            .shortcut("deploy", shortcut)
            .action("home_deploy", from_home)
            .event(mentioned)
            .home(home);
    }

    /// The deploy modal, which posts to `channel` when it's submitted.
    pub fn modal(service: &str, channel: &str) -> View {
        View::modal("Deploy")
            .callback_id("deploy")
            .submit("Deploy")
            .private_metadata(channel)
            .section(Section::new("Pick what to ship."))
            .input(
                Input::select(
                    "service",
                    "Service",
                    [("API", "api"), ("Web", "web"), ("Worker", "worker")],
                )
                .initial(service),
            )
            .input(Input::text("version", "Version").placeholder("v1.2.3"))
            .input(Input::date("on", "Date").optional())
            .input(Input::text("notes", "Notes").multiline().optional())
    }

    async fn deploy(command: Command) -> laravel::Result<Reply> {
        command
            .open(&modal(command.text.trim(), &command.channel_id))
            .await?;
        Ok(Reply::empty())
    }

    async fn shortcut(shortcut: Shortcut) -> laravel::Result<()> {
        shortcut.open(&modal("", "")).await?;
        Ok(())
    }

    async fn from_home(action: BlockAction) -> laravel::Result<()> {
        action
            .open(&modal(action.value().unwrap_or_default(), ""))
            .await?;
        Ok(())
    }

    #[derive(Deserialize, Validate)]
    struct Submitted {
        #[validate(required, one_of(["api", "web", "worker"]))]
        service: String,
        #[validate(required, starts_with("v"), max_length(20))]
        version: String,
        on: Option<Date>,
        #[validate(max_length(300))]
        notes: Option<String>,
    }

    async fn submitted(submission: ViewSubmission) -> laravel::Result<ViewResponse> {
        let deploy: Submitted = submission.validate().await?;
        // A modal from the shortcut or the Home tab has no channel, so it posts in the app's DM.
        let channel = match submission.private_metadata.as_str() {
            "" => submission.user_id.as_str(),
            channel => channel,
        };
        let when = deploy
            .on
            .map_or_else(|| "now".to_owned(), |on| format!("on {on}"));
        let mut section = Section::new(slack::markdown!(
            "{} is deploying *{}* `{}` {}",
            slack::mention(&submission.user_id),
            deploy.service,
            deploy.version,
            when,
        ));
        if let Some(notes) = &deploy.notes {
            section = section.field("Notes", notes);
        }
        let message = Message::new(format!("Deploying {} {}", deploy.service, deploy.version))
            .section(section);
        submission
            .client()
            .chat_post_message(channel, message)
            .await?;

        laravel::resolve::<Deploys>().await?.push(Deploy {
            user: submission.user_id.clone(),
            service: deploy.service,
            version: deploy.version,
        });
        Ok(ViewResponse::Close)
    }

    /// `/deploys`, from the queue, through the command's response URL.
    async fn list(command: Command) -> laravel::Result<()> {
        let deploys = laravel::resolve::<Deploys>().await?.all();
        let lines: Vec<String> = deploys
            .iter()
            .map(|deploy| {
                format!(
                    "• {} {} by <@{}>",
                    deploy.service, deploy.version, deploy.user
                )
            })
            .collect();
        let text = if lines.is_empty() {
            "No deploys yet.".to_owned()
        } else {
            lines.join("\n")
        };

        command
            .respond(Reply::ephemeral(slack::Markdown::raw(text)))
            .await
    }

    async fn mentioned(event: Event<AppMention>) -> laravel::Result<()> {
        let client = event.client();
        client
            .reactions_add(&event.channel, &event.ts, "eyes")
            .await?;
        let reply = Message::new("You rang?")
            .section(Section::new(slack::markdown!(
                "You rang, {}?",
                slack::mention(&event.user)
            )))
            .actions([Button::action(
                "Thanks!",
                Thanks {
                    user: event.user.clone(),
                },
            )
            .primary()])
            .thread(event.thread_ts.clone().unwrap_or_else(|| event.ts.clone()));
        client.chat_post_message(&event.channel, reply).await?;
        Ok(())
    }

    /// The button in the reply to a mention, which Laravel's own `slack::interactions` runs.
    #[derive(Serialize, Deserialize)]
    pub struct Thanks {
        user: String,
    }

    #[slack::action(name = "slack-demo.thanks")]
    impl Thanks {
        async fn handle(self, interaction: &Interaction) -> laravel::Result<()> {
            interaction
                .update(slack::markdown!(
                    "{} said thanks.",
                    slack::mention(interaction.user_id())
                ))
                .await
        }
    }

    async fn home(opened: Event<AppHomeOpened>) -> laravel::Result<View> {
        let deploys = laravel::resolve::<Deploys>().await?.all();
        let mut home = View::home()
            .header("Deploys")
            .section(Section::new(slack::markdown!(
                "Hello {}. The last deploys:",
                slack::mention(&opened.user)
            )));
        for deploy in &deploys {
            home = home.section(Section::new(slack::markdown!(
                "*{}* `{}` by {}",
                deploy.service,
                deploy.version,
                slack::mention(&deploy.user)
            )));
        }
        if deploys.is_empty() {
            home = home.context(["No deploys yet."]);
        }

        // A button routed by its action ID, since Laravel's `Button::action` runs only in messages.
        Ok(home.divider().block(json!({
            "type": "actions",
            "elements": [{
                "type": "button",
                "action_id": "home_deploy",
                "style": "primary",
                "text": { "type": "plain_text", "text": "Deploy" },
            }],
        })))
    }
}

mod pages {
    use laravel::view::Html;

    /// Links to the OAuth install when it's configured.
    pub async fn home() -> Html {
        let config = laravel::config();
        let install = match config.slack.client_id.as_deref() {
            Some(id) if !id.is_empty() => {
                let path = &config.section::<laravel_slack::SlackAppConfig>().install_path;
                format!(r#"<p><a href="{path}">Add to Slack</a></p>"#)
            }
            _ => "<p>Set <code>SLACK_CLIENT_ID</code> and <code>SLACK_CLIENT_SECRET</code> to install by OAuth.</p>".to_owned(),
        };

        Html::raw(format!(
            r#"<!doctype html><meta charset="utf-8"><title>laravel-slack demo</title>
            <h1>laravel-slack demo</h1>{install}"#
        ))
    }
}
