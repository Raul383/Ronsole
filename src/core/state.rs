use crate::core::builtins::{handle_history, handle_ws};
use crate::core::executor::{execute_command_list, ExecOutcome};
use crate::core::history::HistoryStore;
use crate::core::lexer::tokenize;
use crate::core::parser::parse_command_list;
use crate::core::workspace::WorkspaceManager;
use std::fs;
use std::path::{Path, PathBuf};

pub struct ShellState {
    pub history: HistoryStore,
    pub workspace: WorkspaceManager,
    pub active_workspace: Option<String>,
    pub last_status: i32,
}

impl ShellState {
    pub fn new(home: &Path) -> Self {
        let db_path = home.join(".local/share/ronsole/history.db");
        if let Some(parent) = db_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let history = HistoryStore::open(&db_path)
            .expect("failed to open history database");

        let ws_path = home.join("config/ronsole/workspaces");
        let workspaces = WorkspaceManager::load(&ws_path)
            .expect("failed to load workspaces");

        self {
            history,
            workspaces,
            active_workspace: None,
            last_status: 0,
        }
    }

    pub fn resolve_workspace(&self, cwd: &Path) -> Option<String> {
        self.active_workspace
            .as_deref()
            .or_else(|| self.workspaces.match_cwd(cwd))
            .map(str::to_string)
    }

    pub fn run_line(&mut self, line: &str) -> ExecOutcome {
        let line = line.trim();
        if line.is_empty() {
            return ExecOutcome::Status(self.last_status);
        }

        let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let cwd_str = cwd.to_string_lossy().to_string();
        let resolved_ws = self.resolve_workspace(&cwd);

        let parts: Vec<&str> = line.split_whitespace().collect();
        let status = if parts.first() == Some(&"ws") {
            handle_ws(&parts[1..], &mut self.workspaces, &mut self.active_workspace)
        } else {
            let tokens = match tokenize(line, self.last_status) {
                Ok(t) => t,
                Err(e) => {
                    eprintln!("{e}");
                    self.last_status = 2;
                    return ExecOutcome::Status(2);
                }
            };

            if tokens.is_empty() {
                return ExecOutcome::Status(self.last_status);
            }

            let chains = match parse_command_list(tokens) {
                Ok(chains) => chains,
                Err(e) => {
                    eprintln!("{e}");
                    self.last_status = 2;
                    return ExecOutcome::Status(2);
                }
            };

            match execute_command_list(chains) {
                ExecOutcome::Exit => return ExecOutcome::Exit,
                ExecOutcome::Status(code) => code,
            }
        };

        self.last_status = status;
        let _ = self.history.record(line, &cwd_str, resolved_ws.as_deref(), status);
        ExecOutcome::Status(status)
    }
}
