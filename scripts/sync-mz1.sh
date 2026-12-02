#!/usr/bin/env bash
# Copies the work tree to ~/work/<branch> on LAPTOP-MZ1 (no git needed there; the branch name has / replaced by -).
set -euo pipefail
cd "$(dirname "$0")/.."
dir="${1:-$(git rev-parse --abbrev-ref HEAD | tr / -)}"
tar c --exclude=./target --exclude=./.git . | ssh laptop-mz1 "mkdir -p ~/work/$dir && cd ~/work/$dir && tar x"
echo "synced to ~/work/$dir"
