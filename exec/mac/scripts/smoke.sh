#!/usr/bin/env bash
# Drives nf-exec-mac over stdio with sample, state-safe tools/call requests.
# NF_EXEC_DRY_RUN=1 is forced: state-changing tools resolve and report but never act, so nothing is
# locked, slept, brought to the front or changed. Read-only tools run for real.
set -euo pipefail
cd "$(dirname "$0")/.."
swift build -j 3 >/dev/null
export NF_EXEC_DRY_RUN=1
python3 scripts/mcp_client.py call \
  app_list_running '{}' \
  audio_get_volume '{}' \
  display_set_dark_mode '{"enabled": false}' \
  settings_open '{"pane": "bluetooth"}' \
  dock_list '{}' \
  window_list '{}' \
  browser_tab_list '{}' \
  file_search '{"query": "Package.swift", "limit": 3}' \
  system_lock '{}' \
  system_sleep '{}' \
  ui_tree '{"max_depth": 3, "max_nodes": 30}'
