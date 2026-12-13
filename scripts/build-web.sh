#!/usr/bin/env bash
set -euo pipefail

# Build both Factory Web UI (web/) and vendored BIMbo 3D Studio (vendor/bimbo-core/clients/viewer/).

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"

echo "==> Building Factory Web UI (web/)..."
cd "$REPO_ROOT/web"
if [ -f pnpm-lock.yaml ]; then
  pnpm install --frozen-lockfile
else
  pnpm install
fi
pnpm typecheck
pnpm build

STUDIO_DIR="$REPO_ROOT/vendor/bimbo-core/clients/viewer"
if [ -d "$STUDIO_DIR" ]; then
  echo ""
  echo "==> Building BIMbo 3D Studio (vendor/bimbo-core/clients/viewer/)..."
  cd "$STUDIO_DIR"
  if [ -f pnpm-lock.yaml ]; then
    pnpm install --frozen-lockfile
  else
    pnpm install
  fi
  pnpm build
else
  echo "warning: $STUDIO_DIR not found; skipping BIMbo 3D Studio build" >&2
fi

echo ""
echo "All web bundles built successfully."
