# NioCM — The Multi-Desk Agentic Command Center

<p align="center">
  <strong>One Control Plane for All Your Machines, AI Coding Agents &amp; Parallel Workflows</strong><br>
  Built with Rust + Vue 3 + Tauri v2 + Xterm.js · Powered by NioAI &amp; NioDB
</p>

<p align="center">
  <a href="https://nio-labs.github.io/nio-cm/"><img src="https://img.shields.io/badge/Docs-GitHub%20Pages-10b981?style=flat-square" alt="GitHub Pages"></a>
  <a href="https://www.npmjs.com/package/@nio-labs/nio-cm"><img src="https://img.shields.io/npm/v/@nio-labs/nio-cm.svg?style=flat-square" alt="npm version"></a>
  <a href="https://github.com/nio-labs/nio-cm/actions/workflows/ci.yml"><img src="https://github.com/nio-labs/nio-cm/actions/workflows/ci.yml/badge.svg" alt="CI Status"></a>
  <a href="https://github.com/nio-labs/nio-cm/releases/latest"><img src="https://img.shields.io/github/v/release/nio-labs/nio-cm?style=flat-square&color=0f766e" alt="Latest Release"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-blue.svg?style=flat-square" alt="License: MIT"></a>
</p>

<p align="center">
  <a href="https://railway.app/new/template?template=https%3A%2F%2Fgithub.com%2Fnio-labs%2Fnio-cm"><img src="https://railway.app/button.svg" alt="Deploy on Railway" height="30"></a>
  &nbsp;&nbsp;
  <a href="https://app.koyeb.com/deploy?type=git&repository=github.com/nio-labs/nio-cm&branch=main&name=nio-cm"><img src="https://www.koyeb.com/static/images/deploy/button.svg" alt="Deploy to Koyeb" height="30"></a>
</p>

---

<p align="center">
  <img src="docs/screenshots/workspace.png" alt="NioCM Multi-Desk Agentic Workspace" width="100%">
</p>

## Why NioCM?

Modern AI-assisted development doesn't happen in a single terminal tab. You run **Claude Code, Gemini CLI, Codex, and NioAI** in parallel, test across **macOS, Linux, and Windows**, manage **dev servers, Docker Compose stacks, and Git branches**, and supervise remote VMs or GPU boxes.

**NioCM** unifies all of this into a single lightweight Rust binary (`niocm`) + native Tauri v2 desktop app & installable PWA:

- **Zero-lag 10-pane spatial grid** with quick layout presets (`1+1`, `1+2`, `2x2`, `3-col`), drag-to-resize splits, and **Pane Lock/Pin** protection.
- **Multi-Desk Mesh** over Local, LAN, Tailscale (auto-discovered), Cloudflared, Railway, Koyeb, and ephemeral **Docker Sandboxes**.
- **Distributed Multi-Desk Fleet Runner** to shard and execute Playwright, Vitest, Cargo, or custom commands across 2–3 or all Desks simultaneously.
- **Built-in IDE & Safety Essentials**: Workspace File Explorer, CodeMirror Editor with Live Markdown/JSON/CSV Preview, Global Search & Replace, Git Stage/Diff/Hunk/Branch Compare/Commit Drafts, Process/Port/Log Inspector, and **Prod-Desk Command Guardrails**.

---

## Screenshots

<table>
  <tr>
    <td width="50%"><strong>Command Palette &amp; <code>@desk</code> Router</strong><br><img src="docs/screenshots/command-palette.png" alt="Command Palette"></td>
    <td width="50%"><strong>Distributed Multi-Desk Fleet Runner</strong><br><img src="docs/screenshots/fleet-runner.png" alt="Distributed Fleet Runner"></td>
  </tr>
  <tr>
    <td width="50%"><strong>Git Stage, Diff &amp; Branch Compare</strong><br><img src="docs/screenshots/git-panel.png" alt="Git Stage &amp; Diff Panel"></td>
    <td width="50%"><strong>Desk Process, Port &amp; Log Inspector</strong><br><img src="docs/screenshots/desk-inspector.png" alt="Desk Inspector"></td>
  </tr>
</table>

---

## Supported Platforms

| OS | Architectures | Native Desktop App | CLI Daemon / PWA |
|---|---|---|---|
| **macOS** | Apple Silicon (`aarch64`), Intel (`x86_64`) | `curl` installer, `.dmg` | `npx`, Binary, `curl --cli` |
| **Linux** | `x86_64`, `aarch64` | `curl` installer, `.AppImage`, `.deb` | `npx`, Docker, Binary, `curl --cli` |
| **Windows** | `x86_64`, `aarch64` | `.exe` installer, `.msi` | `npx`, Binary (`.exe`) |

---

## Quick Start

### 1. Instant Run with NPX (Zero-Install)

```bash
npx @nio-labs/nio-cm
# or
npx niocm
```

Auto-detects your OS/arch, verifies the native binary via SHA-256 checksums, caches it in `~/.niocm/bin`, and launches the daemon on `http://localhost:1422`.

### 2. One-Line Desktop App Installer (macOS & Linux)

```bash
curl -fsSL https://raw.githubusercontent.com/nio-labs/nio-cm/main/install.sh | bash
```

> **Windows**: Download the Windows installer (`.exe` setup or `.msi`) from [GitHub Releases](https://github.com/nio-labs/nio-cm/releases/latest).

### 3. Standalone CLI Daemon Only (Headless / Remote Desks)

```bash
curl -fsSL https://raw.githubusercontent.com/nio-labs/nio-cm/main/install.sh | bash -s -- --cli
NIOCM_TOKEN=my_secret niocm --port 1422
```

Verify your environment, PTYs, Git, Docker, Tailscale, and installed AI agents anytime:

```bash
niocm --doctor
```

### 4. Docker

```bash
docker run -d \
  -p 1422:1422 \
  -e NIOCM_TOKEN=my_secret \
  --name nio-cm \
  ghcr.io/nio-labs/nio-cm:latest
```

### 5. 1-Click Cloud Deploy

- **Railway**: [![Deploy on Railway](https://railway.app/button.svg)](https://railway.app/new/template?template=https%3A%2F%2Fgithub.com%2Fnio-labs%2Fnio-cm)
- **Koyeb**: [![Deploy to Koyeb](https://www.koyeb.com/static/images/deploy/button.svg)](https://app.koyeb.com/deploy?type=git&repository=github.com/nio-labs/nio-cm&branch=main&name=nio-cm)

---

## Core Features

### Multi-Desk Orchestration & AI Agents
- **Multi-Agent Switching & Bake-Off**: Switch seamlessly between `NioAI`, `AGY`, `Codex`, `Claude`, `Cline`, `OpenCode`, and `Kilo` per pane, or launch a side-by-side **Agent Bake-Off** in isolated Git worktrees.
- **Nio Assemble + Shared GPU Hub**: Assign Planning, Developing, Verifying, and Auditing roles across Desks with optional Shared GPU Hub env injection.
- **Distributed Fleet Runner**: Run Playwright E2E, Vitest, Cargo, or custom commands across multiple Desks with automatic test sharding, artifact SHA-256 collection, and circuit-breaker protection.
- **Desk App Stream & Window Control**: Search, launch, focus, resize, close, or stream GUI windows across macOS, Linux, and Windows Desks over WebSocket.
- **Broadcast Input & Quick-Macro Bar**: Mirror keystrokes across chosen panes simultaneously, or pin repetitive commands to the 1-click **Macro Bar**.

### Built-In Developer Tooling
- **Workspace File Explorer & CodeMirror Editor**: Browse, create, rename, and delete files on any Desk, edit with syntax highlighting + minimap, and toggle **Live Markdown / JSON / CSV Preview**.
- **Global Code Search & Replace (`Ctrl+Shift+F`)**: Case-sensitive, whole-word (`\b`), and include/exclude glob filtering with dry-run preview and multi-file replace.
- **Interactive Git Panel**: Stage/unstage files or individual hunks, switch/create branches, `Fetch`/`Pull`, discard changes, **Compare vs `main`**, copy PR summaries, and auto-draft Conventional Commit messages.
- **Project Scripts & Docker Compose Launcher**: Auto-detect `package.json`, `Cargo.toml`, `Makefile`, and `docker-compose.yml` services with 1-click pane execution and `up`/`down`/`restart`/`logs`.
- **Process, Port & Live Log Inspector**: View listening TCP ports (with 1-click open or remote tunnel), top CPU/RAM processes (with Kill), and auto-tailing workspace logs.

### Security, Reliability & Mobile
- **Prod-Desk Command Guardrails**: Intercepts destructive commands (`rm -rf`, `git push --force`, `git reset --hard`, `DROP TABLE`, `docker system prune`, `kubectl delete`) with a **Command Safety Shield** confirmation modal.
- **`.env` Secret Vault & Token Redaction**: Masks API keys and secrets in terminal output, clipboard, and Fleet logs.
- **TCP-over-WS Port Tunnels & Live Share Links**: Forward remote ports locally (`/ws/tunnel`) or share scoped, expiring View-Only / Co-Pilot links (`?st=...`).
- **Quick-Start Wizard & Shortcuts Remapper (`Ctrl+/`)**: Check environment readiness in 1 click, launch starter workspace templates, and remap modal keybindings.
- **Mobile PWA Deck**: Installable on iOS/Android/Desktop with a touch keybar (`Esc`, `Tab`, `^C`, `^D`, arrows) and QR-code Desk pairing.

---

## Keyboard Shortcuts

| Shortcut | Action |
|---|---|
| `Ctrl+K` / `Cmd+K` | Open Command Palette & `@desk` / `#intent` Router |
| `Ctrl+P` | Quick File Finder (fuzzy search active Desk) |
| `Ctrl+H` | Search Command History across all Desks |
| `Ctrl+Shift+F` | Global Code Search & Replace |
| `Ctrl+/` | Keyboard Shortcuts & Keybinding Remapper |
| `Ctrl+Space` | Push-to-Talk Prompt Bar |
| `Alt+N` / `Alt+Shift+N` | New AI Agent Pane / New Shell Pane |
| `Alt+W` | Close Active Pane (protected if Pane is Locked/Pinned) |
| `Alt+Z` | Zoom / Restore Active Pane |
| `Alt+1..0` | Jump to Pane `#1`–`#10` |
| `Alt+Arrows` / `Alt+Shift+Arrows` | Spatial Focus / Swap Panes |
| `Alt+S` | Send Selection or Failed Block to AI Agent |

---

## Configuration & CLI Options

```
USAGE:
    niocm [OPTIONS]

OPTIONS:
    --port, -p <port>  Port to bind to (default: 1422 or PORT env)
    --host, -H <host>  Host to bind to (default: 0.0.0.0 or HOST env)
    --token <token>    Require bearer/query token auth (or NIOCM_TOKEN env)
    --pair             Print Desk pairing JSON & token and exit
    --doctor           Run environment & agent diagnostics and exit
    --version, -V      Print version and exit
    --help, -h         Print help information

ENVIRONMENT:
    PORT               Port to bind to (auto-detected on Railway & Koyeb)
    HOST               Host to bind to (default: 0.0.0.0)
    NIOCM_TOKEN        Shared secret token for Multi-Desk WS/HTTP/MCP auth
    NIOCM_STATIC_DIR   Override static files directory
    NIOCM_SERVER_BIN   Override native binary path (for npm wrapper)
```

---

## Build & Run from Source

```bash
# 1. Build frontend
cd web && pnpm install && pnpm run build && cd ..

# 2. Build & run Rust daemon
cargo build --release --manifest-path server/Cargo.toml
./target/release/niocm
```

### Development Mode (HMR)

```bash
# Terminal 1: Backend daemon
cargo run --manifest-path server/Cargo.toml

# Terminal 2: Frontend with Vite HMR
cd web && pnpm dev
```

### Native Desktop App (Tauri v2)

Prerequisites: Node 22+, pnpm, Rust stable, plus platform WebView/build tools (MSVC on Windows, Xcode CLT on macOS, `libwebkit2gtk-4.1-dev` / `libgtk-3-dev` on Linux).

```bash
pnpm install            # installs Tauri CLI at repo root
pnpm install --dir web  # installs frontend dependencies
pnpm desktop:dev        # run desktop app with HMR
pnpm desktop:build      # build platform installers (.exe/.msi, .dmg, .AppImage/.deb)
```

---

## License

[MIT](LICENSE) © 2026 Nio Labs Team
