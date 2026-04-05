//! CLI module — defines the command-line interface using clap and dispatches to sync/detector.
//!
//! Commands:
//!   init      — Bootstrap config + store (optionally clone from remote)
//!   push      — Copy local configs → store (auto-commit)
//!   pull      — Copy store → local configs (auto-pull from remote)
//!   status    — Show diff between local and store
//!   add       — Add a new tool definition to config
//!   remove    — Remove a tool definition from config
//!   list      — Show all tracked tools and their resolved file paths
//!   config    — Display or locate the config file
//!   upload    — Push store to remote Git repository

use crate::config::{DotupConfig, ToolDef};
use crate::detector;
use crate::sync;
use anyhow::Result;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "dotup")]
#[command(about = "Sync tool configurations to/from the cloud")]
#[command(version)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand)]
pub enum Commands {
    /// Initialize dotup (create config and store directory).
    Init {
        /// Remote Git repository URL (e.g. https://github.com/user/dotfiles.git).
        #[arg(short, long)]
        remote: Option<String>,
    },
    /// Push local configs to the store.
    Push {
        /// Tool names to push (default: all in config).
        tools: Vec<String>,
    },
    /// Pull configs from the store to local.
    Pull {
        /// Tool names to pull (default: all in config).
        tools: Vec<String>,
    },
    /// Show sync status for tracked tools.
    Status {
        /// Tool names to check (default: all in config).
        tools: Vec<String>,
    },
    /// Add a tool to track.
    Add {
        /// Tool name.
        name: String,
        /// Config directory/file path (same on all platforms).
        #[arg(short, long)]
        dir: Option<String>,
        /// Windows-specific path.
        #[arg(long)]
        windows: Option<String>,
        /// Linux-specific path.
        #[arg(long)]
        linux: Option<String>,
        /// macOS-specific path.
        #[arg(long)]
        macos: Option<String>,
        /// Glob include patterns (relative to config dir).
        #[arg(short, long)]
        include: Vec<String>,
        /// Glob exclude patterns.
        #[arg(short = 'x', long)]
        exclude: Vec<String>,
    },
    /// Remove a tool from tracking.
    Remove {
        /// Tool name to remove.
        name: String,
    },
    /// List tracked tools and their resolved paths.
    List,
    /// Show or locate the config file.
    Config {
        /// Print config file path only.
        #[arg(long)]
        path: bool,
    },
    /// Push store to remote Git repository.
    Upload,
}

/// Dispatch a CLI command to the appropriate handler.
pub fn run(cmd: Commands) -> Result<()> {
    match cmd {
        Commands::Init { remote } => {
            let config = load_or_create_config()?;
            sync::init(&config, remote.as_deref())?;
        }
        Commands::Push { tools } => {
            let config = DotupConfig::load()?;
            sync::push(&config, &tools)?;
        }
        Commands::Pull { tools } => {
            let config = DotupConfig::load()?;
            sync::pull(&config, &tools)?;
        }
        Commands::Status { tools } => {
            let config = DotupConfig::load()?;
            sync::status(&config, &tools)?;
        }
        Commands::Add {
            name,
            dir,
            windows,
            linux,
            macos,
            include,
            exclude,
        } => {
            cmd_add(&name, dir, windows, linux, macos, include, exclude)?;
        }
        Commands::Remove { name } => {
            cmd_remove(&name)?;
        }
        Commands::List => {
            cmd_list()?;
        }
        Commands::Config { path: show_path } => {
            let config_path = DotupConfig::config_path()?;
            if show_path {
                println!("{}", config_path.display());
            } else if let Ok(content) = std::fs::read_to_string(&config_path) {
                println!("{}", content);
            } else {
                println!("Config file not found at {}", config_path.display());
                println!("Run 'dotup init' to create one.");
            }
        }
        Commands::Upload => {
            let config = DotupConfig::load()?;
            if config.remote.is_none() {
                anyhow::bail!(
                    "No remote configured. Set 'remote' in config or run 'dotup init --remote <URL>'."
                );
            }
            sync::git_push_remote(&config.store_dir()?)?;
        }
    }
    Ok(())
}

/// Load existing config or create the default one on first run.
fn load_or_create_config() -> Result<DotupConfig> {
    let config_path = DotupConfig::config_path()?;
    if config_path.exists() {
        DotupConfig::load()
    } else {
        let config = DotupConfig::default_config();
        config.save()?;
        println!("Created default config at {}", config_path.display());
        Ok(config)
    }
}

/// Add a new tool definition to the config file.
///
/// Validates the definition by attempting to resolve it immediately.
/// Even if resolution fails (tool not installed), the definition is saved
/// so it will work once the tool is installed.
fn cmd_add(
    name: &str,
    dir: Option<String>,
    windows: Option<String>,
    linux: Option<String>,
    macos: Option<String>,
    include: Vec<String>,
    exclude: Vec<String>,
) -> Result<()> {
    let mut config = load_or_create_config()?;

    if config.tools.contains_key(name) {
        anyhow::bail!(
            "Tool '{}' is already in config. Remove it first to reconfigure.",
            name
        );
    }

    let def = ToolDef {
        dir,
        windows,
        linux,
        macos,
        include,
        exclude,
    };

    // Validate by resolving — show the user what was found.
    match detector::resolve_tool(name, &def) {
        Ok(resolved) => {
            println!("Resolved {} file(s) for '{}':", resolved.files.len(), name);
            for f in &resolved.files {
                println!("  {}", f.display());
            }
        }
        Err(e) => {
            println!("Warning: could not resolve '{}': {}", name, e);
            if def.dir.is_none()
                && def.windows.is_none()
                && def.linux.is_none()
                && def.macos.is_none()
            {
                println!("Hint: use --dir <path> or --windows/--linux/--macos to specify config path.");
            }
        }
    }

    config.tools.insert(name.to_string(), def);
    config.save()?;
    println!("Added '{}' to config.", name);
    Ok(())
}

/// Remove a tool definition from the config file.
fn cmd_remove(name: &str) -> Result<()> {
    let mut config = DotupConfig::load()?;
    if config.tools.remove(name).is_none() {
        anyhow::bail!("Tool '{}' not found in config.", name);
    }
    config.save()?;
    println!("Removed '{}' from config.", name);
    Ok(())
}

/// List all tools in config with their resolved file paths.
fn cmd_list() -> Result<()> {
    let config = DotupConfig::load()?;
    if config.tools.is_empty() {
        println!("No tools in config. Use 'dotup add <name>' to add one.");
        return Ok(());
    }

    println!("Tracked tools:");
    for (name, def) in &config.tools {
        match detector::resolve_tool(name, def) {
            Ok(resolved) => {
                println!("  {} ({} files)", resolved.name, resolved.files.len());
                for f in &resolved.files {
                    let relative = f
                        .strip_prefix(&resolved.config_path)
                        .unwrap_or(f.as_path());
                    println!("    {}", relative.display());
                }
            }
            Err(e) => {
                println!("  {} [not found: {}]", name, e);
            }
        }
    }

    if let Some(ref remote) = config.remote {
        println!("\nRemote: {} ({})", remote, config.branch);
    } else {
        println!("\nRemote: not configured");
    }

    let store_dir = config.store_dir()?;
    println!("Store: {}", store_dir.display());
    Ok(())
}
