#!/usr/bin/env bash
set -euo pipefail
echo "$COMPONENT_PATCH" | base64 -d | gzip -d | git apply --cached
git checkout -- Cargo.lock
git submodule update --init --checkout --jobs 7
