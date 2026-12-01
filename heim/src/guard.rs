//! Write enforcement: every SQL statement a feature runs is checked against its `WRITES`.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use sea_orm::{
    ConnectionTrait, DatabaseTransaction, DbBackend, DbErr, EntityTrait, ExecResult, QueryResult,
    Statement,
};

/// What a write does to its table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    Create,
    Update,
    Delete,
}

impl Verb {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Update => "update",
            Self::Delete => "delete",
        }
    }
}

/// One declared write. The table comes from an entity type, so it always exists.
#[derive(Debug, Clone, Copy)]
pub struct Write {
    table: fn() -> &'static str,
    pub verb: Verb,
}

fn table_of<E: EntityTrait>() -> &'static str {
    E::default().table_name()
}

impl Write {
    pub const fn create<E: EntityTrait>() -> Self {
        Self {
            table: table_of::<E>,
            verb: Verb::Create,
        }
    }
    pub const fn update<E: EntityTrait>() -> Self {
        Self {
            table: table_of::<E>,
            verb: Verb::Update,
        }
    }
    pub const fn delete<E: EntityTrait>() -> Self {
        Self {
            table: table_of::<E>,
            verb: Verb::Delete,
        }
    }

    pub fn table(&self) -> &'static str {
        (self.table)()
    }

    /// `table:verb`, as inspection prints it.
    pub fn label(&self) -> String {
        format!("{}:{}", self.table(), self.verb.as_str())
    }
}

/// The write a statement makes: `Ok(None)` for reads and transaction control.
// ponytail: matches the ORM's single-table DML; raw CTE or multi-table SQL fails closed.
pub(crate) fn classify(sql: &str) -> Result<Option<(String, Verb)>, String> {
    let mut words = sql.split_whitespace();
    let keyword = words.next().unwrap_or("").to_ascii_uppercase();
    let (verb, table) = match keyword.as_str() {
        "SELECT" | "SAVEPOINT" | "RELEASE" | "ROLLBACK" | "BEGIN" => return Ok(None),
        "INSERT" if words.next().is_some_and(|w| w.eq_ignore_ascii_case("INTO")) => {
            (Verb::Create, words.next())
        }
        "UPDATE" => (Verb::Update, words.next()),
        "DELETE" if words.next().is_some_and(|w| w.eq_ignore_ascii_case("FROM")) => {
            (Verb::Delete, words.next())
        }
        _ => (Verb::Create, None),
    };
    let table = table
        .map(|t| {
            t.split('(')
                .next()
                .unwrap_or(t)
                .trim_matches(['"', '`', '[', ']'])
        })
        .filter(|t| !t.is_empty());
    match table {
        Some(table) => Ok(Some((table.to_owned(), verb))),
        None => Err(format!(
            "Cannot verify SQL statement starting with {keyword}."
        )),
    }
}

/// The transaction a feature sees. Reads always pass; writes pass only while `execute` runs
/// and only when declared.
pub struct Db<'a> {
    tx: &'a DatabaseTransaction,
    writes: &'static [Write],
    executing: AtomicBool,
    /// The first refused statement. Kept here so code that swallows the error still fails.
    violation: OnceLock<String>,
}

impl<'a> Db<'a> {
    pub(crate) fn new(tx: &'a DatabaseTransaction, writes: &'static [Write]) -> Self {
        Self {
            tx,
            writes,
            executing: AtomicBool::new(false),
            violation: OnceLock::new(),
        }
    }

    pub(crate) fn set_executing(&self, executing: bool) {
        self.executing.store(executing, Ordering::SeqCst);
    }

    pub(crate) fn violation(&self) -> Option<&String> {
        self.violation.get()
    }

    fn check(&self, sql: &str) -> Result<(), DbErr> {
        let refused = match classify(sql) {
            Ok(None) => return Ok(()),
            Err(message) => message,
            Ok(Some((table, verb))) => {
                let label = format!("{table}:{}", verb.as_str());
                if !self.executing.load(Ordering::SeqCst) {
                    format!("Write outside execute: {label}")
                } else if !self
                    .writes
                    .iter()
                    .any(|w| w.verb == verb && w.table() == table)
                {
                    format!("Undeclared write: {label}")
                } else {
                    return Ok(());
                }
            }
        };
        let _ = self.violation.set(refused.clone());
        Err(DbErr::Custom(refused))
    }
}

#[async_trait::async_trait]
impl ConnectionTrait for Db<'_> {
    fn get_database_backend(&self) -> DbBackend {
        self.tx.get_database_backend()
    }

    async fn execute_raw(&self, stmt: Statement) -> Result<ExecResult, DbErr> {
        self.check(&stmt.sql)?;
        self.tx.execute_raw(stmt).await
    }

    async fn execute_unprepared(&self, sql: &str) -> Result<ExecResult, DbErr> {
        self.check(sql)?;
        self.tx.execute_unprepared(sql).await
    }

    async fn query_one_raw(&self, stmt: Statement) -> Result<Option<QueryResult>, DbErr> {
        self.check(&stmt.sql)?;
        self.tx.query_one_raw(stmt).await
    }

    async fn query_all_raw(&self, stmt: Statement) -> Result<Vec<QueryResult>, DbErr> {
        self.check(&stmt.sql)?;
        self.tx.query_all_raw(stmt).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_orm_statements() {
        assert_eq!(classify(r#"SELECT "todos"."id" FROM "todos""#), Ok(None));
        assert_eq!(
            classify(r#"INSERT INTO "todos" ("title") VALUES ($1) RETURNING "id""#),
            Ok(Some(("todos".into(), Verb::Create)))
        );
        assert_eq!(
            classify(r#"UPDATE "todos" SET "done" = $1"#),
            Ok(Some(("todos".into(), Verb::Update)))
        );
        assert_eq!(
            classify("delete from todos where id = 1"),
            Ok(Some(("todos".into(), Verb::Delete)))
        );
        assert_eq!(
            classify(r#"INSERT INTO "todos"("title")"#),
            Ok(Some(("todos".into(), Verb::Create)))
        );
    }

    #[test]
    fn unknown_statements_fail_closed() {
        assert!(classify("WITH x AS (DELETE FROM todos) SELECT 1").is_err());
        assert!(classify("DROP TABLE todos").is_err());
        assert!(classify("").is_err());
    }
}
