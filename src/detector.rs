//! Detector module — resolves a ToolDef from config into actual file paths on disk.
//!
//! This is the bridge between "what the config says" and "what files exist locally".
//! It handles three cases:
//! 1. Config path is a single file → return it directly
//! 2. Include globs specified → use them to filter files
//! 3. No include globs → auto-detect by known extensions/filenames

use crate::config::ToolDef;
use anyhow::Result;
use std::path::{Path, PathBuf};

/// The resolved result for a tool: its config root and the specific files to sync.
#[derive(Debug, Clone)]
pub struct ResolvedTool {
    pub name: String,
    /// The config directory (or parent of a single-file config like ~/.gitconfig).
    pub config_path: PathBuf,
    /// The concrete files to sync, filtered by include/exclude rules.
    pub files: Vec<PathBuf>,
}

/// Resolve a tool definition to actual files on disk.
///
/// Steps:
/// 1. Call `ToolDef::resolve_dir()` to get the platform-specific path.
/// 2. Verify the path exists.
/// 3. Collect matching files using include/exclude rules.
pub fn resolve_tool(name: &str, def: &ToolDef) -> Result<ResolvedTool> {
    let config_path = def
        .resolve_dir()
        .ok_or_else(|| anyhow::anyhow!("No config path defined for '{}' on this platform", name))?;

    if !config_path.exists() {
        anyhow::bail!(
            "Config path for '{}' not found: {}",
            name,
            config_path.display()
        );
    }

    let files = collect_files(&config_path, &def.include, &def.exclude)?;

    Ok(ResolvedTool {
        name: name.to_string(),
        config_path,
        files,
    })
}

/// Collect config files from a directory, applying include/exclude glob patterns.
///
/// Three modes:
/// - If `config_path` is a file: return it as-is (e.g. ~/.gitconfig).
/// - If `include` patterns are given: use glob to match files in the directory.
/// - Otherwise: auto-detect by scanning for known config extensions and filenames.
fn collect_files(
    config_path: &Path,
    include: &[String],
    exclude: &[String],
) -> Result<Vec<PathBuf>> {
    if !config_path.exists() {
        return Ok(vec![]);
    }

    // Single-file configs (e.g. ~/.gitconfig, ~/.bashrc).
    if config_path.is_file() {
        return Ok(vec![config_path.to_path_buf()]);
    }

    // Explicit include patterns take priority.
    if !include.is_empty() {
        let mut files = Vec::new();
        for pattern in include {
            // Join the glob pattern with the config dir to get a full path pattern.
            let full_pattern = config_path.join(pattern).to_string_lossy().to_string();
            for path in glob::glob(&full_pattern)? {
                files.push(path?);
            }
        }
        return Ok(files);
    }

    // Auto-detect: scan directory for files matching known config extensions or names.
    let known_extensions = [
        "toml", "json", "yaml", "yml", "ini", "cfg", "conf", "lua", "vim",
        "css", "ts", "js", "md", "xml",
    ];
    let known_filenames = [
        "settings.json",
        "keybindings.json",
        "settings.jsonc",
        "CLAUDE.md",
        "config.toml",
        "config.lua",
        "init.lua",
        "init.vim",
        ".gitconfig",
        ".bashrc",
        ".zshrc",
        "starship.toml",
        "alacritty.toml",
        "alacritty.yml",
        "wezterm.lua",
        "tmux.conf",
        "languages.toml",
        "theme.toml",
    ];

    let mut files = Vec::new();
    for entry in read_dir_files(config_path)? {
        let file_name = entry
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let ext = entry
            .extension()
            .map(|e| e.to_string_lossy().to_string())
            .unwrap_or_default()
            .to_lowercase();

        // Match by extension OR by exact filename.
        let matched = known_extensions.contains(&ext.as_str())
            || known_filenames.contains(&file_name.as_str());

        if matched {
            // Check against exclude patterns before adding.
            let should_exclude = exclude.iter().any(|pattern| {
                let full = config_path.join(pattern).to_string_lossy().to_string();
                glob::Pattern::new(&full)
                    .map(|p| p.matches_path(&entry))
                    .unwrap_or(false)
            });
            if !should_exclude {
                files.push(entry);
            }
        }
    }

    Ok(files)
}

/// Read all file entries (non-recursive) from a directory.
fn read_dir_files(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            if entry.path().is_file() {
                files.push(entry.path());
            }
        }
    }
    Ok(files)
}
