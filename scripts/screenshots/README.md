# Screenshots

`run.sh` regenerates `docs/screenshots/*.png`:

1. starts a throwaway Furnarius daemon on `127.0.0.1:8098` with an empty data directory, a random `admin`
   password and `DOCKER_HOST` pointing at a socket that does not exist (no Docker engine is contacted and no
   container is created);
2. logs in with headless Chromium through [Playwright](https://playwright.dev/) and replaces the server list and
   system information with invented demo data (`capture.mjs`), so no real host, user or game data can appear;
3. stops the daemon and removes the data directory.

```bash
cd ui && npm ci && npm run build && cd ..
cargo build --release --locked
scripts/screenshots/run.sh
```

Playwright needs its Chromium build once per machine: `cd scripts/screenshots && npm ci && npx playwright install chromium`
(add `--with-deps` on a fresh Linux machine, which needs root to install system libraries).
