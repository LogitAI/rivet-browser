#!/usr/bin/env bash
# Fails if a source file other than the paths module finds Rivet's data folder or the OS temp
# folder on its own. One module builds every path Rivet writes, so the layout cannot drift.
# Also fails if the runtime names a browser's own user data folder itself: it reads its session's
# `--user-data-dir`, and the folder of any other browser comes from the paths module only, which
# moves it below a test run's own folder.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$repo_root"

allowed="rivet/core/src/paths.rs"
found="$(git ls-files 'rivet/*.rs' | grep -v "^$allowed\$" \
    | xargs grep -nE '"LOCALAPPDATA"|temp_dir\(\)' || true)"
if [[ -n "$found" ]]; then
    echo "error: only $allowed may read LOCALAPPDATA or call temp_dir():" >&2
    echo "$found" >&2
    exit 1
fi
echo "ok    every Rivet path is built by $allowed"

guessed="$(git ls-files 'rivet/runtime/*.rs' | xargs grep -nE 'User Data|APPDATA' || true)"
if [[ -n "$guessed" ]]; then
    echo "error: the runtime must take a browser's user data folder from its session or rivet-core's paths:" >&2
    echo "$guessed" >&2
    exit 1
fi
echo "ok    the runtime takes browser user data folders from its session or rivet-core's paths"
