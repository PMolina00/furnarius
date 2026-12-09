# Development

## Requirements

* **Rust 1.94 or newer** (stable) with `cargo`.
* **Node.js 20+** and **npm**.
* A **C compiler** (and **NASM** on Windows) to build `aws-lc-sys`, the crypto backend of `jsonwebtoken`. On Windows
  the simplest route is to build inside WSL2.
* **Docker Engine** (Linux: access to `/var/run/docker.sock`) or Docker Desktop with the WSL2 backend (Windows,
  named pipe `//./pipe/docker_engine`) to actually run game servers. The daemon starts without Docker and keeps
  retrying in the background.
* **PowerShell 7+ (`pwsh`)** for the end-to-end suite.

## Build from source

```bash
# 1. Web UI (produces ui/dist, which is embedded in the binary)
cd ui
npm ci
npm run build
cd ..

# 2. Release binary
cargo build --release --locked
```

The executable is `target/release/furnarius` (`furnarius.exe` on Windows). `cargo` needs `ui/dist` to exist at
compile time, so build the UI first on a fresh clone.

## Checks

```bash
cargo fmt --all -- --check                             # Formatting
cargo clippy --all-targets --locked -- -D warnings     # Strict lint
cargo test --locked                                    # Rust tests
cd ui && npm test && npm run build && cd ..            # UI tests, types and build
pwsh -File scripts/test_e2e.ps1                        # E2E against a real daemon and Docker (port 8099)
```

These are the same checks CI runs on every pull request (the Rust tests run natively on `x86_64` and `aarch64`).

## Screenshots

The screenshots in the README are generated from the real UI with invented demo data by
[`scripts/screenshots/`](../scripts/screenshots/README.md); no game container is started.

## Layout

```text
furnarius/
├── Cargo.toml                    # Rust package and dependencies
├── migrations/                   # Versioned SQL migrations (applied on startup)
├── src/                          # Rust backend
│   ├── main.rs / cli.rs          # Entry point, CLI and daemon mode
│   ├── startup.rs                # Configuration, bind address and graceful shutdown
│   ├── arch/                     # Architecture detection (x86_64 / aarch64)
│   ├── auth/                     # Argon2id, JWT, rate limiting, console tickets, user endpoints
│   ├── control/                  # Local control channel used by `stop` and `status`
│   ├── db/                       # Embedded SQLite with SQLx
│   ├── docker/                   # Container lifecycle and hardening with Bollard
│   ├── error.rs                  # Typed errors (thiserror)
│   ├── server/                   # Axum router, security headers and the embedded SPA
│   ├── servers/                  # Game server endpoints, validation and status sync with Docker
│   ├── templates/                # Loading and resolving YAML templates
│   └── ws/                       # Live console over WebSocket
├── ui/                           # Preact SPA
│   ├── tailwind.config.js        # Design system tokens
│   └── src/
│       ├── App.tsx               # Layout and routes
│       ├── api.ts                # Typed REST client
│       ├── state.ts              # Global state with @preact/signals
│       ├── components/           # Shared components (table, modals, badges…)
│       └── pages/                # Servers, Templates, Users, Account, System
├── templates/                    # Game templates (Minecraft Paper, Valheim)
├── scripts/                      # Installer, E2E suite, screenshots, third-party notices
├── docs/                         # Configuration, templates and development guides
├── .github/                      # CI, Dependabot, PR and issue templates, CODEOWNERS
├── rules.md                      # Engineering rules and AI policy (mandatory)
├── AGENTS.md / CLAUDE.md         # Pointers so AI tools load rules.md
├── SECURITY.md                   # How to report vulnerabilities
├── CODE_OF_CONDUCT.md            # Code of conduct
└── LICENSE / NOTICE              # Apache License 2.0
```
