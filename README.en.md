<div align="center">

<img src="docs/logo.svg" width="96" alt="HarnessSweep">

# HarnessSweep

### Reclaim disk space from your AI coding agent sessions, attachments & SQLite bloat.

**Single-binary CLI + embedded local Web UI, zero desktop framework overhead.**<br>
Inspect exactly how much space every session and subagent consumes across screenshots, logs, scratch files, and SQLite fragmentation.<br>
Slim down attachments without losing chat history, or cascade-delete entire sessions safely offline.

[![Release](https://img.shields.io/github/v/release/ysysycyc/harness-sweep?label=release&color=61AFEF)](https://github.com/ysysycyc/harness-sweep/releases/latest) [![Stars](https://img.shields.io/github/stars/ysysycyc/harness-sweep?style=flat&color=E5C07B)](https://github.com/ysysycyc/harness-sweep/stargazers) ![Rust](https://img.shields.io/badge/Rust-1.84+-E06C75?style=flat&logo=rust&logoColor=white) [![License](https://img.shields.io/badge/license-MIT-98C379?style=flat)](LICENSE)<br>
![macOS](https://img.shields.io/badge/macOS-282C34?logo=apple&logoColor=white) ![Windows](https://img.shields.io/badge/Windows-0078D4?logo=windows&logoColor=white) ![Linux](https://img.shields.io/badge/Linux-E5C07B?logo=linux&logoColor=black)

**[Download Release](https://github.com/ysysycyc/harness-sweep/releases/latest)** &nbsp;·&nbsp; **[Issues](https://github.com/ysysycyc/harness-sweep/issues)** &nbsp;·&nbsp; **[简体中文](README.md)** &nbsp;·&nbsp; **English**

<br>

<img src="docs/screenshot-dark.png" width="900" alt="HarnessSweep Dark Theme UI (One Dark Vivid Islands)">

</div>

<br>

## Why HarnessSweep?

Heavy daily usage of AI coding harnesses like Antigravity, Codex, and Claude Code quietly piles up gigabytes of local clutter:

- **Hidden storage hogs**: `.system_generated` transcripts and truncated tool logs, screenshots/GIFs, session `scratch/` artifacts, tens of thousands of stale `.tmp/git-*` clones, and fragmented 32KB-page SQLite databases are invisible in the agent UI.
- **Manual `rm -rf` is risky**: Deleting files without pruning summary databases leaves ghost threads; mutating WAL-mode SQLite while the host app is running risks corruption (and hits mandatory file locks on Windows); and top-level user project folders can easily be wiped by mistake.
- **Most of the time you only want to slim down**: Keeping your conversation history while stripping hundreds of megabytes of heavy attachments, logs, and SQLite fragmentation is far safer and more practical.

**HarnessSweep** packs all of this into a single **< 5 MB executable**: run one command to launch a `127.0.0.1`-only local Web UI in your browser, or run `harness-sweep scan` directly in the terminal.

---

## Supported Harnesses

| Harness | Status | What It Scans & Cleans | Hard-Protected (Never Touched) |
| :--- | :---: | :--- | :--- |
| **Antigravity** | Supported | Session `.db` (fragmentation estimate & offline `VACUUM`), parent-child subagent trees, `brain/<id>/` (system logs, session scratch, media/GIFs, artifacts, browser sandbox), orphans & summary DB sync | Top-level `~/.gemini/antigravity/scratch/` user projects, running sessions |
| **Codex** | Supported | `state_*.sqlite` thread trees, `sessions/` & `archived_sessions/` `.jsonl.zst` rollouts, `thread_history_*.sqlite`, `logs_*.sqlite` log clearing & `VACUUM`, aggregated `.tmp/` (`git-*` cache), unreferenced attachments | `config.toml`, `AGENTS.md`, `skills/`, `plugins/`, `rules/`, `computer-use/`, `memories` |
| **Claude** | Supported | `projects/*/*.jsonl` sessions & `subagents/` trees, `sessions-index.json` sync, `file-history/`, `session-env/`, `paste-cache/`, `debug/`, `shell-snapshots/`, `cache/`, `telemetry/`, `backups/` | `settings.json`, `skills/`, `plugins/`, `ssh/`, `projects/*/memory/` |
| **WorkBuddy** | Supported | `workbuddy.db` sessions (incl. soft-deleted leftovers), `projects/*/*.jsonl`, `file-rollback.ndjson`, `tool-results/`, `file-history/`, `workspace/sessions/`, `logs/`, `cache/`, `traces/`, `clipboard-images/` | `binaries/`, `plugins/`, `app/`, `blobs/`, `connectors-marketplace*`, `skills/`, `~/WorkBuddy/` workspaces |
| **DeepSeek** | Supported | `~/.dsh/sessions/` session dirs & attachments, `storages/session_projcache/` (incl. orphan cache detection), `storages/workspace.json` archive/pin sync | `.credentials.yaml`, `.anonymous-user-id`, `profiles/`, `workspace.json` |

---

## Quick Start

### Option 1 · Download Prebuilt Release (Recommended)

Grab the standalone binary for your platform from **[GitHub Releases](https://github.com/ysysycyc/harness-sweep/releases/latest)** — zero runtime dependencies:

**macOS (Apple Silicon)**
```sh
curl -fsSL https://github.com/ysysycyc/harness-sweep/releases/latest/download/harness-sweep-macos-arm64.tar.gz | tar -xz
./harness-sweep
```

**macOS (Intel)**
```sh
curl -fsSL https://github.com/ysysycyc/harness-sweep/releases/latest/download/harness-sweep-macos-x64.tar.gz | tar -xz
./harness-sweep
```

**Linux (x64)**
```sh
curl -fsSL https://github.com/ysysycyc/harness-sweep/releases/latest/download/harness-sweep-linux-x64.tar.gz | tar -xz
./harness-sweep
```

**Windows (x64 PowerShell)**
```powershell
Invoke-WebRequest -Uri "https://github.com/ysysycyc/harness-sweep/releases/latest/download/harness-sweep-windows-x64.zip" -OutFile "harness-sweep.zip"
Expand-Archive -Path "harness-sweep.zip" -DestinationPath "." -Force
.\harness-sweep.exe
```

> **macOS note**: If you download the archive via a web browser instead of `curl`, macOS may quarantine the unsigned binary on first run. Run `xattr -d com.apple.quarantine ./harness-sweep` once to clear it.

### Option 2 · Build from Source

Prerequisites: Node.js 20+, `pnpm`, and Rust 1.84+.

```sh
git clone https://github.com/ysysycyc/harness-sweep.git
cd harness-sweep

# 1. Build the embedded Web UI assets
cd web && pnpm install && pnpm build && cd ..

# 2. Build the single release binary (embeds web/dist via build.rs)
cargo build --release
```

The standalone binary at `target/release/harness-sweep` (`harness-sweep.exe` on Windows) can be placed anywhere in your `PATH`.

### CLI Usage

```sh
# Launch local Web UI and open your browser automatically (default: Antigravity)
harness-sweep

# Target Claude / Codex / WorkBuddy / DeepSeek directly, or pass a custom data directory / fixed port
harness-sweep --harness claude
harness-sweep --harness codex
harness-sweep --harness workbuddy
harness-sweep --harness deepseek
harness-sweep --port 4789 --dir /path/to/data-copy

# Start the server without auto-opening a browser tab
harness-sweep ui --port 4789 --no-open

# Read-only terminal scan (summary table or full JSON)
harness-sweep scan
harness-sweep --harness codex scan --top 20
harness-sweep scan --json
```

---

## Highlights & Safety Architecture

- **Dual Cleanup Modes**:
  - **Keep Sessions (Slim Mode)**: Preserves chat history while permanently deleting selected attachments, logs, session scratch, orphan/temp caches, and compacting bloated SQLite databases offline via `VACUUM`.
  - **Delete Entire Sessions**: Cascades across all subagent child threads offline, atomically pruning session files, summary/history/FTS5 databases, and `session_index.jsonl`.
- **Tiered Process Guard (macOS & Windows)**:
  - **Always-safe read-only scans**: Copies SQLite files (+ `-wal`/`-shm`) to an isolated temporary snapshot before reading, never contending with live locks;
  - **Online attachment & temp cleanup**: Inactive attachments and `.tmp` caches can be cleaned even while the host app is open;
  - **Strict offline gate**: Whole-session deletion, clearing shared SQLite logs, and `VACUUM` are blocked on both frontend and backend whenever target processes are running.
- **Three-View Islands UI + System-Aware Themes**:
  - **Session Tree** (left tree + middle summary/categories + full-height right attachment list with inline streaming image preview & Reveal in Finder/Explorer), **Audit Categories**, and **Largest Files**;
  - Crafted around **One Dark Vivid Islands** (soft `#21252b` / `#282c34`, never harsh pure black) and **One Light Islands**, following OS theme automatically with a manual System / Light / Dark switcher;
  - **Skeleton Shimmer** loading states replace stale views immediately when switching harnesses or rescanning.
- **Localhost Security**: Binds exclusively to `127.0.0.1` with a per-launch random session token (stripped from the URL via `history.replaceState` after boot and enforced via `X-HarnessSweep-Token` on every `/api/*` request).

---

## Development & Layout

```text
harness-sweep/
├── Cargo.toml                  # Root Rust crate
├── build.rs                    # Zero-dependency include_bytes! embedding for web/dist
├── src/
│   ├── main.rs                 # CLI entrypoint (ui / scan)
│   ├── server.rs               # Local HTTP server, token auth, directory browser & preview stream
│   ├── process_guard.rs        # Cross-platform process detector (Antigravity / Codex)
│   ├── models.rs               # Harness-agnostic domain models
│   └── adapters/
│       ├── mod.rs              # HarnessAdapter trait + AdapterRegistry
│       ├── antigravity/        # Antigravity scanner, pbtxt parser, SQLite estimator & cleaner
│       ├── claude/             # Claude Code JSONL, subagents, file-history & cache cleaner
│       ├── codex/              # Codex version-aware SQLite scanner & cleaner
│       ├── deepseek/           # DeepSeek Harness (~/.dsh) projcache & workspace.json cleaner
│       └── workbuddy/          # WorkBuddy SQLite, soft-deleted session, logs & cache cleaner
└── web/                        # React 19 + TypeScript + Tailwind v4 frontend
```

```sh
# Run all Rust unit tests (isolated TempDir mocks — never touches real user data)
cargo test --lib

# Live-reload frontend dev workflow (two terminals)
cargo run -- ui --port 4789 --no-open --no-auth
cd web && pnpm dev
```

## License

[MIT](LICENSE)
