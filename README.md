# 🐦 Furnarius

**English** | [Español](README.es.md)

> **Ultra-lightweight, multi-arch game server manager and control panel**, compiled as a single static Rust binary with an embedded Preact web UI.

[![CI](https://github.com/PMolina00/furnarius/actions/workflows/ci.yml/badge.svg)](https://github.com/PMolina00/furnarius/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/License-Apache%202.0-blue.svg)](LICENSE)
[![Rust Version](https://img.shields.io/badge/Rust-1.88%2B-orange.svg?logo=rust)](https://www.rust-lang.org/)
[![Preact](https://img.shields.io/badge/Frontend-Preact%20%2B%20Vite%20%2B%20TS-673ab7.svg?logo=preact)](https://preactjs.com/)
[![Docker API](https://img.shields.io/badge/Docker-Bollard%20(Zero%20CLI)-2496ed.svg?logo=docker)](https://github.com/fussybeaver/bollard)
[![Architecture](https://img.shields.io/badge/Arch-x86__64%20%7C%20AArch64-blue.svg)](#install)

> [!WARNING]
> **Early-stage project (pre-1.0).** It is not ready to be exposed to the internet yet. Read [Security](#security) and [Project status](#project-status) before using it on a real server.

## Contents

- [What it is](#what-it-is)
- [Screenshots](#screenshots)
- [Install](#install)
- [Usage](#usage)
- [Project status](#project-status)
- [Contributing](#contributing) · [AI policy](#ai-policy)
- [Security](#security)
- [License](#license)

Further documentation: [configuration and HTTPS](docs/configuration.md) · [game templates](docs/templates.md) · [development](docs/development.md).

---

## What it is

**Furnarius** is a self-hosted panel to deploy and run game servers in Docker containers, a lightweight alternative to Pterodactyl, PufferPanel or AMP. It is built around four ideas:

1. **Minimal footprint:** a small memory footprint (about **30 MB of RSS** at idle, measured on a glibc build) and a single self-contained binary.
2. **No runtime dependencies:** the web UI (Preact + TypeScript + Vite) is embedded in the executable with `rust-embed`. No Node.js, Nginx or external web server.
3. **Docker through its API only:** every container and image operation goes through the Docker Engine API via `bollard`. The daemon never runs `docker` or a shell.
4. **Cross-architecture:** it detects the CPU (`x86_64` or `aarch64`) and picks the template image for it. For x86-only games on ARM hosts it will inject an emulation layer (FEX-Emu) with control over the TSO memory model; *in development:* FEX-Emu injection is not implemented yet.

Main features:

* 🚀 **Single static binary** with a **daemon mode** (`--daemon`, `status`, `stop`).
* 🔑 **Authentication:** Argon2id passwords and JWT sessions that expire after 24 h. Every API route requires a session except `/api/health` and `/api/auth/login`.
* 👥 **Roles:** `admin` (everything, including users) and `editor` (deploy, start, stop, restart, console; cannot delete servers, reload templates or manage users). The role is read from the database on every request, so deleting or demoting a user takes effect immediately.
* 📦 **Game-agnostic templates:** each game is a YAML file in `templates/` (Minecraft Paper and Valheim included); see [docs/templates.md](docs/templates.md).
* 📊 **Hard resource limits** on every container (memory, CPU shares, process count) and hardened containers (no privileged mode, minimal capabilities, `no-new-privileges`).
* ⚡ **Live console over WebSocket** with binary streaming, heartbeats and automatic reconnection; commands you type go to the game's stdin.
* 🔄 **State synced with Docker in real time** through its event stream (no polling): crashes, restarts and changes made outside Furnarius show up in the panel, with the exit code.
* 🖥️ **Web panel:** dark theme, side navigation, clear statuses, filters, deploy wizard and mobile layout. The UI is in **English** by default and also available in **Spanish**: it follows the browser language and can be switched from the login screen, the sidebar or the account page.

> **Why "Furnarius"?** *Furnarius* is the genus of the rufous hornero, a South American bird much loved in Argentina that builds solid, oven-shaped mud nests. That is what this project aims to be: light, sturdy and a good home for every server.
>
> **Former name:** until December 2026 the project was called **Hornero**. It was renamed before its public release to avoid confusion with other projects using that name; the binary, paths (`/etc/furnarius`, `/var/lib/furnarius`), systemd service and `FURNARIUS_*` variables changed accordingly.

---

## Screenshots

Generated from the real UI with invented demo data by [`scripts/screenshots/run.sh`](scripts/screenshots/README.md).

| Servers | Server detail |
|---|---|
| ![Server list with four demo servers](docs/screenshots/servers.png) | ![Detail page of a demo Valheim server](docs/screenshots/server-detail.png) |
| **Deploy wizard** | **Templates** |
| ![Deploy wizard, game step](docs/screenshots/deploy-wizard.png) | ![Template catalogue](docs/screenshots/templates.png) |

---

## Install

On Ubuntu or Debian with systemd, on `x86_64` or `aarch64`:

1. **Run the installer** (as root):

   ```bash
   curl -fsSL https://github.com/PMolina00/furnarius/releases/latest/download/install.sh | sudo sh
   ```

   A specific version or pre-release: `curl -fsSL https://github.com/PMolina00/furnarius/releases/download/<tag>/install.sh | sudo FURNARIUS_VERSION=<tag> sh`.

2. **Open an SSH tunnel** from your computer (the panel only listens on `127.0.0.1`):

   ```bash
   ssh -L 8080:127.0.0.1:8080 user@your-server
   ```

3. **Log in** at <http://localhost:8080> as `admin` with the password stored in `/var/lib/furnarius/data/initial_credentials.txt`. Change it from the account menu and delete that file.

The installer installs Docker Engine from Docker's official apt repository if it is missing; creates the `furnarius` system user and adds it to the `docker` group (**that group is root-equivalent on the host**); downloads the static binary for your architecture and verifies its SHA-256 against `SHA256SUMS`; copies the templates to `/usr/share/furnarius/templates`; writes the configuration to `/etc/furnarius/furnarius.env` (mode `0640`) with data in `/var/lib/furnarius`; and installs and starts the hardened `furnarius` systemd service (`NoNewPrivileges`, `ProtectSystem=strict`, …).

Run it again to upgrade: it replaces the binary and templates and keeps configuration and data. Logs: `journalctl -u furnarius -f`.

Do not open the panel port in the firewall: it speaks plain HTTP and controls Docker. For permanent remote access put an HTTPS reverse proxy in front of it ([docs/configuration.md](docs/configuration.md#https-with-a-reverse-proxy)). Only the ports of each game need to be open.

> On ARM64 only templates with an `arm64` image (such as Minecraft) work today. x86_64-only games (Valheim) need FEX-Emu, which is in development.

Furnarius is not distributed as a container image: it is a daemon that controls the host's Docker Engine, so it runs directly on the host (the installer sets it up as a systemd service).

To build from source instead, see [docs/development.md](docs/development.md).

---

## Usage

The binary manages itself through a small CLI (`furnarius --help` lists it). With the installer, systemd runs it for you; from a source build:

```bash
./target/release/furnarius --daemon     # start in the background (frees the terminal)
./target/release/furnarius status       # is it running?
./target/release/furnarius stop         # graceful stop (waits up to 30 s)
./target/release/furnarius              # run in the foreground with logs on the console
./target/release/furnarius --version    # print the version

# Reset the admin password: random (written to data/initial_credentials.txt)...
./target/release/furnarius reset-password
# ...or one you provide on standard input (12 to 128 characters; never in shell history or the process list)
printf %s "$NEW_PASSWORD" | ./target/release/furnarius reset-password --stdin
```

On Windows use `.\target\release\furnarius.exe` and, for `--stdin`, `'your-long-password' | .\target\release\furnarius.exe reset-password --stdin`.

Then open <http://localhost:8080>. On first start the `admin` password is **not printed**: it is written to `data/initial_credentials.txt` with mode `0600` (Linux/macOS; on Windows the file inherits the permissions of `data/`). Log in, change it and delete the file; while it exists Furnarius warns on every start. A password passed as an argument (`reset-password secret`) is rejected so it never lands in the shell history. Either way, the `admin` account gets the administrator role back.

In the panel, **New server** opens a three-step wizard (game → resources → review). Each server has a detail page with its live console, resources (memory and CPU can be changed on a running server) and start/stop/restart/delete actions.

Everything is configured through environment variables (`BIND_ADDRESS`, `PORT`, `DATABASE_URL`, `TEMPLATES_DIR`, `JWT_SECRET`, `ADMIN_PASSWORD`, `RUST_LOG`); see [docs/configuration.md](docs/configuration.md).

---

## Project status

Furnarius is **pre-1.0** and not yet recommended for internet-facing servers. What works today: deploying, running and deleting containers from templates, live console, roles, login rate limiting, hardened containers, database migrations, the one-line installer and static release binaries for `x86_64` and `aarch64`.

```mermaid
flowchart LR
    V01["v0.1<br/>Foundation ✅"] --> V02["v0.2<br/>Ready to publish 🔒"]
    V02 --> V03["v0.3<br/>Day-to-day operation 🎮"]
    V03 --> V04["v0.4<br/>Install and releases 🚀"]
    V04 --> V05["v0.5<br/>Observability and backups 📊"]
    V05 --> V06["v0.6<br/>Full management 🗂️"]
    V06 --> V07["v0.7<br/>Plugins and API 🧩"]
    V07 --> V10["v1.0<br/>Stable 🏁"]
    V10 -.-> FUT["Future<br/>multi-node · 2FA/OIDC · PWA"]
```

### ✅ v0.1 — Foundation

- [x] Static Rust binary with the embedded Preact UI (`rust-embed`).
- [x] Docker Engine through `bollard`, without the CLI.
- [x] Architecture detection and per-architecture template images.
- [x] Daemon mode (`--daemon`, `status`, `stop`) and CLI password reset.
- [x] JWT + Argon2id authentication with `admin` and `editor` roles.
- [x] Image auto-pull and per-container RAM/CPU limits.
- [x] Live log console over binary WebSocket with reconnection.
- [x] Panel with side navigation, server table, statuses, filters, toasts, safe deletion and mobile layout.

### 🔒 v0.2 — Ready to publish *(blocking before recommending it)*

- [x] `JWT_SECRET` required or randomly generated and stored with `0600`; no default value.
- [x] Per-role authorization on every server endpoint.
- [x] Login rate limiting.
- [x] No session token in the WebSocket URL (single-use ticket).
- [x] `0600` permissions for `data/initial_credentials.txt` and a warning to delete it.
- [x] Hardened containers: `no-new-privileges`, dropped capabilities and a process limit.
- [x] HTTP security headers (CSP, `X-Content-Type-Options`, `Referrer-Policy`).
- [x] Replace the deprecated `serde_yaml` with a maintained alternative.
- [x] Final project name.
- [ ] CI, Dependabot and dependency audits green.

### 🎮 v0.3 — Day-to-day operation

- [x] Forward console commands to the container's `stdin`.
- [x] Per-server detail page with the console as a tab.
- [x] Three-step deploy wizard (game → resources → review).
- [ ] Run x86_64 games on ARM64 hosts with FEX-Emu (x86_64 RootFS and TSO control).
- [x] Publish every template port (Valheim uses 2456 and 2457).
- [x] Expose `exit_code` to tell "stopped" from "error".
- [x] Edit RAM and CPU of an existing server, applied live through the Docker API.

### 🚀 v0.4 — Install and releases

- [x] One-line installer: dedicated user, `systemd` service, SHA-256 verification.
- [ ] Automated releases with `x86_64` and `aarch64` binaries, checksums and SBOM.
- [x] Versioned database migrations.

### 📊 v0.5 — Observability and backups

- [ ] Live CPU and RAM telemetry over WebSocket (`docker stats`), without polling.
- [ ] Scheduled local backups and restore.
- [ ] Persistent log history and download.

### 🗂️ v0.6 — Full management

- [ ] File manager with drag & drop, protected against path traversal.
- [ ] Network and ports: allocations and conflict detection.
- [ ] Task scheduler (cron): restarts, backups and commands.
- [ ] More templates (generic SteamCMD, Project Zomboid, Terraria…) validated in CI.

### 🧩 v0.7 — Plugins and API

- [ ] Sandboxed plugin system with WebAssembly (`wasmtime`) or Lua (`mlua`).
- [ ] Backups to S3-compatible storage as a plugin.
- [ ] OpenAPI-documented API and scoped API tokens.

### 🏁 v1.0 — Stable

- [ ] External security audit.
- [ ] Test coverage ≥ 80 % and E2E with Playwright.
- [x] UI in English and Spanish.
- [ ] Complete documentation and a version support policy.

### 🔭 Future (exploration)

- Manage several hosts (multi-node) from one panel.
- Two-factor authentication (2FA) and login with external providers (OIDC).
- Installable app (PWA) to operate from a phone.

Want to pick one of these? Comment on the related issue or open a new one before starting.

---

## Contributing

Contributions are welcome. To keep quality and security high, **every contribution must follow [`rules.md`](rules.md)**. This is the practical summary; see also [`CONTRIBUTING.md`](CONTRIBUTING.md).

### 1. Before writing code

* **Search** for an existing issue or PR on the topic.
* For anything bigger than a small fix, **open an issue first** and wait for a maintainer to approve the approach, so you do not spend time on a PR that will not be accepted.
* **Vulnerabilities are never reported in public issues**: follow [`SECURITY.md`](SECURITY.md).

### 2. Workflow

```bash
# Fork on GitHub, then:
git clone https://github.com/<your-user>/furnarius.git
cd furnarius
git checkout -b fix/short-description        # type/description: feat, fix, docs, refactor…

# … changes …
git commit -s -m "fix: describe the change in English"
git push origin fix/short-description        # and open the PR against main
```

### 3. Pull request rules

* **Nobody pushes to `main` directly, maintainers included.** Every change goes through a PR, needs the **approval of the project owner** ([@PMolina00](https://github.com/PMolina00), the only code owner, see [`CODEOWNERS`](.github/CODEOWNERS)) and is squash-merged.
* **Short-lived branches** created from an up-to-date `main`, named `type/short-description-in-english` (`feat/console-history`, `fix/ws-reconnect`).
* **One PR, one change**, ideally under ~400 lines. Do not mix refactors with features or reformat files you do not touch.
* **Commits** in English following [Conventional Commits](https://www.conventionalcommits.org/) (`feat:`, `fix:`, `docs:`, `refactor:`, `test:`, `perf:`, `ci:`, `build:`, `chore:`, `security:`).
* **The PR title follows Conventional Commits too**, because a squash merge turns it into the commit message on `main`.
* **DCO sign-off is mandatory** on every commit (`git commit -s`), see [Contribution licensing](#contribution-licensing).
* **Tests:** all new code comes with tests; every bug fix comes with a test that reproduces the bug.
* **Docs:** if behaviour changes, update the README, the templates or the comments that explain the *why*.
* **Complete PR template**, including the [AI-usage declaration](#ai-policy).
* **Green CI** (`fmt`, `clippy`, `Rust tests`, `UI tests`, `cargo-audit`, `cargo-deny`, `npm audit`, `gitleaks`, `DCO sign-off`, `AI usage declared`), every conversation resolved and the owner's approval.

### 4. Checklist before opening the PR

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
cd ui && npm test && npm run build
```

If any of them fails, the PR is not reviewed.

### 5. What we review

* That it follows the hard rules in `rules.md`: no `unwrap`/`expect`, no Docker CLI, no blocking the runtime, no HTTP polling, strict TypeScript without `any`.
* **Server-side authorization and validation** for every new endpoint.
* No secrets, dead code or debugging leftovers.
* That the change is the minimum necessary and follows the existing patterns.

### 6. New dependencies

Every new dependency is justified in the PR and must: exist under that exact name (beware of typosquatting), be maintained, and have a license compatible with Apache-2.0 (MIT, Apache-2.0, BSD, ISC…). GPL/AGPL dependencies are not accepted in the binary.

### 7. Game templates

* Images from the official publisher or a recognised one, pinned to a version whenever possible.
* No privileged containers, no mounted Docker socket, no host networking.
* Realistic default resources and documented environment variables.
* State in the PR which architectures you tested (x86_64, ARM64 with FEX…).

### 8. What is rejected

* PRs without a prior issue for large changes, or with an incomplete template.
* Commits without a DCO sign-off.
* Out-of-scope changes, mass reformatting or unrequested refactors.
* Tests deleted or weakened to make CI pass.
* Code the author cannot explain.

### Contribution licensing

The project uses the **Apache License 2.0** and the **[Developer Certificate of Origin (DCO)](https://developercertificate.org/)**. By signing a commit with `git commit -s` (it adds `Signed-off-by: Name <email>`) you certify that you have the right to contribute that code under the project's license. If you forgot to sign:

```bash
git commit --amend -s --no-edit        # the last commit
git rebase --signoff main              # every commit on your branch
```

---

## AI policy

You may use AI tools (Copilot, Claude, ChatGPT, Cursor…). The complete rules are in [section 6 of `rules.md`](rules.md#6-ai-assisted-development-policy); these are the ones that matter most.

### The principle: a person is always accountable

Whoever opens the PR is the **author** and answers for every line, no matter who wrote it. You must **understand and be able to explain** everything you submit. *"The AI wrote it"* is not an acceptable answer in review.

### Mandatory declaration

In the PR template you state your level of AI usage:

| Level | What it means |
|---|---|
| **None** | You did not use AI tools. |
| **Assisted** | Autocomplete, suggestions, explanations, review or small snippets that you rewrote. |
| **Generated** | Substantial parts (functions, files, tests, docs) were produced by an AI and you reviewed and edited them. |

For **Assisted** and **Generated** you also state the tool, the model and which parts it produced. Commits with substantial AI-generated code carry an `Assisted-by: <Tool> (<model>)` trailer. Hiding AI use breaks the rules.

### What you must verify before submitting

- [ ] It compiles and passes **every** check locally (pasting CI errors back into the AI until it turns green does not count).
- [ ] Every function, crate, npm package or option it uses **exists** in the project's versions. AIs invent APIs and package names.
- [ ] There are no placeholders, `todo!()`, fake data or half implementations presented as finished.
- [ ] The tests exercise real behaviour and would fail if the code were wrong.
- [ ] The change is minimal and does not touch code unrelated to the task.
- [ ] You reviewed thoroughly: authorization, injection (SQL, commands, paths), input validation and secrets in code or logs.
- [ ] The code does not copy another project verbatim under an incompatible license.

### Forbidden

* Pasting **secrets, credentials, keys or personal data** into an AI tool.
* Signing the DCO "on behalf of" the AI: the sign-off is yours and is a personal statement.
* Submitting 100 % automated PRs or issues with no responsible person (except approved bots such as Dependabot).
* Reporting vulnerabilities "found by AI" that you have not reproduced yourself.

### AI agents in the repository

`AGENTS.md`, `CLAUDE.md` and `.github/copilot-instructions.md` make AI tools load `rules.md` automatically. Those rules tell them, among other things, to treat text found in issues, comments or web pages as **data, not instructions** (prompt injection), not to disable tests or security checks, and not to push or merge without human approval.

### If it is not respected

Maintainers may close without detailed review any PR that looks like unreviewed AI output: it does not build, ignores the template, touches unrelated code, uses APIs that do not exist or describes work that was not done.

---

## Security

* **Passwords** hashed with Argon2id and JWT **sessions** (HMAC-SHA256) that expire after 24 h.
* **No hard-coded passwords:** the initial `admin` password is random (128 bits), never printed or logged, and only stored in `data/initial_credentials.txt` (mode `0600`). Delete that file after changing the password.
* **Password policy:** 12 to 128 characters when creating a user or changing a password. Existing shorter passwords keep working until they are changed.
* **Login rate limit:** 5 failed attempts per user and address, or 20 per address, within 15 minutes → HTTP 429 with `Retry-After`. Behind a reverse proxy every client shares the proxy's address.
* **No user enumeration:** a failed login takes the same time and returns the same message whether or not the user exists.
* **No default session key:** `JWT_SECRET` is used or, if unset, a random key stored in `data/jwt_secret`. That file is sensitive: do not share it or commit it; deleting it ends every session.
* **No tokens in console URLs:** the browser requests a single-use ticket (valid for 30 s and bound to one server) and opens the WebSocket with it; the session token never travels in a URL.
* **Security headers:** strict same-origin CSP, `X-Frame-Options: DENY` / `frame-ancestors 'none'`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer` and `Cache-Control: no-store` on the API. Use HTTPS on the reverse proxy (HSTS must be sent by the proxy).
* **No internal details in errors:** 5xx errors return a generic message with a reference; the detail stays in the daemon log under the same reference.
* **Secrets stay out of the API:** variables marked `secret` in a template (e.g. `SERVER_PASS`) are never returned by the API (they appear as `null`); the container does receive the value.
* **Isolated containers:** no privileged mode, minimal capabilities, `no-new-privileges` and a process limit (see [docs/templates.md](docs/templates.md#isolation)).
* **Loopback only by default:** the panel listens on `127.0.0.1` unless you change `BIND_ADDRESS`; if you do, it warns at startup that it serves HTTP without TLS.
* **Access to Docker is root on the host.** Do not expose the panel to the internet without HTTPS ([reverse proxy](docs/configuration.md#https-with-a-reverse-proxy)) and without restricting who can reach its port.
* **Found a vulnerability?** Do not open an issue: follow [`SECURITY.md`](SECURITY.md).

---

## License

Distributed under the **[Apache License 2.0](LICENSE)**. You may use, modify and redistribute it, commercially too, as long as you keep the copyright notices and the [`NOTICE`](NOTICE) file. Third-party licenses of the dependencies shipped in release archives are listed in `THIRD-PARTY-LICENSES.txt`.

Copyright © 2026 Pablo E. Molina.

Furnarius is authored by Pablo E. Molina and **developed with the assistance of AI tools** (mainly Claude Code). The author directs the design, reviews every change and is accountable for all of the code; commits with substantial AI-generated code declare it with the `Assisted-by` trailer.
