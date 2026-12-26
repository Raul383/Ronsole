use std::env;
use std::fs;
use std::path::PathBuf;

use crate::core::workspace::WorkspaceManager;

pub fn handle_ws(
    args: &[&str],
    workspaces: &mut WorkspaceManager,
    active_workspace: &mut Option<String>,
) -> i32 {
    match args {
        ["list"] | [] => {
            if workspaces.list().is_empty() {
                println!("No workspaces configured. Try: ws add <name> [path]");
            } else {
                for ws in workspaces.list() {
                    let marker = if active_workspace.as_deref() == Some(ws.name.as_str()) {
                        "*"
                    } else {
                        " "
                    };
                    let paths = ws
                        .paths
                        .iter()
                        .map(|p| p.to_string_lossy().into_owned())
                        .collect::<Vec<_>>()
                        .join(", ");
                    println!("[{}] {} -> {}", marker, ws.name, paths);
                }
            }
            0
        }
        ["add", name] => {
            let cwd = match env::current_dir() {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("ws: cannot read cwd: {}", e);
                    return 1;
                }
            };
            match workspaces.add_path(name, cwd.clone()) {
                Ok(_) => {
                    println!("Added '{}' to workspace '{}'", cwd.display(), name);
                    0
                }
                Err(e) => {
                    eprintln!("ws: failed to save: {}", e);
                    1
                }
            }
        }
        ["add", name, path] => {
            let p = PathBuf::from(path);
            let abs = fs::canonicalize(&p).unwrap_or(p);
            match workspaces.add_path(name, abs.clone()) {
                Ok(_) => {
                    println!("Added '{}' to workspace '{}'", abs.display(), name);
                    0
                }
                Err(e) => {
                    eprintln!("ws: failed to save: {}", e);
                    1
                }
            }
        }
        ["use", name] => {
            if workspaces.list().iter().any(|w| w.name == *name) {
                *active_workspace = Some ((*name).to_string());
                println!("Active workspace set to '{}'", name);
                0
            } else {
                eprintln!("ws: workspace '{}' not found", name);
                1
            }
        }
        ["clear"] => {
            *active_workspace = None;
            println!("Cleared active workspace override (back to auto-match)");
            0
        }
        ["rm", name] => match workspaces.remove(name) {
            Ok(true) => {
                if active_workspace.as_deref() == Some(*name) {
                    *active_workspace = None;
                }
                println!("Removed workspace '{}'", name);
                0
            }
            Ok(false) => {
                eprintln!("ws: workspace '{}' not found", name);
                1
            }
            Err(e) => {
                eprintln!("ws: failed to save: {}", e);
                1
            }
        },
        _ => {
            eprintln!("Usage: ws [list | add <name> [path] | use <name> | clear | rm <name>]");
            1
        }
    }
}