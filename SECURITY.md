# Security Policy

Furnarius controls Docker on the host it runs on, and access to the Docker API is equivalent to root access. We take security reports seriously and appreciate responsible disclosure.

## Supported versions

The project is pre-1.0. Only the latest release and the `main` branch receive security fixes.

| Version | Supported |
|---|---|
| `main` / latest release | ✅ |
| Older releases | ❌ |

## Reporting a vulnerability

**Do not open a public issue, discussion or pull request for security problems.**

Report privately through GitHub: go to the **Security** tab of the repository → **Report a vulnerability** (GitHub Private Vulnerability Reporting).

Please include:

- The affected version or commit.
- A description of the issue and its impact.
- Step-by-step instructions to reproduce it, or a proof of concept.
- Any suggested fix, if you have one.

Reports written with the help of AI tools are welcome **only if a human has verified and reproduced the issue**. Unverified, speculative reports will be closed.

## What to expect

This is a small project maintained in spare time, so these are targets rather than guarantees:

- **Acknowledgement:** within 5 business days.
- **Initial assessment:** within 10 business days.
- **Fix and disclosure:** we aim to release a fix within 90 days and will coordinate the disclosure date with you. You will be credited in the advisory unless you prefer to stay anonymous.

## Scope

In scope: the daemon (`src/`), the web UI (`ui/`), the official templates (`templates/`) and, once published, the installer and release artifacts.

Out of scope: vulnerabilities in third-party game images, in Docker itself, or that require an attacker who already has administrator access to the panel or root on the host.

## Threat model

Furnarius is a single-host daemon that drives the local Docker Engine. These are the assumptions behind the rest of
this policy; a report that breaks one of them is a vulnerability.

**Assets.** The host itself (Docker access is root-equivalent), the panel accounts and sessions, the secrets in
`data/` (`jwt_secret`, `initial_credentials.txt`, the SQLite database with template variables marked `secret`),
and the game servers and their worlds.

**Trust boundaries and actors.**

| Actor | Trusted with | Must not be able to |
|---|---|---|
| Anyone on the network | Reaching `/api/health`, `/api/auth/login` and the static UI, if they can reach the port | Do anything else; enumerate users; bypass the login rate limit; read secrets |
| `editor` | Deploy, start, stop and restart servers; use the game console (the game's stdin); choose host ports; see templates and system info | Delete servers, manage users, reload templates, escalate to `admin`, run anything on the host outside the container limits, read other users' secrets |
| `admin` | Everything in the panel, including user management | (Trusted) Actions of an admin are not vulnerabilities, except when they lead to code execution on the host *outside* Docker's own guarantees |
| Game containers | Running the game image | Escape to the host: they run unprivileged, with dropped capabilities, `no-new-privileges`, a PID limit and no Docker socket |
| Templates in `templates/` | Defining images, ports, variables and resources | Anyone who can write this directory controls what runs, so it must be writable only by the operator |
| Local users of the host | — | Use the control channel (`stop`/`status`) without the token in `data/`, or read `data/` (created `0600`/`0700`) |

**Network exposure.** The panel serves plain HTTP and listens on `127.0.0.1` by default (`BIND_ADDRESS`). Anything
else is the operator's choice and must go through a TLS reverse proxy; Furnarius logs a warning when it listens
outside loopback. Passwords and session tokens on an unencrypted network path are out of scope. Game ports are
published by Docker with its own `iptables` rules, which bypass host firewalls such as UFW.

**Out of scope by design.** The contents and behaviour of third-party game images; Docker or kernel vulnerabilities;
attacks that start from `admin` access to the panel or root on the host; denial of service by an authenticated
`editor` through legitimate actions (for example deploying many servers); missing TLS when the panel is exposed
without a proxy.

**Known limitations (pre-1.0).** Session tokens (JWT, 24 h) are not revoked when a password changes or on logout;
deleting `data/jwt_secret` and restarting invalidates every session. The daemon has no request timeouts or global
concurrency limit of its own: rely on the reverse proxy for slow-client protection.

## Safe harbor

We will not take legal action against researchers who act in good faith: test only against your own installations, avoid accessing or modifying other people's data, avoid service disruption, and give us reasonable time to fix the issue before disclosing it.

## Hardening your installation

Until 1.0, follow these recommendations:

- Keep the default `BIND_ADDRESS=127.0.0.1` and reach the panel through an SSH tunnel or a TLS reverse proxy (see [`docs/configuration.md`](docs/configuration.md#https-with-a-reverse-proxy)). Never expose its port directly to the internet.
- Let Furnarius generate the session key (`data/jwt_secret`, `0600`), or set `JWT_SECRET` to at least 32 random bytes. Protect and back up `data/` as a secret.
- Change the initial `admin` password and delete `data/initial_credentials.txt`.
- Remember that the user running the daemon is in the `docker` group, which is root-equivalent: run nothing else under that user.
