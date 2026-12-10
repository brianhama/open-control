//! Transactional persistence used by local Composer editing commands.
//! Protocol admission and runtime driver callbacks belong to Director.
use crate::{ControllerStore, Error, ProjectSetting, Result};
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use std::collections::BTreeSet;

impl ControllerStore {
    /// Create the project root explicitly, separately from empty database
    /// initialization. Reserve identity 1 and seed the shared item allocator
    /// in the same transaction. Existing projects are never replaced.
    pub fn create_project_root(&mut self, name: &str, settings: &[ProjectSetting]) -> Result<i64> {
        validate_settings(settings)?;
        if name.is_empty() || name.len() > 64 * 1024 || name.contains('\0') {
            return Err(Error::Invalid("invalid project name".into()));
        }
        if settings
            .iter()
            .any(|setting| setting.name == "current_item_id")
        {
            return Err(Error::Invalid(
                "item allocator is managed by the project".into(),
            ));
        }
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        crate::store::verify_version(&transaction)?;
        let occupied: bool = transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM items WHERE type=1 OR id=1)",
            [],
            |row| row.get(0),
        )?;
        if occupied {
            return Err(Error::Invalid(
                "project root already exists or its identity is occupied".into(),
            ));
        }
        // The allocator is shared with user variables. Preserve a valid higher
        // watermark and account for existing imported identities.
        let current: Option<String> = transaction
            .query_row(
                "SELECT value FROM project_settings WHERE name='current_item_id'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        let current = current
            .map(|value| {
                value
                    .parse::<u32>()
                    .map_err(|_| Error::Invalid("invalid current_item_id".into()))
            })
            .transpose()?
            .unwrap_or(200);
        let maximum: i64 = transaction.query_row(
            "SELECT max(200,coalesce((SELECT max(id) FROM items WHERE id<100000),0),coalesce((SELECT max(variable_id) FROM variables WHERE item_id=100001),0))", [], |row| row.get(0))?;
        let maximum = u32::try_from(maximum)
            .map_err(|_| Error::Invalid("item identity exceeds uint32".into()))?;
        transaction.execute("INSERT INTO items(id,parent_id,name,type,position,driver_file,enabled,created_datetime) VALUES(1,0,?1,1,0,'',1,strftime('%Y-%m-%dT%H:%M:%SZ','now'))", [name])?;
        write_settings(&transaction, settings)?;
        write_settings(
            &transaction,
            &[ProjectSetting {
                name: "current_item_id".into(),
                value: Some(current.max(maximum).to_string()),
            }],
        )?;
        transaction.commit()?;
        Ok(1)
    }

    /// Read one setting without conflating duplicate identities or NULL values.
    pub fn project_setting(&self, name: &str) -> Result<Option<ProjectSetting>> {
        let mut query = self
            .connection
            .prepare("SELECT value FROM project_settings WHERE name=?1 LIMIT 2")?;
        let rows = query
            .query_map([name], |r| r.get::<_, Option<String>>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        if rows.len() > 1 {
            return Err(Error::Invalid("duplicate project-setting identity".into()));
        }
        Ok(rows.into_iter().next().map(|value| ProjectSetting {
            name: name.into(),
            value,
        }))
    }

    /// Preserve IDs, unknown rows, SQL types and triggers. A batch either commits
    /// completely or rolls back, including any trigger side effects.
    pub fn set_project_settings(&mut self, settings: &[ProjectSetting]) -> Result<()> {
        validate_settings(settings)?;
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        crate::store::verify_version(&transaction)?;
        write_settings(&transaction, settings)?;
        transaction.commit()?;
        Ok(())
    }

    /// Edit a generic hierarchy item's name and project-root settings atomically.
    /// Device/agent state must go through its runtime owner and is not SQL-only.
    pub fn edit_project_item(
        &mut self,
        id: i64,
        name: Option<&str>,
        settings: &[ProjectSetting],
    ) -> Result<()> {
        validate_settings(settings)?;
        if name.is_some_and(|name| name.len() > 64 * 1024 || name.contains('\0')) {
            return Err(Error::Invalid("invalid item name".into()));
        }
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        crate::store::verify_version(&transaction)?;
        let kind: Option<i64> = transaction
            .query_row("SELECT type FROM items WHERE id=?1", [id], |r| r.get(0))
            .optional()?;
        let Some(kind) = kind else {
            return Ok(());
        };
        if !(1..=4).contains(&kind) || (kind != 1 && !settings.is_empty()) {
            return Err(Error::Invalid(
                "item data requires its runtime owner".into(),
            ));
        }
        if let Some(name) = name.filter(|name| !name.is_empty()) {
            transaction.execute(
                "UPDATE items SET name=?1 WHERE id=?2 AND name<>?1",
                params![name, id],
            )?;
        }
        write_settings(&transaction, settings)?;
        transaction.commit()?;
        Ok(())
    }

    /// All edits are already committed with synchronous=FULL. Explicit save
    /// also checkpoints a WAL, and reports contention instead of acknowledging
    /// a checkpoint that could not finish.
    pub fn save_project(&self) -> Result<()> {
        let (busy, _, _): (i64, i64, i64) =
            self.connection
                .query_row("PRAGMA wal_checkpoint(FULL)", [], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })?;
        if busy != 0 {
            return Err(Error::Invalid("project checkpoint is busy".into()));
        }
        Ok(())
    }
}

fn validate_settings(settings: &[ProjectSetting]) -> Result<()> {
    if settings.len() > 128 {
        return Err(Error::Limit {
            kind: "setting batch",
            limit: 128,
        });
    }
    let mut names = BTreeSet::new();
    let mut bytes = 0usize;
    for setting in settings {
        if setting.name.is_empty()
            || setting.name.len() > 128
            || setting.name.contains('\0')
            || !names.insert(&setting.name)
        {
            return Err(Error::Invalid("invalid or duplicate setting name".into()));
        }
        bytes = bytes
            .saturating_add(setting.name.len())
            .saturating_add(setting.value.as_ref().map_or(0, String::len));
        if bytes > 2 << 20 {
            return Err(Error::Limit {
                kind: "setting bytes",
                limit: 2 << 20,
            });
        }
    }
    Ok(())
}

fn write_settings(connection: &rusqlite::Connection, settings: &[ProjectSetting]) -> Result<()> {
    for setting in settings {
        let count: i64 = connection.query_row(
            "SELECT count(*) FROM project_settings WHERE name=?1",
            [&setting.name],
            |r| r.get(0),
        )?;
        match count {
            0 => {
                connection.execute(
                    "INSERT INTO project_settings(name,value) VALUES(?1,?2)",
                    params![setting.name, setting.value],
                )?;
            }
            1 => {
                connection.execute(
                    "UPDATE project_settings SET value=?2 WHERE name=?1",
                    params![setting.name, setting.value],
                )?;
            }
            _ => return Err(Error::Invalid("duplicate project-setting identity".into())),
        }
    }
    Ok(())
}
