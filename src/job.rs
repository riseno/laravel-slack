use laravel::queue::{Attempt, Queueable, job};
use serde::Serialize;

use crate::{Error, Slack};

/// The job that runs a handler on the queue: the `index`th handler of an event's route, or a
/// queued slash command's. The queue worker registers the same handlers, so it finds it.
#[derive(Queueable)]
pub struct RunListener {
    event: Option<(String, usize)>,
    payload: String,
}

impl RunListener {
    /// Queue a handler with its payload, encrypted, since a command's response URL is a secret, as
    /// `laravel::slack` encrypts an action's interaction.
    pub(crate) async fn queue(
        event: Option<(String, usize)>,
        payload: &impl Serialize,
    ) -> laravel::Result<()> {
        let payload = laravel::crypt::encrypt(payload)?;

        Self { event, payload }.dispatch().await.map(drop)
    }
}

#[job(name = "laravel-slack.listener")]
impl RunListener {
    async fn handle(self, attempt: &Attempt) -> laravel::Result<()> {
        let slack = laravel::resolve::<Slack>().await?;
        let ran = match self.event {
            Some((route, index)) => {
                slack
                    .run_event(&route, index, laravel::crypt::decrypt(&self.payload)?)
                    .await
            }
            None => {
                slack
                    .run_command(laravel::crypt::decrypt(&self.payload)?)
                    .await
            }
        };

        // Slack asked for a longer wait than a call may take, so the job waits it out on the queue...
        match ran {
            Err(error) => match error.downcast_ref::<Error>() {
                Some(Error::RateLimited {
                    retry_after: Some(wait),
                    ..
                }) => {
                    attempt.release(*wait);
                    Ok(())
                }
                _ => Err(error),
            },
            ran => ran,
        }
    }
}

#[cfg(test)]
mod tests {
    use laravel::Application;
    use laravel::http::client;
    use laravel::testing::RunsJobs;
    use laravel::time::ToSpan;
    use serde_json::json;

    use super::*;
    use crate::{Command, SlackServiceProvider};

    async fn slow(command: Command) -> laravel::Result<()> {
        command.client().reactions_add("C1", "1.1", "eyes").await?;
        Ok(())
    }

    #[tokio::test]
    async fn a_rate_limit_longer_than_a_call_waits_releases_the_job_for_as_long() {
        let app = Application::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_env("SLACK_BOT_TOKEN", "xoxb-test")
            .with_providers(|providers| {
                providers.add(SlackServiceProvider::new(|slack| {
                    slack.queued_command("/slow", slow);
                }));
            })
            .create();
        app.scope(async || {
            let _http = client::fake().with(
                "slack.com/api/*",
                client::response().status(429).header("retry-after", "120"),
            );
            let command: Command = serde_json::from_value(json!({
                "command": "/slow", "user_id": "U1", "channel_id": "C1", "team_id": "T1",
                "trigger_id": "t", "response_url": "https://hooks.slack.com/commands/1",
            }))
            .unwrap();
            let job = RunListener {
                event: None,
                payload: laravel::crypt::encrypt(&command).unwrap(),
            };

            app.job(job).await.assert_released_after(120.seconds());
        })
        .await;
    }
}
