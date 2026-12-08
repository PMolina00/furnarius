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

## Safe harbor

We will not take legal action against researchers who act in good faith: test only against your own installations, avoid accessing or modifying other people's data, avoid service disruption, and give us reasonable time to fix the issue before disclosing it.

## Hardening your installation

Until 1.0, follow these recommendations:

- Always set a long, random `JWT_SECRET` environment variable.
- Do not expose the panel directly to the internet. Put it behind HTTPS (reverse proxy) and restrict who can reach the port.
- Change the initial `admin` password and delete `data/initial_credentials.txt`.
- Remember that the user running the daemon is in the `docker` group, which is root-equivalent: run nothing else under that user.
