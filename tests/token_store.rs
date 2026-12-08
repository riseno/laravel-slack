//! `DatabaseTokenStore` on SQLite, with the crate's migration.

mod common;

use laravel::testing::prelude::*;
use laravel_slack::{DatabaseTokenStore, Slack, TokenStore, Workspace};

use common::*;

fn create_with_database() -> Application {
    configure_with(|slack| {
        handlers(slack);
        slack.token_store(DatabaseTokenStore);
    })
    .with_envs([("DATABASE_URL", "sqlite::memory:"), ("SLACK_BOT_TOKEN", "")])
    .refresh_database()
    .create()
}

#[laravel::test(app = create_with_database)]
async fn installations_are_kept_encrypted_per_workspace(app: Application) {
    let store = DatabaseTokenStore;
    let organization = Workspace {
        enterprise_id: Some("E1".into()),
        team_id: Some("T9".into()),
        is_enterprise_install: true,
    };
    let mut org_install = installation("T9", "xoxb-org");
    org_install.workspace = organization.clone();

    store.save(&installation("T1", "xoxb-first")).await.unwrap();
    store
        .save(&installation("T1", "xoxb-second"))
        .await
        .unwrap();
    store.save(&installation("T2", "xoxb-two")).await.unwrap();
    store.save(&org_install).await.unwrap();

    app.assert_database_count("slack_installations", 3).await;
    let found = |workspace: Workspace| async move {
        store
            .find(&workspace)
            .await
            .unwrap()
            .map(|found| found.bot_token)
    };
    assert_eq!(
        found(Workspace::team("T1")).await.as_deref(),
        Some("xoxb-second")
    );
    assert_eq!(found(Workspace::team("T3")).await, None);
    // Any of the organization's workspaces finds its install...
    let elsewhere = Workspace {
        team_id: Some("T5".into()),
        ..organization
    };
    assert_eq!(found(elsewhere).await.as_deref(), Some("xoxb-org"));

    let stored: Vec<String> = laravel::db::query!("SELECT installation FROM slack_installations")
        .select()
        .await
        .unwrap()
        .iter()
        .map(|row| row.try_get::<String>("installation").unwrap())
        .collect();
    assert!(stored.iter().all(|row| !row.contains("xoxb")), "{stored:?}");

    store.delete(&Workspace::team("T2")).await.unwrap();
    assert_eq!(found(Workspace::team("T2")).await, None);
}

#[laravel::test(app = create_with_database)]
async fn handlers_get_the_token_stored_for_their_workspace(app: Application) {
    let slack = app.resolve::<Slack>().await;
    slack
        .tokens()
        .unwrap()
        .save(&installation("T1", "xoxb-from-db"))
        .await
        .unwrap();
    let http = fake_slack();

    let mention = envelope(
        "EvDb",
        "T1",
        json!({ "type": "app_mention", "user": "U1", "text": "hi", "ts": "1.1", "channel": "C1" }),
    );
    event(&app, &mention).await.assert_ok();

    assert_eq!(
        http.sent()[0].header("authorization"),
        Some("Bearer xoxb-from-db")
    );
}
