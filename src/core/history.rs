use rusqlite::{Connection, Result, params};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub struct HistoryEntry {
    pub id: i64,
    pub timestamp: i64,     // Unix epoch seconds (for time x -> time y filtering)
    pub command: String,
    pub cwd: String,        // Enables "folder command history" filtering
    pub workspace: Option<String>, // Resolved workspaced name, if any
    pub exit_code: i32,
}

pub enum HistoryScope<'a> {
    General,
    Workspace(&'a str),
}

pub struct HistoryStore {
    conn: Connection,
}

impl HistoryStore {
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self> {
        let conn = Connection::open(path)?;
        
        // WAL mode keeps reads/writes safe and fast across multiple tabs
        conn.pragma_update(None, "journal_mode", "WAL")?;

        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS history (
                id          INTEGER PRIMARY KEY AUTOINCREMENT,
                timestamp   INTEGER NOT NULL,
                command      TEXT NOT NULL,
                cwd         TEXT NOT NULL,
                workspace   TEXT,
                exit_code   INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_history_timestamp ON history(timestamp);
            CREATE INDEX IF NOT EXISTS idx_history_workspace ON history(workspace);"
        )?;

        Ok(Self { conn})
    }

    pub fn record(
        &self,
        command: &str,
        cwd: &str,
        workspace: Option<&str>,
        exit_code: i32,
    ) -> Result<()> {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        self.conn.execute(
            "INSERT INTO history (timestamp, command, cwd, workspace, exit_code)
            VALUES (?1, ?2, ?3, ?4, ?5)",
            params![timestamp, command, cwd, workspace, exit_code],
        )?;
        Ok(())
    }

    pub fn query(
        &self,
        scope: HistoryScope,
        from_ts: Option<i64>,
        to_ts: Option<i64>,
        limit: usize,
    ) -> Result<Vec<HistoryEntry>> {
        let from = from_ts.unwrap_or(0);
        let to = to_ts.unwrap_or(i64::MAX);

        let mut entries = Vec::new();

        match scope {
            HistoryScope::General => {
                let mut stmt = self.conn.prepare(
                    "SELECT id, timestamp, command, cwd, workspace, exit_code
                    FROM history
                    WHERE timestamp BETWEEN ?1 AND ?2
                    ORDER BY timestamp DESC, id DESC
                    LIMIT ?3",
                )?;
                let rows = stmt.query_map(params![from, to, limit as i64], row_to_entry)?;
                for row in rows {
                    entries.push(row?);
                }
            }
            HistoryScope::Workspace(ws) => {
                let mut stmt = self.conn.prepare(
                    "SELECT id, timestamp, command, cwd, workspace, exit_code
                    FROM history
                    WHERE workspace = ?1 AND timestamp BETWEEN ?2 AND ?3
                    ORDER BY timestamp DESC
                    LIMIT ?4",
                )?;
                let rows = stmt.query_map(params![ws, from, to, limit as i64], row_to_entry)?;
                for row in rows {
                    entries.push(row?);
                }
            }
        }

        Ok(entries)
    }

    pub fn rename_workspace(&self, old_name: &str, new_name: &str) -> Result<usize> {
        self.conn.execute(
            "UPDATE history SET workspace = ?1 WHERE workspace = ?2",
            params![new_name, old_name],
        )
    }

    pub fn search(
        &self,
        scope: HistoryScope,
        cwd: Option<&str>,
        keyword: Option<&str>,
        limit: usize,
    ) -> Result<Vec<HistoryEntry>> {
        let mut sql = String::from(
            "SELECT id, timestamp, command, cwd, workspace, exit_code FROM history WHERE 1=1",
        );
        let mut bind_values: Vec<rusqlite::types::Value> = Vec::new();

        if let HistoryScope::Workspace(ws) = scope {
            sql.push_str(" AND workspace = ?");
            bind_values.push(ws.to_string().into());
        }
        if let Some(dir) = cwd {
            sql.push_str(" AND cwd = ?");
            bind_values.push(dir.to_string().into());
        }
        if let Some(kw) = keyword {
            sql.push_str(" AND command LIKE ?");
            bind_values.push(format!("%{kw}%").into());
        }

        sql.push_str(" ORDER BY timestamp DESC, id DESC LIMIT ?");
        bind_values.push((limit as i64).into());

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(bind_values), row_to_entry)?;
        rows.collect()
    }
}

fn row_to_entry(row: &rusqlite::Row) -> Result<HistoryEntry> {
    Ok(HistoryEntry {
        id: row.get(0)?,
        timestamp: row.get(1)?,
        command: row.get(2)?,
        cwd: row.get(3)?,
        workspace: row.get(4)?,
        exit_code: row.get(5)?,
    })
}