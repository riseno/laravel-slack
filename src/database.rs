use async_trait::async_trait;
use laravel::db;

use crate::{Installation, TokenStore, Workspace};

laravel::db::migrations!(pub(crate) fn migrations = "database/migrations");

/// A [`TokenStore`] in the `slack_installations` table, with each installation encrypted with
/// `APP_KEY`, on the default database connection.
///
/// The `database` feature's migration creates the table, and `migrate` runs it with the
/// application's.
#[derive(Debug, Clone, Copy, Default)]
pub struct DatabaseTokenStore;

#[async_trait]
impl TokenStore for DatabaseTokenStore {
    async fn save(&self, installation: &Installation) -> laravel::Result<()> {
        let (enterprise, team) = installation.workspace.key();
        let encrypted = laravel::crypt::encrypt(installation)?;
        let now = laravel::now().timestamp();

        db::transaction(async |tx| {
            db::query!(tx, "DELETE FROM slack_installations WHERE enterprise_id = {enterprise} AND team_id = {team}")
                .delete()
                .await?;
            db::query!(
                tx,
                "INSERT INTO slack_installations (enterprise_id, team_id, installation, created_at, updated_at) \
                 VALUES ({enterprise}, {team}, {encrypted}, {now}, {now})"
            )
            .insert()
            .await?;
            Ok(())
        })
        .await
    }

    async fn find(&self, workspace: &Workspace) -> laravel::Result<Option<Installation>> {
        let (enterprise, team) = workspace.key();
        let row = db::query!(
            "SELECT installation FROM slack_installations WHERE enterprise_id = {enterprise} AND team_id = {team}"
        )
        .scalar::<String>()
        .await?;

        row.map(|encrypted| laravel::crypt::decrypt(&encrypted))
            .transpose()
    }

    async fn delete(&self, workspace: &Workspace) -> laravel::Result<()> {
        let (enterprise, team) = workspace.key();
        db::query!("DELETE FROM slack_installations WHERE enterprise_id = {enterprise} AND team_id = {team}")
            .delete()
            .await?;
        Ok(())
    }
}
