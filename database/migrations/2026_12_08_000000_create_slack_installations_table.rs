use laravel::db::AnyTransaction;

/// One row per installation, keyed by its organization and workspace, with `""` for what's
/// missing. The installation itself, with its bot token, is encrypted with `APP_KEY`.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("slack_installations", |table| {
            table.id();
            table.string("enterprise_id").default("");
            table.string("team_id").default("");
            table.text("installation");
            table.timestamps();

            table.unique(["enterprise_id", "team_id"]);
        })
        .await
}
