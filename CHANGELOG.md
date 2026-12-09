# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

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
- The README is now in English and shorter; configuration, HTTPS, templates and development guides moved to `docs/`.
  The Spanish contributing and AI-policy sections are unchanged.
- CLI output (`status`, `stop`, `--daemon`, help) and the first-start/reset banners are printed in English.
- Dependencies updated (sqlx 0.9, serde_json, url, tokio; Vite 8, Vitest 5, TypeScript 7), clearing every open
  RustSec and npm advisory except the informational `chrono` unmaintained notice.

### Added

- The web UI is available in English (default) and Spanish. The language follows the saved choice or the browser
  language and can be switched on the login screen, in the sidebar and on the account page.
- `THIRD-PARTY-LICENSES.txt` in release archives, `deny.toml` license and source policy, and CI jobs with stable
  names (`fmt`, `clippy`, `Rust tests`, `UI tests`, `cargo-audit`, `cargo-deny`, `npm audit`, `gitleaks`).
- `scripts/screenshots/` regenerates the README screenshots from the real UI with demo data.
- Threat model in `SECURITY.md`, English contributing and AI policy sections in the README.

## History before the rename

Versions up to `0.2.0-rc.1` were developed under the name **Hornero** (2026-09-30 to 2026-10-04) and were never
published as releases.
