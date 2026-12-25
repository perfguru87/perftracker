#!/bin/sh
# Migrations, static files and the admin user, before the server starts
set -e

perftracker-server migrate --noinput
perftracker-server collectstatic --noinput

if ! output=$(perftracker-server createsuperuser --noinput 2>&1); then
    case "$output" in
        *"That username is already taken."*) echo "The username is already taken. Ignoring this error." ;;
        *) echo "An error occurred: createsuperuser failed"; echo "$output"; exit 1 ;;
    esac
fi
