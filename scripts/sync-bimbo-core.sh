#!/usr/bin/env bash
set -euo pipefail

# Sync vendored read-only copy of bimbo-core in vendor/bimbo-core via git subtree.
# Usage: ./scripts/sync-bimbo-core.sh [branch_or_tag]

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$REPO_ROOT"

REMOTE_NAME="bimbo-core"
REMOTE_URL="https://github.com/phabramich/bimbo-core.git"
PREFIX="vendor/bimbo-core"
REF="${1:-feature/core-v05-38-entities}"

if [ -n "$(git status --porcelain)" ]; then
  echo "error: working tree is not clean. Commit or stash your changes before running git subtree pull." >&2
  exit 1
fi

if ! git remote get-url "$REMOTE_NAME" >/dev/null 2>&1; then
  echo "Adding remote '$REMOTE_NAME' -> $REMOTE_URL"
  git remote add "$REMOTE_NAME" "$REMOTE_URL"
fi

echo "Fetching $REMOTE_NAME/$REF..."
git fetch "$REMOTE_NAME" "$REF"

echo "Pulling subtree into $PREFIX (--squash)..."
git subtree pull --prefix="$PREFIX" "$REMOTE_NAME" "$REF" --squash

echo ""
echo "Subtree sync complete. Next verify the workspace and web bundles:"
echo "  cargo test --workspace"
echo "  ./scripts/build-web.sh"
