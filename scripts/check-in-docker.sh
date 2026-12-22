#!/usr/bin/env bash
set -euo pipefail

usage() {
  echo "usage: scripts/check-in-docker.sh rust|ui|all|down" >&2
  exit 2
}

[ $# -eq 1 ] || usage

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
cd "$root"

name="$(basename "$root" | tr '[:upper:]' '[:lower:]' | tr -c 'a-z0-9\n' '-' | sed 's/^-*//; s/-*$//')"
suffix="$(printf '%s' "$root" | shasum -a 256 | cut -c1-16)"
export COMPOSE_PROJECT_NAME="jarvis-${name:0:30}-${suffix}"

evidence_request="${E2E_EVIDENCE_HOST_DIR:-$root/evidence}"
mkdir -p "$evidence_request"
evidence="$(cd "$evidence_request" && pwd -P)"
case "$evidence" in
  "$root"/*) ;;
  *) echo "E2E_EVIDENCE_HOST_DIR must be inside $root" >&2; exit 2 ;;
esac
export E2E_EVIDENCE_HOST_DIR="$evidence"

echo "compose project: $COMPOSE_PROJECT_NAME" >&2

sync_source() {
  git ls-files -z --cached --others --exclude-standard \
    | while IFS= read -r -d '' file; do [ -e "$file" ] && printf '%s\0' "$file"; done \
    | COPYFILE_DISABLE=1 tar --null -T - -c -f - \
    | docker compose run --rm -T sync
}

run_rust() {
  docker compose build rust-fetch rust
  sync_source
  docker compose run --rm rust-fetch
  docker compose run --rm rust
}

run_ui() {
  docker compose build ui-install ui
  sync_source
  docker compose run --rm ui-install
  docker compose run --rm ui
}

case "$1" in
  rust) run_rust ;;
  ui) run_ui ;;
  all) run_rust; run_ui ;;
  down) docker compose down --volumes --remove-orphans ;;
  *) usage ;;
esac
