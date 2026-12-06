#!/usr/bin/env sh
# Regenerate assets/tailwind.css from tailwind.css + the class names used in src/.
#
# The generated stylesheet is committed so `dx build` needs no Node toolchain, but
# it must be refreshed whenever a Tailwind class changes in RSX:
#
#   ./scripts/tailwind.sh          # build once
#   ./scripts/tailwind.sh --check  # fail if the committed file is stale (CI)
set -eu

cd "$(dirname "$0")/.."

if [ ! -d node_modules ]; then
  echo "installing Tailwind CLI…" >&2
  npm install --no-audit --no-fund >&2
fi

if [ "${1:-}" = "--check" ]; then
  npx --no-install tailwindcss -i tailwind.css -o assets/tailwind.css --minify >/dev/null
  if git rev-parse --git-dir >/dev/null 2>&1 && git cat-file -e HEAD:assets/tailwind.css 2>/dev/null; then
    # Compare content, not line endings: core.autocrlf rewrites the file on Windows.
    committed=$(mktemp)
    current=$(mktemp)
    git show HEAD:assets/tailwind.css | tr -d '\r' > "$committed"
    tr -d '\r' < assets/tailwind.css > "$current"
    if ! cmp -s "$committed" "$current"; then
      rm -f "$committed" "$current"
      echo "assets/tailwind.css is stale — run ./scripts/tailwind.sh and commit the result." >&2
      exit 1
    fi
    rm -f "$committed" "$current"
  fi
  echo "assets/tailwind.css is up to date."
else
  npx --no-install tailwindcss -i tailwind.css -o assets/tailwind.css --minify
fi
