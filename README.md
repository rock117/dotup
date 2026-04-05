# dotup

A lightweight dotfile and tool configuration synchronizer written in Rust.

> **⚠️ This project is under active development.** Features may change, break, or be incomplete. Use at your own risk.

## Features

- **Config-driven** — Tool definitions live in a single TOML file, no hardcoded paths.
- **Cross-platform** — Specify different config paths per OS (Windows, Linux, macOS).
- **Bidirectional sync** — Push local configs to a store, pull them back on any machine.
- **Git-backed** — Store is a Git repository; push to GitHub or any remote.
- **Auto-detection** — Collects config files by extension or glob patterns automatically.
- **Extensible** — Add any tool with `dotup add`, or edit the config file directly.

## Quick Start

```bash
# Initialize (creates ~/.dotup/config.toml and store)
dotup init

# Initialize with a remote repository
dotup init --remote https://github.com/you/dotfiles.git

# Push all tool configs to the store
dotup push

# Push specific tools only
dotup push vscode claude-code

# Check what changed
dotup status

# Pull configs from the store to local
dotup pull

# Upload store to remote Git repository
dotup upload

# List tracked tools and resolved file paths
dotup list

# Add a custom tool
dotup add my-app --dir ~/my-app --include "*.conf"

# Remove a tool from tracking
dotup remove my-app

# View / locate config file
dotup config
dotup config --path
```

## Configuration

Config file: `~/.dotup/config.toml`

```toml
branch = "main"
remote = "https://github.com/you/dotfiles.git"  # optional

[tools.vscode]
windows = "%APPDATA%/Code/User"
linux   = "~/.config/Code/User"
macos   = "~/Library/Application Support/Code/User"
include = ["*.json"]

[tools.claude-code]
dir = "~/.claude"
include = ["settings.json", "CLAUDE.md"]

[tools.nvim]
dir = "~/.config/nvim"
windows = "%LOCALAPPDATA%/nvim"
include = ["*.lua", "*.vim", "*.toml"]

[tools.git]
dir = "~/.gitconfig"

# Add any tool you want:
[tools.my-custom-tool]
dir = "~/my-tool"
include = ["*.conf"]
exclude = ["cache/*"]
```

### Tool definition fields

| Field | Description |
|---|---|
| `dir` | Config path for all platforms |
| `windows` | Windows-specific path (overrides `dir`) |
| `linux` | Linux-specific path (overrides `dir`) |
| `macos` | macOS-specific path (overrides `dir`) |
| `include` | Glob patterns to include (relative to config dir) |
| `exclude` | Glob patterns to exclude |

Paths support `~` expansion and Windows environment variables like `%APPDATA%`, `%LOCALAPPDATA%`.

When `include` is empty, dotup auto-collects common config file extensions (`.json`, `.toml`, `.lua`, `.yml`, etc.).

## Default Tools

Running `dotup init` generates config entries for these tools:

- VSCode
- Claude Code
- Yazi
- Neovim
- Git
- Bash / Zsh
- Starship
- Alacritty / WezTerm
- Tmux
- Helix
- Lazygit

Only tools whose config paths exist on your system will be active.

## Build

```bash
cargo build --release
```

Binary output: `target/release/dotup`

## License

MIT
