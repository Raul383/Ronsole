pub mod core;
use crate::core::builtins::{handle_history, handle_ws};
use crate::core::executor::{execute_command_list, ExecOutcome};
use crate::core::history::HistoryStore;
use crate::core::lexer::tokenize;
use crate::core::parser::parse_command_list;
use crate::core::workspace::WorkspaceManager;
use rustyline::DefaultEditor;
use rustyline::error::ReadlineError;
use std::env;
use std::fs;
use std::path::PathBuf;



fn main() {
    unsafe {
        libc::signal(libc::SIGINT, libc::SIG_IGN);
    }

    let mut rl = DefaultEditor::new().expect("failed to initialize line editor");
    let history_path = env::var("HOME")
        .map(|h| format!("{h}/.ronsole_history"))
        .unwrap_or_else(|_| ".ronsole_history".to_string());
    let _ = rl.load_history(&history_path);

    let home = PathBuf::from(env::var("HOME").unwrap_or_else(|_| ".".to_string()));

    let db_path = home.join(".local/share/ronsole/history.db");
    if let Some(parent) = db_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let history = HistoryStore::open(&db_path)
        .expect("failed to open history database");

    let ws_path = home.join(".config/ronsole/workspaces");
    let mut workspaces = WorkspaceManager::load(&ws_path)
        .expect("failed to load workspaces");

    let mut active_workspace: Option<String> = None;

    let mut last_status = 0;
    'shell: loop {
        let readline = rl.readline("ronsole> ");
        let line = match readline {
            Ok(line) => {
                let trimmed = line.trim().to_string();
                if !trimmed.is_empty() {
                    let _ = rl.add_history_entry(trimmed.as_str());
                }
                trimmed
            }
            Err(ReadlineError::Interrupted) => {
                // Ctrl+C on an empty or partially typed prompt
                continue;
            }
            Err(ReadlineError::Eof) => {
                // Ctrl+D
                println!();
                break;
            }
            Err(e) => {
                eprintln!("read error: {e}");
                break;
            }
        };

        let line = line.trim();
        if line.is_empty() {
            continue;
        }

        let cwd = env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let cwd_str = cwd.to_string_lossy().to_string();

        // Resolve workspace: manual `ws use` wins, otherwise auto-match cwd
        let resolved_ws = active_workspace
            .as_deref()
            .or_else(|| workspaces.match_cwd(&cwd))
            .map(str::to_string);

        let parts: Vec<&str> = line.split_whitespace().collect();
        last_status = if parts.first() == Some(&"ws") {
            handle_ws(&parts[1..], &mut workspaces, &mut active_workspace)
        } else if parts.first() == Some(&"history") {
            handle_history(&parts[1..], &history, &cwd_str, resolved_ws.as_deref())
        } else {
            let tokens = match tokenize(line, last_status) {
                Ok(t) => t,
                Err(e) => {
                    eprintln!("{e}");
                    last_status = 2;
                    continue;
                }
            };

            if tokens.is_empty() {
                continue;
            }

            let chains = match parse_command_list(tokens) {
                Ok(chains) => chains,
                Err(e) => {
                    eprintln!("{e}");
                    last_status = 2;
                    continue;
                }
            };

            match execute_command_list(chains) {
                ExecOutcome::Exit => break 'shell,
                ExecOutcome::Status(code) => code,
            }
        };
    let _ = history.record(line, &cwd_str, resolved_ws.as_deref(), last_status);
    }
}
