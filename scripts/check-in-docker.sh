#!/usr/bin/env bash
set -euo pipefail

usage() {
  echo "usage: scripts/check-in-docker.sh rust|ui|all|down" >&2
  exit 2
}

[ $# -eq 1 ] || usage

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
name="$(basename "$root" | tr '[:upper:]' '[:lower:]' | tr -c 'a-z0-9\n' '-' | sed 's/^-*//; s/-*$//')"
suffix="$(printf '%s' "$root" | shasum | cut -c1-6)"
export COMPOSE_PROJECT_NAME="${COMPOSE_PROJECT_NAME:-jarvis-${name:0:40}-${suffix}}"

mkdir -p "${E2E_EVIDENCE_HOST_DIR:-$root/ui/test-results/evidence}"
export E2E_EVIDENCE_HOST_DIR="${E2E_EVIDENCE_HOST_DIR:-$root/ui/test-results/evidence}"

cd "$root"
echo "compose project: $COMPOSE_PROJECT_NAME" >&2

case "$1" in
  rust) docker compose run --rm --build rust ;;
  ui) docker compose run --rm --build ui ;;
  all)
    docker compose run --rm --build rust
    docker compose run --rm --build ui
    ;;
  down) docker compose down --volumes --remove-orphans ;;
  *) usage ;;
esac
