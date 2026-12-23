#!/bin/sh
# Creates .env from .env.example with random secrets
set -e
cd "$(dirname "$0")/.."

if [ -e .env ]; then
    echo ".env already exists, not touching it" >&2
    exit 1
fi

umask 077
while IFS= read -r line; do
    case "$line" in
        [A-Z]*=) echo "$line$(od -An -N24 -tx1 /dev/urandom | tr -d ' \n')" ;;
        *) echo "$line" ;;
    esac
done < .env.example > .env
echo "Created .env, see the generated passwords there"
