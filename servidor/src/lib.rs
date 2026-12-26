// SPDX-License-Identifier: AGPL-3.0-or-later
//! The database of the application. The rules that can never fail are in the database itself, so
//! that a mistake in the application can't get around them.

use sqlx::migrate::{MigrateError, Migration, MigrationType, Migrator};
use sqlx::{PgConnection, SqlSafeStr};

/// Never change a migration that is already in `main`. Add another one.
const MIGRATIONS: [(i64, &str, &str); 1] =
    [(1, "tables", include_str!("../migrations/0001_tables.sql"))];

/// Creates or updates the tables. Connect with the account `open_fatura_owner`. The accounts come
/// from `setup.sql`.
pub async fn migrate(connection: &mut PgConnection) -> Result<(), MigrateError> {
    let migrations = MIGRATIONS.map(|(version, name, sql)| {
        let sql = sql.into_sql_str();
        Migration::new(version, name.into(), MigrationType::Simple, sql, false)
    });
    Migrator::with_migrations(migrations.into())
        .run(connection)
        .await
}
