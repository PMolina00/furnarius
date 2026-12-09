#!/usr/bin/env bash
# Regenerates docs/screenshots/*.png: starts a throwaway Furnarius daemon on a loopback port with an empty data
# directory, captures the UI with headless Chromium (capture.mjs) and stops the daemon again.
#
# Requirements: a release build (`cd ui && npm ci && npm run build && cd .. && cargo build --release --locked`)
# and Node.js. Run from the repository root: scripts/screenshots/run.sh
set -euo pipefail

repo_root=$(cd "$(dirname "$0")/../.." && pwd)
binary=${FURNARIUS_BIN:-$repo_root/target/release/furnarius}
port=${SCREENSHOT_PORT:-8098}
work_dir=$(mktemp -d)
daemon_pid=""

cleanup() {
  if [ -n "$daemon_pid" ]; then kill "$daemon_pid" 2>/dev/null || true; wait "$daemon_pid" 2>/dev/null || true; fi
  rm -rf "$work_dir"
}
trap cleanup EXIT

[ -x "$binary" ] || { echo "Build the release binary first ($binary not found)" >&2; exit 1; }

password=$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')

# DOCKER_HOST points at a socket that does not exist, so the daemon never talks to a real Docker engine.
(
  cd "$work_dir"
  BIND_ADDRESS=127.0.0.1 PORT=$port TEMPLATES_DIR="$repo_root/templates" ADMIN_PASSWORD=$password \
    DOCKER_HOST="unix://$work_dir/no-docker.sock" RUST_LOG=furnarius=warn \
    exec "$binary"
) > "$work_dir/daemon.log" 2>&1 &
daemon_pid=$!

for _ in $(seq 1 50); do
  # Any HTTP answer means the daemon is up (health reports "degraded" without Docker).
  if curl -sS -o /dev/null "http://127.0.0.1:$port/api/health" 2>/dev/null; then break; fi
  sleep 0.2
done

cd "$(dirname "$0")"
[ -d node_modules ] || npm ci --no-audit --no-fund
FURNARIUS_URL="http://127.0.0.1:$port" FURNARIUS_PASSWORD=$password SCREENSHOT_DIR="$repo_root/docs/screenshots" \
  node capture.mjs
echo "Screenshots written to docs/screenshots/"
