//! Configuration module — defines the TOML config schema and loading/saving logic.
//!
//! The config file lives at `~/.dotup/config.toml` and contains:
//! - Global settings (remote URL, branch, store directory)
//! - A `[tools.*]` map defining each tool's config paths per platform

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Tool definition: describes how to locate a tool's config files on disk.
///
/// Supports two modes:
/// - `dir`: a single path that works on all platforms
/// - `windows` / `linux` / `macos`: per-platform paths (take priority over `dir`)
///
/// Once the config directory is resolved, `include`/`exclude` globs filter
/// which files inside it to track.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolDef {
    /// Path for all platforms (fallback when no OS-specific path is set).
    pub dir: Option<String>,
    /// Windows-specific config directory.
    pub windows: Option<String>,
    /// Linux-specific config directory.
    pub linux: Option<String>,
    /// macOS-specific config directory.
    pub macos: Option<String>,
    /// Glob patterns to include (relative to config dir). Empty = auto-detect known extensions.
    #[serde(default)]
    pub include: Vec<String>,
    /// Glob patterns to exclude.
    #[serde(default)]
    pub exclude: Vec<String>,
}

impl ToolDef {
    /// Resolve the config directory for the current platform.
    ///
    /// Priority: OS-specific field (`windows`/`linux`/`macos`) > `dir` > None.
    /// After selecting the raw string, expands `~` and `%ENV_VAR%` placeholders.
    pub fn resolve_dir(&self) -> Option<PathBuf> {
        let raw = if cfg!(target_os = "windows") {
            self.windows.as_deref()
        } else if cfg!(target_os = "macos") {
            self.macos.as_deref()
        } else {
            self.linux.as_deref()
        }
        .or(self.dir.as_deref())?;

        Some(expand_path(raw))
    }
}

/// Expand `~` and `%ENV_VAR%` placeholders in a path string.
fn expand_path(raw: &str) -> PathBuf {
    let s = if raw.starts_with("~/") || raw == "~" {
        // Replace ~ with the user's home directory.
        if let Some(home) = dirs::home_dir() {
            format!("{}{}", home.display(), &raw[1..])
        } else {
            raw.to_string()
        }
    } else if raw.starts_with('%') {
        expand_win_env(raw)
    } else {
        raw.to_string()
    };
    PathBuf::from(s)
}

/// Expand Windows-style environment variables like `%APPDATA%/foo`.
///
/// Iteratively finds `%VAR%` pairs and replaces them with the env value.
fn expand_win_env(raw: &str) -> String {
    let mut result = raw.to_string();
    while let Some(start) = result.find('%') {
        let rest = &result[start + 1..];
        if let Some(end) = rest.find('%') {
            let var_name = &rest[..end];
            if let Ok(val) = std::env::var(var_name) {
                result = format!("{}{}{}", &result[..start], val, &rest[end + 1..]);
            } else {
                break;
            }
        } else {
            break;
        }
    }
    result
}

/// Top-level dotup config, mapped 1:1 to `config.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DotupConfig {
    /// Remote Git repo URL for syncing across machines.
    pub remote: Option<String>,
    /// Branch name for the remote repo (default: "main").
    #[serde(default = "default_branch")]
    pub branch: String,
    /// Override for the local store directory (default: ~/.dotup/store).
    pub store_dir: Option<String>,
    /// Tool definitions keyed by name. BTreeMap for deterministic TOML output.
    #[serde(default)]
    pub tools: BTreeMap<String, ToolDef>,
}

fn default_branch() -> String {
    "main".into()
}

impl DotupConfig {
    /// Load config from the default path (`~/.dotup/config.toml`).
    pub fn load() -> Result<Self> {
        let config_path = Self::config_path()?;
        Self::load_from(&config_path)
    }

    /// Load config from an arbitrary path.
    pub fn load_from(path: &Path) -> Result<Self> {
        let content = fs::read_to_string(path)
            .with_context(|| format!("Failed to read config from {}", path.display()))?;
        let config: DotupConfig =
            toml::from_str(&content).with_context(|| "Failed to parse config.toml")?;
        Ok(config)
    }

    /// Save config to the default path, creating parent dirs as needed.
    pub fn save(&self) -> Result<()> {
        let config_path = Self::config_path()?;
        Self::save_to(self, &config_path)
    }

    /// Save config to an arbitrary path.
    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let content = toml::to_string_pretty(self)?;
        fs::write(path, content)
            .with_context(|| format!("Failed to write config to {}", path.display()))?;
        Ok(())
    }

    /// Default config file path: `~/.dotup/config.toml`.
    pub fn config_path() -> Result<PathBuf> {
        let home = dirs::home_dir().context("Cannot determine home directory")?;
        Ok(home.join(".dotup").join("config.toml"))
    }

    /// Resolve the store directory (local git repo for config files).
    /// Falls back to `~/.dotup/store` if not explicitly set.
    pub fn store_dir(&self) -> Result<PathBuf> {
        if let Some(ref dir) = self.store_dir {
            Ok(PathBuf::from(dir))
        } else {
            let home = dirs::home_dir().context("Cannot determine home directory")?;
            Ok(home.join(".dotup").join("store"))
        }
    }

    /// Generate a default config pre-populated with well-known tools.
    /// Called by `dotup init` to bootstrap the config file.
    pub fn default_config() -> Self {
        let mut tools = BTreeMap::new();

        tools.insert(
            "vscode".into(),
            ToolDef {
                dir: None,
                windows: Some("%APPDATA%/Code/User".into()),
                linux: Some("~/.config/Code/User".into()),
                macos: Some("~/Library/Application Support/Code/User".into()),
                include: vec!["*.json".into()],
                exclude: vec![],
            },
        );

        tools.insert(
            "claude-code".into(),
            ToolDef {
                dir: Some("~/.claude".into()),
                windows: None,
                linux: None,
                macos: None,
                include: vec!["settings.json".into(), "CLAUDE.md".into()],
                exclude: vec![],
            },
        );

        tools.insert(
            "yazi".into(),
            ToolDef {
                dir: None,
                windows: Some("%APPDATA%/yazi".into()),
                linux: Some("~/.config/yazi".into()),
                macos: Some("~/.config/yazi".into()),
                include: vec!["*.toml".into(), "*.xml".into()],
                exclude: vec![],
            },
        );

        tools.insert(
            "nvim".into(),
            ToolDef {
                dir: Some("~/.config/nvim".into()),
                windows: Some("%LOCALAPPDATA%/nvim".into()),
                linux: None,
                macos: None,
                include: vec!["*.lua".into(), "*.vim".into(), "*.toml".into()],
                exclude: vec![],
            },
        );

        tools.insert(
            "git".into(),
            ToolDef {
                dir: Some("~/.gitconfig".into()),
                windows: None,
                linux: None,
                macos: None,
                include: vec![],
                exclude: vec![],
            },
        );

        tools.insert(
            "bash".into(),
            ToolDef {
                dir: Some("~/.bashrc".into()),
                windows: None,
                linux: None,
                macos: None,
                include: vec![],
                exclude: vec![],
            },
        );

        tools.insert(
            "zsh".into(),
            ToolDef {
                dir: Some("~/.zshrc".into()),
                windows: None,
                linux: None,
                macos: None,
                include: vec![],
                exclude: vec![],
            },
        );

        tools.insert(
            "starship".into(),
            ToolDef {
                dir: Some("~/.config/starship.toml".into()),
                windows: None,
                linux: None,
                macos: None,
                include: vec![],
                exclude: vec![],
            },
        );

        tools.insert(
            "alacritty".into(),
            ToolDef {
                dir: Some("~/.config/alacritty".into()),
                windows: Some("%APPDATA%/alacritty".into()),
                linux: None,
                macos: None,
                include: vec!["*.toml".into(), "*.yml".into()],
                exclude: vec![],
            },
        );

        tools.insert(
            "wezterm".into(),
            ToolDef {
                dir: Some("~/.config/wezterm".into()),
                windows: Some("%USERPROFILE%/.config/wezterm".into()),
                linux: None,
                macos: None,
                include: vec!["*.lua".into()],
                exclude: vec![],
            },
        );

        tools.insert(
            "tmux".into(),
            ToolDef {
                dir: Some("~/.tmux.conf".into()),
                windows: None,
                linux: None,
                macos: None,
                include: vec![],
                exclude: vec![],
            },
        );

        tools.insert(
            "helix".into(),
            ToolDef {
                dir: Some("~/.config/helix".into()),
                windows: Some("%APPDATA%/helix".into()),
                linux: None,
                macos: None,
                include: vec!["*.toml".into()],
                exclude: vec![],
            },
        );

        tools.insert(
            "lazygit".into(),
            ToolDef {
                dir: Some("~/.config/lazygit".into()),
                windows: Some("%APPDATA%/lazygit".into()),
                linux: None,
                macos: None,
                include: vec!["*.yml".into(), "*.yaml".into()],
                exclude: vec![],
            },
        );

        DotupConfig {
            remote: None,
            branch: "main".into(),
            store_dir: None,
            tools,
        }
    }
}
