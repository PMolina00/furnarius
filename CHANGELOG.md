# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.2.0] - 2026-12-09

First public release. Furnarius is a self-hosted panel for deploying and running game servers in Docker containers: a
single static Rust binary (`x86_64` and `aarch64`) with an embedded Preact web UI, a game-agnostic YAML template
system (Minecraft Paper and Valheim included), live WebSocket consoles, role-based access, hardened containers and a
one-line installer for Ubuntu and Debian.

### Security

- Upgraded `jsonwebtoken` from 9.3.1 to 10.4.0 (>= 10.3.0 fixes GHSA-h395-gr6q-cpjc, a type confusion in claim
  validation that could skip `nbf`/`exp` checks when the claim had the wrong JSON type). Furnarius was not exploitable:
  it only accepts HS256 with `exp` required (a string or missing `exp` is rejected), and it never issues or enforces
  `nbf`. A regression test now covers malformed and missing `exp`. The crypto backend is `aws-lc-rs`; the pure-Rust
  alternative would have pulled in crates with open RustSec advisories.

### Changed

- **Renamed from Hornero to Furnarius** before the first public release. The binary, crate, systemd unit, installer
  paths (`/etc/furnarius`, `/var/lib/furnarius`, `/usr/share/furnarius`), `FURNARIUS_*` installer variables, runtime
  files (`data/furnarius.db`, `furnarius.sock`, `furnarius.control`, `furnarius.pid`), container names
  (`furnarius-<8 hex>`) and repository URL (`github.com/PMolina00/furnarius`) changed. Existing `hornero`
  installations must move their data by hand.
- The panel listens on `127.0.0.1` by default (`BIND_ADDRESS`); listening elsewhere logs a plain-HTTP warning. The
  installer no longer asks to open the panel port and documents SSH tunnels and TLS reverse proxies.
- The Minecraft EULA is no longer accepted on the user's behalf: templates can mark agreement variables
  (`agreement_url`) that the user must accept explicitly in the deploy wizard.
- Changing your own password always requires the current one, administrators included.
- The Minecraft image is pinned by digest; CI actions are pinned by commit SHA.
- The README is now fully in English and shorter; configuration, HTTPS, templates and development guides moved to
  `docs/`. Spanish translations live in `README.es.md`, `CONTRIBUTING.es.md` and `CODE_OF_CONDUCT.es.md`.
- Issue and pull request templates, `CODE_OF_CONDUCT.md` and `CONTRIBUTING.md` are English only; the `AI usage declared`
  check now looks for the `None`, `Assisted` and `Generated` options of the new template.
- The first public release is numbered `0.2.0` (crate, UI package and installer examples).
- A `TEMPLATES_DIR` or `DATABASE_URL` that cannot be used now fails with a message naming the variable and the path,
  before the JWT secret file, the admin account or its credentials file are created.
- Malformed JSON request bodies are answered with the standard `{"success": false, "error": ...}` envelope, and an
  invalid session token no longer reveals the internal error name.
- Command line mistakes are reported on stderr and exit with status 2.
- The declared minimum Rust version is 1.94, the oldest toolchain that can build the locked dependencies (it was
  declared as 1.88, which no longer compiled), and CI now builds with it.
- The release workflow publishes the GitHub release itself once the archives, checksums and binary version are
  verified, instead of leaving a draft that hid the installer's `releases/latest/download/` URL.
- CLI output (`status`, `stop`, `--daemon`, help) and the first-start/reset banners are printed in English.
- Dependencies updated (sqlx 0.9, serde_json, url, tokio; Vite 8, Vitest 5, TypeScript 7), clearing every open
  RustSec and npm advisory except the informational `chrono` unmaintained notice.

### Added

- `furnarius --version` (`-V`), a fuller `--help`, `.gitattributes` (LF for shell scripts) and `.editorconfig`.
- Crate metadata: `rust-version` (1.94, checked by the `MSRV` CI job), keywords and categories.
- The web UI is available in English (default) and Spanish. The language follows the saved choice or the browser
  language and can be switched on the login screen, in the sidebar and on the account page.
- `THIRD-PARTY-LICENSES.txt` in release archives, `deny.toml` license and source policy, and CI jobs with stable
  names (`fmt`, `clippy`, `Rust tests`, `UI tests`, `cargo-audit`, `cargo-deny`, `npm audit`, `gitleaks`).
- `scripts/screenshots/` regenerates the README screenshots from the real UI with demo data.
- Threat model in `SECURITY.md`, English contributing and AI policy sections in the README.

### Removed

- The throwaway `fex-spike.yml` workflow.

### Fixed

- The installer uses the portable `cp -R`.
- `GET /` now answers `text/html; charset=utf-8` (it was served without a charset).
- Tests that open `sqlite::memory:` no longer fail at random (an in-memory database lives in a single connection).

## History before the rename

Versions up to `0.2.0-rc.1` were developed under the name **Hornero** (2026-09-30 to 2026-10-04) and were never
published as releases; the first public release of Furnarius is `0.2.0`.

[Unreleased]: https://github.com/PMolina00/furnarius/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/PMolina00/furnarius/releases/tag/v0.2.0
