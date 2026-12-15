<div align="center">

# agy-tg-rs

**Lightweight, single-process, multi-bot Rust Telegram bridge for Antigravity CLI (`agy`)**

**English** | [简体中文](docs/README.zh-CN.md) | [日本語](docs/README.ja.md) | [한국어](docs/README.ko.md) | [Deutsch](docs/README.de.md) | [Français](docs/README.fr.md) | [Español](docs/README.es.md) | [Русский](docs/README.ru.md)

[![CI](https://github.com/Rem-nm/agy-tg-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/Rem-nm/agy-tg-rs/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Rem-nm/agy-tg-rs)](https://github.com/Rem-nm/agy-tg-rs/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](./LICENSE)

</div>

---

Run one or multiple Telegram bots inside a **single Rust process** at **~6–9 MB RSS** (~95% lower memory than multi-process Node.js bridges). Ships with an interactive **8-language setup wizard (`agy-tg-rs init` & `add-bot`)**, a **2-level Model → Reasoning Effort menu**, **Minimal ↔ Normal UI mode toggle**, **hot-reloaded per-conversation Markdown memory**, native **`/quota`**, and mobile-friendly **`/context` & `/compact`** cards.

## Key Features

- **Tiny Footprint & Zero Runtime Dependencies**: Single ~9 MB stripped binary (bundled Rustls + SQLite), no Node.js or Python needed, ~6–9 MB RSS running multiple bots concurrently.
- **Single-Process Multi-Bot Architecture**: Declare multiple `[[bots]]` in one `config.toml` (e.g., full ops bot + silent minimal chat bot). Add more bots anytime with `agy-tg-rs add-bot` — zero code changes.
- **8 Languages Out of the Box (`en`, `zh`, `ja`, `ko`, `de`, `fr`, `es`, `ru`)**:
  - Choose your language at Step 0 of `agy-tg-rs init`;
  - Switch live in Telegram anytime via `/lang` or the `🌐 Language` menu button (automatically updates Telegram's `/` command menu).
- **Guided Onboarding (`agy-tg-rs init` & `add-bot`)**:
  - Auto-detects local `agy`, workspace, and conversation database;
  - Hidden Bot Token prompt with optional live Telegram `getMe` validation;
  - Generates atomic `chmod 600` `secrets.env` + zero-plaintext-token `config.toml`, validates with `--check`, and optionally installs/enables `agy-tg-rs.service`.
- **Rich Telegram Experience**:
  - **2-Level Model → Effort Menu**: Pick from 6 model families → choose reasoning effort/variant, automatically syncing `model` and `effort`.
  - **Minimal (Chat) ↔ Normal Mode**: `/minimal` or menu button toggles bottom 4 persistent buttons, progress cards, intermediate output, and telemetry cards live.
  - **Guided Conversation Memory (`/memory`)**: Load existing `.md` memory, create a starter template, or `/memory add <note>` with instant hot-reload before every turn.
  - **Native `/quota` + Beautified `/context` & `/compact`**: Direct `agy usage --json` progress bars, plus clean mobile cards stripping terminal dot-grids and spinner frames.
  - **Media & Reactions**: Instant `👀` reaction on receipt (cleared on completion), photo/document/sticker input, auto-return of generated images (excluding user uploads), and 24-hour temp cleanup.
- **Security & Compliance First**:
  - Invokes only the official local `agy` CLI — never extracts or reuses OAuth tokens;
  - Mandatory non-empty `allowed_user_ids` whitelist, `private_only = true` default, global concurrency cap (`global_max_concurrency = 2`), per-chat FIFO queue, process-group cleanup on `/stop`/timeout/SIGTERM, and `reqwest::Error::without_url()` token redaction.

---

## Quick Start

### Prerequisites

1. Linux server / VPS (Debian / Ubuntu, etc.) with official Antigravity CLI installed and logged in:
   ```bash
   agy --help && agy usage
   ```
2. Your Telegram Bot Token (from `@BotFather` → `/newbot`) and numeric Telegram User ID (from `@userinfobot`).

### Option 1: One-Line Install & Interactive Setup (Recommended)

Downloads the prebuilt `linux-x86_64` / `linux-aarch64` Release binary (or builds from source automatically on other architectures) and launches `agy-tg-rs init`:

```bash
curl -fsSL https://raw.githubusercontent.com/Rem-nm/agy-tg-rs/main/install.sh | bash
```

Or clone and run locally:

```bash
git clone https://github.com/Rem-nm/agy-tg-rs.git
cd agy-tg-rs
./install.sh
```

### Option 2: Direct Prebuilt Binary Download

Download the latest release binaries directly from [GitHub Releases](https://github.com/Rem-nm/agy-tg-rs/releases/latest):

| Architecture | Download | SHA-256 Checksum |
| --- | --- | --- |
| **Linux x86_64** (`amd64`) | [agy-tg-rs-linux-x86_64.tar.gz](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/agy-tg-rs-linux-x86_64.tar.gz) | [`.sha256`](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/agy-tg-rs-linux-x86_64.tar.gz.sha256) |
| **Linux ARM64** (`aarch64`) | [agy-tg-rs-linux-aarch64.tar.gz](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/agy-tg-rs-linux-aarch64.tar.gz) | [`.sha256`](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/agy-tg-rs-linux-aarch64.tar.gz.sha256) |
| **All Releases & Checksums** | [GitHub Releases](https://github.com/Rem-nm/agy-tg-rs/releases) | [SHA256SUMS.txt](https://github.com/Rem-nm/agy-tg-rs/releases/latest/download/SHA256SUMS.txt) |

### Option 3: Manual Build & Setup

Requires Rust **1.89+** (`rustup default stable`):

```bash
cargo build --release
sudo install -m 0755 target/release/agy-tg-rs /usr/local/bin/agy-tg-rs

# Launch 4-step interactive setup wizard (single or multiple bots)
agy-tg-rs init --dir /opt/agy-tg-rs
```

---

## Security defaults and upgrades

The bridge passes `--sandbox` to AGY for prompts and keeps permission checks enabled by default. Both `allow_sandbox_disable` and `allow_dangerously_skip_permissions` in `[defaults]` default to `false`. While sandbox disabling is forbidden, `/sandbox off` and saved sessions cannot turn it off.

**Review existing configurations after upgrading.** Older versions of `init` set both options to `true`. These settings still work. With both enabled, a session with the sandbox off passes `--dangerously-skip-permissions`, allowing commands or file changes without approval. This includes new sessions where `default_sandbox` is false or omitted. To adopt the safe defaults, set both options to `false` and each bot's `default_sandbox` to `true`.

On Unix, use `chmod 600 secrets.env`. The loader warns about any group or other permissions. Incoming media is limited to 20 MiB per file and created with mode `0600` on Unix.

When a queue fills, each bot retries locally and keeps polling until it has 1,000 tracked updates. The state file’s `updateOffset` advances only through consecutive completed or deliberately ignored updates. The bot temporarily stores unfinished messages in a `.pending` file next to the state file (mode `0600` on Unix) for replay after a restart. It removes the file once work is complete.

If a checkpoint write fails, polling continues and the bot retries the write. A restart can repeat work whose completion was not recorded. If the `.pending` file also cannot be written, a crash before storage recovers can lose updates held only in memory.

## Commands Reference

| Command | Description |
| --- | --- |
| `/menu` (`/start`) | Open interactive control panel |
| `/new` | Start a new conversation |
| `/stop` (`/cancel`) | Immediately abort current run or `/compact` and clear queue |
| `/model` | Open 2-level Model → Reasoning Effort menu |
| `/minimal [on\|off]` | Toggle Minimal (Chat) / Normal UI mode live |
| `/memory [add\|set\|show\|off]` | Manage per-conversation hot-reloaded Markdown memory |
| `/lang [en\|zh\|ja\|ko\|de\|fr\|es\|ru]` | Switch UI language live across all 8 locales |
| `/session` (`/sessions`) | Browse & switch recent conversations |
| `/resume <id\|keyword>` · `/continue` | Resume a specific or the most recent conversation |
| `/quota` | Query account quota via native `agy usage --json` |
| `/context` · `/compact` | View beautified context usage / compact current conversation |
| `/mode` · `/sandbox` · `/workspace` · `/title` | Configure execution mode, sandbox, workspace, or title |
| `/status` (`/usage`) · `/help` | Status, cumulative token usage, and help |

Persistent bottom buttons (Normal mode): `✨ New` · `🛑 Stop` · `📊 Quota` · `📋 Menu`

---

## Adding More Bots (Single Process)

### Option A: Interactive Wizard (Recommended)

Safely appends a new bot to an existing `config.toml` + `secrets.env` with `.bak` backups, auto-rollback on error, and optional service restart:

```bash
agy-tg-rs add-bot --dir /opt/agy-tg-rs
```

### Option B: Manual Configuration

Append a `[[bots]]` block to `config.toml`, add `TG_TOKEN_OPS=...` to `chmod 600` `secrets.env`, validate, and restart:

```bash
agy-tg-rs --config /opt/agy-tg-rs/config.toml --env-file /opt/agy-tg-rs/secrets.env --check
sudo systemctl restart agy-tg-rs
```

---

## Development & Testing

```bash
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```

Architecture notes: [ARCHITECTURE.md](./ARCHITECTURE.md)

## License

[MIT](./LICENSE)
