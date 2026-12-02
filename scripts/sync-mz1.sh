#!/usr/bin/env bash
# Copies the work tree to ~/work/night-engine on LAPTOP-MZ1 (no git needed there).
set -euo pipefail
cd "$(dirname "$0")/.."
tar c --exclude=./target --exclude=./.git . | ssh laptop-mz1 'mkdir -p ~/work/night-engine && cd ~/work/night-engine && tar x'
