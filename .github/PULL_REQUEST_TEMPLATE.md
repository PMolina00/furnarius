<!--
Thanks for contributing. Fill in every section: PRs with an incomplete template are not reviewed.
Rules: rules.md
-->

## Description

<!-- What changes and why. -->

Closes #

## Type of change

- [ ] `fix` — bug fix
- [ ] `feat` — new feature
- [ ] `refactor` / `perf` — no behavior change
- [ ] `docs` / `test` / `ci` / `build` / `chore`
- [ ] `security` — security hardening or fix
- [ ] New or changed game template
- [ ] ⚠️ Breaking change

## Scope

- [ ] Solves a single change, linked above with `Closes #`
- [ ] Touches nothing outside the task (no unrequested reformatting or refactors)
- [ ] Large changes: the approach was agreed in an issue first

## How was it tested?

<!-- Tick only what you actually ran. -->

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --all-targets --locked -- -D warnings`
- [ ] `cargo test --locked`
- [ ] `cd ui && npm test && npm run build`
- [ ] `scripts/test_e2e.ps1` against a real Docker
- [ ] Manual test (describe below)

<!-- Commands, scenarios and architectures tested (x86_64, ARM64…). -->

## AI usage (required)

<!-- See rules.md §6. Tick exactly one. -->

- [ ] **None** — I did not use AI tools
- [ ] **Assisted** — autocomplete, suggestions, review or snippets I rewrote
- [ ] **Generated** — substantial parts were produced by an AI and reviewed by me

Tool(s) and model:
AI-produced parts:

If you used AI:

- [ ] I understand every line of this PR and can explain it
- [ ] I verified that every API, crate and package used exists and is the right one
- [ ] I did not paste secrets or private data into the AI tool

## Checklist

- [ ] I understand the PR is merged only with the project owner's approval and green CI
- [ ] I read and follow [`rules.md`](https://github.com/PMolina00/furnarius/blob/main/rules.md)
- [ ] All my commits are signed off (DCO, `git commit -s`)
- [ ] I added or updated tests; bug fixes include a regression test
- [ ] I updated the docs if behavior changes
- [ ] New endpoints validate input and enforce authorization server-side
- [ ] New dependencies are justified, maintained and license-compatible (or none)
- [ ] Contains no secrets, personal data or `data/` files
