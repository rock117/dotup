//! Sync engine — handles push/pull/status operations and Git interactions.
//!
//! The "store" is a local Git repository (at ~/.dotup/store by default) that mirrors
//! tool config files. Each tool gets its own subdirectory under the store.
//!
//! Push flow:  local config files → store directory → git commit
//! Pull flow:  git pull → store directory → local config files
//! Status:     compare local files vs store using content hashing

use crate::config::DotupConfig;
use crate::detector::{resolve_tool, ResolvedTool};
use anyhow::{bail, Context, Result};
use std::fs;
use std::path::Path;

/// Initialize the dotup store directory.
///
/// Two modes:
/// - With a remote URL: clone the remote repo as the store.
/// - Without: create a fresh local Git repo.
/// Also persists the remote URL to config if provided via CLI flag.
pub fn init(config: &DotupConfig, remote: Option<&str>) -> Result<()> {
    let store_dir = config.store_dir()?;

    if store_dir.exists() {
        bail!(
            "Store directory already exists at {}. Remove it or use a different path.",
            store_dir.display()
        );
    }

    let remote_url = remote.map(|r| r.to_string()).or(config.remote.clone());

    if let Some(url) = &remote_url {
        println!("Cloning remote repo: {}", url);
        git_clone(url, &store_dir, &config.branch)?;
    } else {
        fs::create_dir_all(&store_dir)
            .with_context(|| format!("Failed to create store dir: {}", store_dir.display()))?;
        git_init(&store_dir)?;
    }

    // Persist remote URL to config if passed via --remote flag.
    let mut config = config.clone();
    if remote.is_some() {
        config.remote = remote.map(|r| r.to_string());
        config.save()?;
    }

    println!("Initialized dotup store at {}", store_dir.display());
    Ok(())
}

/// Push: copy local config files into the store and auto-commit.
///
/// For each resolved tool:
/// 1. Create `<store>/<tool_name>/` directory.
/// 2. Copy each config file, preserving relative paths.
/// 3. `git add -A` + `git commit` with a descriptive message.
pub fn push(config: &DotupConfig, tool_names: &[String]) -> Result<()> {
    let store_dir = config.store_dir()?;
    ensure_store_exists(&store_dir)?;

    let tools = resolve_tools(config, tool_names)?;

    for tool in &tools {
        let tool_store_dir = store_dir.join(&tool.name);
        fs::create_dir_all(&tool_store_dir)?;

        for src_file in &tool.files {
            // Preserve relative path structure inside the store.
            // e.g. Code/User/settings.json → store/vscode/settings.json
            let relative = src_file
                .strip_prefix(&tool.config_path)
                .unwrap_or(src_file.file_name().unwrap_or_default().as_ref());
            let dest = tool_store_dir.join(relative);

            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)?;
            }

            fs::copy(src_file, &dest).with_context(|| {
                format!(
                    "Failed to copy {} -> {}",
                    src_file.display(),
                    dest.display()
                )
            })?;

            println!("  {} -> {}", src_file.display(), dest.display());
        }
        println!("Pushed '{}' ({} files)", tool.name, tool.files.len());
    }

    // Auto-commit all changes to the store repo.
    if !tools.is_empty() {
        git_add_all(&store_dir)?;
        let msg = if tool_names.is_empty() {
            format!("dotup push: {} tools", tools.len())
        } else {
            format!("dotup push: {}", tool_names.join(", "))
        };
        git_commit(&store_dir, &msg)?;
    }

    Ok(())
}

/// Pull: copy files from the store back to their local config locations.
///
/// If a remote is configured, runs `git pull` first to get latest changes.
/// Then copies each tool's stored files to the resolved local config path.
pub fn pull(config: &DotupConfig, tool_names: &[String]) -> Result<()> {
    let store_dir = config.store_dir()?;
    ensure_store_exists(&store_dir)?;

    // Fetch latest from remote before copying.
    if config.remote.is_some() {
        git_pull(&store_dir, &config.branch)?;
    }

    let tools = resolve_tools(config, tool_names)?;

    for tool in &tools {
        let tool_store_dir = store_dir.join(&tool.name);
        if !tool_store_dir.exists() {
            println!("No stored config for '{}', skipping.", tool.name);
            continue;
        }

        let mut count = 0u32;
        // Copy all files from store/<tool>/ → local config path.
        copy_dir_recursive(&tool_store_dir, &tool.config_path, &mut count)?;

        println!(
            "Pulled '{}' -> {} ({} files)",
            tool.name,
            tool.config_path.display(),
            count
        );
    }

    Ok(())
}

/// Status: compare local config files against the store.
///
/// For each file:
/// - `+` prefix: exists locally but not in store (new)
/// - `~` prefix: content differs between local and store (modified)
/// - `-` prefix: exists in store but not locally (removed)
/// Uses a simple hash comparison (DefaultHasher) for speed.
pub fn status(config: &DotupConfig, tool_names: &[String]) -> Result<()> {
    let store_dir = config.store_dir()?;
    ensure_store_exists(&store_dir)?;

    let tools = resolve_tools(config, tool_names)?;

    for tool in &tools {
        let tool_store_dir = store_dir.join(&tool.name);
        if !tool_store_dir.exists() {
            println!("[{}] Not yet pushed", tool.name);
            continue;
        }

        let mut changed = false;
        for src_file in &tool.files {
            let relative = src_file
                .strip_prefix(&tool.config_path)
                .unwrap_or(src_file.file_name().unwrap_or_default().as_ref());
            let stored = tool_store_dir.join(relative);

            if !stored.exists() {
                println!("[{}] + {} (new, not in store)", tool.name, relative.display());
                changed = true;
            } else {
                // Compare by content hash rather than mtime for reliability.
                let local_hash = file_hash(src_file);
                let store_hash = file_hash(&stored);
                if local_hash != store_hash {
                    println!("[{}] ~ {} (modified)", tool.name, relative.display());
                    changed = true;
                }
            }
        }

        // Detect files that exist in store but are missing locally.
        collect_store_only_files(&tool_store_dir, &tool_store_dir, tool, &mut changed)?;

        if !changed {
            println!("[{}] Up to date", tool.name);
        }
    }

    Ok(())
}

/// Push the store to the remote Git repository.
pub fn git_push_remote(dir: &Path) -> Result<()> {
    run_git(dir, &["push", "origin", "HEAD"])
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

/// Walk the store directory tree to find files that have no local counterpart.
/// Used by `status` to detect removed files (present in store, missing locally).
fn collect_store_only_files(
    base: &Path,
    current: &Path,
    tool: &ResolvedTool,
    changed: &mut bool,
) -> Result<()> {
    for entry in fs::read_dir(current)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_store_only_files(base, &path, tool, changed)?;
        } else {
            let relative = path.strip_prefix(base)?;
            let local_path = tool.config_path.join(relative);
            if !local_path.exists() {
                println!(
                    "[{}] - {} (in store, missing locally)",
                    tool.name,
                    relative.display()
                );
                *changed = true;
            }
        }
    }
    Ok(())
}

/// Hash file contents using DefaultHasher. Returns 0 for unreadable files.
fn file_hash(path: &Path) -> u64 {
    fs::read(path)
        .map(|data| {
            use std::collections::hash_map::DefaultHasher;
            use std::hash::{Hash, Hasher};
            let mut hasher = DefaultHasher::new();
            data.hash(&mut hasher);
            hasher.finish()
        })
        .unwrap_or(0)
}

/// Resolve which tools to operate on.
///
/// - If `tool_names` is empty: resolve all tools defined in config.
/// - Otherwise: resolve only the named tools (error if a name is missing from config).
fn resolve_tools(config: &DotupConfig, tool_names: &[String]) -> Result<Vec<ResolvedTool>> {
    let mut tools = Vec::new();

    let names: Vec<&String> = if tool_names.is_empty() {
        config.tools.keys().collect()
    } else {
        tool_names.iter().collect()
    };

    for name in names {
        let def = config.tools.get(name.as_str()).ok_or_else(|| {
            anyhow::anyhow!(
                "Tool '{}' not found in config. Add it with: dotup add {}",
                name,
                name
            )
        })?;
        match resolve_tool(name, def) {
            Ok(resolved) => tools.push(resolved),
            Err(e) => println!("Warning: skipping '{}': {}", name, e),
        }
    }

    Ok(tools)
}

fn ensure_store_exists(store_dir: &Path) -> Result<()> {
    if !store_dir.exists() {
        bail!(
            "Store directory not found at {}. Run 'dotup init' first.",
            store_dir.display()
        );
    }
    Ok(())
}

/// Recursively copy all files from `src_dir` to `dest_dir`.
/// Tracks the count of copied files in `count`.
fn copy_dir_recursive(src_dir: &Path, dest_dir: &Path, count: &mut u32) -> Result<()> {
    for entry in fs::read_dir(src_dir)? {
        let entry = entry?;
        let src_path = entry.path();
        let file_name = entry.file_name();
        let dest_path = dest_dir.join(&file_name);

        if src_path.is_dir() {
            fs::create_dir_all(&dest_path)?;
            copy_dir_recursive(&src_path, &dest_path, count)?;
        } else {
            if let Some(parent) = dest_path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(&src_path, &dest_path).with_context(|| {
                format!(
                    "Failed to copy {} -> {}",
                    src_path.display(),
                    dest_path.display()
                )
            })?;
            println!("  {} -> {}", src_path.display(), dest_path.display());
            *count += 1;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Git operations — thin wrappers around the `git` CLI.
// ---------------------------------------------------------------------------

/// Initialize a new Git repo with a placeholder README.
fn git_init(dir: &Path) -> Result<()> {
    run_git(dir, &["init"])?;
    let readme = dir.join("README.md");
    fs::write(&readme, "# dotup config store\n")?;
    run_git(dir, &["add", "README.md"])?;
    run_git(dir, &["commit", "-m", "Initial dotup store"])?;
    Ok(())
}

/// Clone a remote repo into the store directory.
fn git_clone(url: &str, dir: &Path, branch: &str) -> Result<()> {
    run_git(
        dir.parent().unwrap_or(dir),
        &["clone", "-b", branch, url, &dir.to_string_lossy()],
    )
}

fn git_pull(dir: &Path, branch: &str) -> Result<()> {
    run_git(dir, &["pull", "origin", branch])
}

fn git_add_all(dir: &Path) -> Result<()> {
    run_git(dir, &["add", "-A"])
}

/// Commit staged changes. Skips if there's nothing staged.
fn git_commit(dir: &Path, message: &str) -> Result<()> {
    // `git diff --cached --quiet` exits 0 when nothing is staged.
    let output = std::process::Command::new("git")
        .args(["diff", "--cached", "--quiet"])
        .current_dir(dir)
        .output()?;

    if output.status.success() {
        println!("No changes to commit.");
        return Ok(());
    }

    run_git(dir, &["commit", "-m", message])
}

/// Execute a git command in the given working directory.
fn run_git(dir: &Path, args: &[&str]) -> Result<()> {
    let output = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .with_context(|| format!("Failed to run git {}", args.join(" ")))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("git {} failed: {}", args.join(" "), stderr.trim());
    }
    Ok(())
}
