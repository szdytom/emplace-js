#!/bin/sh
set -eu
ejs=${1:-ejs}
for file in "$(dirname "$0")"/*.mjs; do
    printf '\n--- %s ---\n' "$(basename "$file")"
    echo 'Node.js'
    node "$file"
    echo 'Emplace JS'
    "$ejs" "$file" || printf 'exit code %s\n' "$?"
done
