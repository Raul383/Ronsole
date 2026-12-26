use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Workspace {
    pub name: String,           // e.g., "projectA" "projectB" "homelab"
    pub paths: Vec<PathBuf>,
}

pub struct WorkspaceManager {
    workspaces: Vec<Workspace>,
    config_path: PathBuf,
}

impl WorkspaceManager {
    pub fn load<P: AsRef<Path>>(path: P) -> io::Result<Self> {
        let config_path = path.as_ref().to_path_buf();
        let mut workspaces = Vec::new();

        if config_path.exists() {
            let content = fs::read_to_string(&config_path)?;
            for line in content.lines() {
                let line = line.trim();
                 if line.is_empty() || line.starts_with('#') {
                    continue;
                 }
                 if let Some((name, raw_paths)) = line.split_once('=') {
                    let paths = raw_paths
                        .split(':')
                        .map(str::trim)
                        .filter(|p| !p.is_empty())
                        .map(PathBuf::from)
                        .collect();
                    workspaces.push(Workspace {
                        name: name.trim().to_string(),
                        paths,
                    });
                 }
            }
        }
        Ok(Self {
            workspaces,
            config_path,
        })
    }

    pub fn save(&self) -> io::Result<()> {
        if let Some(parent) = self.config_path.parent() {
            fs::create_dir_all(parent)?;
        }

        let mut out = String::new();
        for ws in &self.workspaces {
            let joined = ws
                .paths
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join(":");
            out.push_str(&format!("{}={}\n", ws.name, joined));
        }

        fs::write(&self.config_path, out)
    }

    pub fn add_path(&mut self, name: &str, path: PathBuf) -> io::Result<()> {
        if let Some(ws) = self.workspaces.iter_mut().find(|w| w.name == name) {
            if !ws.paths.contains(&path) {
                ws.paths.push(path) 
            }
        } else {
            self.workspaces.push(Workspace {
                name: name.to_string(),
                paths: vec![path],
            });
        }
        self.save()
    }

    pub fn remove(&mut self, name: &str) -> io::Result<bool> {
        let before = self.workspaces.len();
        self.workspaces.retain(|w| w.name != name);
        let removed = self.workspaces.len() < before;
        if removed {
            self.save()?;
        }
        Ok(removed)
    }

    pub fn list(&self) -> &[Workspace] {
        &self.workspaces
    }

    // Finds the workspace whose path most specifically matches `cwd`
    pub fn match_cwd(&self, cwd: &Path) -> Option<&str> {
        let mut best: Option<(&str, usize)> = None;

        for ws in &self.workspaces {
            for p in &ws.paths {
                if cwd.starts_with(p) {
                    let depth = p.components().count();
                    if best.map_or(true, |(_, best_depth)| depth > best_depth) {
                        best = Some((ws.name.as_str(), depth));
                    }
                }
            }
        }

        best.map(|(name, _)| name)
    }
}