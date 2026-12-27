#!/bin/sh
# Installs or upgrades PerfTracker:
#
#   curl -fsSL https://github.com/perfguru87/perftracker/releases/latest/download/install.sh | sh
#
# Settings, all are optional environment variables:
#   PERFTRACKER_DIR      where to install, ~/perftracker by default
#   PERFTRACKER_RELEASE  release to install, e.g. v1.0.0, the latest one by default
#   HTTP_BIND, HTTP_PORT, GRAFANA_PORT, VICTORIAMETRICS_PORT, POSTGRES_PORT
#                        saved to .env, see .env.example
set -eu
umask 022

RELEASES=https://github.com/perfguru87/perftracker/releases

say() { echo "==> $*"; }
die() { echo "Error: $*" >&2; exit 1; }

compose() { docker compose "$@" < /dev/null; }

check_requirements() {
    command -v curl > /dev/null || die "curl is not found"
    command -v tar > /dev/null || die "tar is not found"
    command -v docker > /dev/null || die "Docker is not found, see https://docs.docker.com/get-docker/"
    docker compose version > /dev/null 2>&1 || die "Docker Compose v2 is not found, see https://docs.docker.com/compose/install/"
    docker info > /dev/null 2>&1 || die "cannot connect to Docker: is it running, and may this user access it?"
}

download() {
    if [ -n "${PERFTRACKER_BUNDLE_URL:-}" ]; then
        url=$PERFTRACKER_BUNDLE_URL  # for the tests of this script
    elif [ -n "${PERFTRACKER_RELEASE:-}" ]; then
        url=$RELEASES/download/$PERFTRACKER_RELEASE/perftracker.tar.gz
    else
        url=$RELEASES/latest/download/perftracker.tar.gz
    fi
    say "Downloading $url"
    curl -fsSL "$url" -o "$tmp/perftracker.tar.gz" || die "cannot download $url"
    tar -xzf "$tmp/perftracker.tar.gz" -C "$tmp"
    [ -f "$new/docker-compose.yml" ] || die "$url is not a PerfTracker release"
}

# Another copy of PerfTracker would fail in the middle: the names of the containers are fixed, and
# the old database does not accept the new random password
check_conflicts() {
    project=${COMPOSE_PROJECT_NAME:-$(basename "$dir" | tr '[:upper:]' '[:lower:]' | tr -cd 'a-z0-9_-' | sed 's/^[_-]*//')}
    for name in $(cd "$new" && compose config | sed -n 's/^ *container_name: //p'); do
        ! docker container inspect "$name" > /dev/null 2>&1 ||
            die "the container $name already exists, so PerfTracker is already installed on this host. Nothing was changed"
    done
    ! docker volume inspect "${project}_pgdata" > /dev/null 2>&1 ||
        die "the volume ${project}_pgdata already has a database of another installation, but its passwords (.env) are not in $dir. Nothing was changed"
}

# Compose prefers these variables to .env, so without it they would work only until the next start
save_settings() {
    for name in HTTP_BIND HTTP_PORT GRAFANA_PORT VICTORIAMETRICS_PORT POSTGRES_PORT; do
        eval "value=\${$name:-}"
        [ -n "$value" ] || continue
        # The last value wins, but do not leave two of them
        grep -v "^$name=" "$1" > "$tmp/env"
        echo "$name=$value" >> "$tmp/env"
        cat "$tmp/env" > "$1"  # keeps the permissions
    done
}

backup() {
    mkdir -p "$dir/backups"
    chmod 700 "$dir/backups"
    backup=$dir/backups/$(date +%Y%m%d-%H%M%S)
    mkdir "$backup"
    say "Saving the database and the settings to $backup"
    cp -R "$dir/docker-compose.yml" "$dir/compose" "$dir/.env" "$backup/"
    (cd "$dir" && compose up -d --wait db) || die "cannot start the database to back it up. Nothing was changed"
    (cd "$dir" && compose exec -T db pg_dump -U perftracker_user perftracker_db) > "$backup/perftracker_db.sql" ||
        die "cannot back up the database. Nothing was changed"
}

# .release has the files as they were released. A file that differs from it was changed by the user
# (e.g. more hosts in scrape.yml), so it is kept, and the new version is put next to it
copy_files() {
    (cd "$new" && find . -type f ! -name .env) > "$tmp/files"
    while IFS= read -r file; do
        file=${file#./}
        if [ "$file" != docker-compose.yml ] && [ -f "$dir/$file" ] &&
            ! cmp -s "$dir/$file" "$new/$file" && ! cmp -s "$dir/$file" "$dir/.release/$file"; then
            if ! cmp -s "$dir/.release/$file" "$new/$file"; then
                cp "$new/$file" "$dir/$file.new"
                say "$file has your changes and is kept, merge the new version from $file.new"
            fi
            continue
        fi
        mkdir -p "$(dirname "$dir/$file")"
        cp "$new/$file" "$dir/$file"
    done < "$tmp/files"
}

# nginx and Grafana load all files of their directories, so what the new release does not have must go
remove_old_files() {
    (cd "$dir/.release" && find . -type f) > "$tmp/files"
    while IFS= read -r file; do
        file=${file#./}
        if [ -e "$new/$file" ] || [ ! -f "$dir/$file" ]; then
            continue
        fi
        if cmp -s "$dir/$file" "$dir/.release/$file"; then
            rm "$dir/$file"
        else
            say "$file is not used by the new version, but has your changes and is kept"
            [ "${file##*/}" != settings_local.py ] ||
                say "Copy your settings from it to $dir/.env, for example the login via Active Directory (AUTH_LDAP_...)"
        fi
    done < "$tmp/files"
}

# Address that a port of nginx is published on, e.g. localhost:8033
address() { compose port nginx "$1" | head -n 1 | sed -e 's/^0\.0\.0\.0:/localhost:/' -e 's/^127\.0\.0\.1:/localhost:/'; }

wait_ready() {
    i=0
    # 'localhost' is always in ALLOWED_HOSTS, and a proxy must not get this request
    until curl -fs -o /dev/null --max-time 5 --noproxy '*' -H 'Host: localhost' "http://$(address 80)/api/v1.0/auth"; do
        i=$((i + 1))
        [ "$i" -lt 60 ] || die "PerfTracker does not respond. See 'docker compose logs' in $dir"
        sleep 1
    done
}

main() {
    check_requirements

    dir=${PERFTRACKER_DIR:-$HOME/perftracker}
    case "$dir" in /*) ;; *) dir=$PWD/$dir ;; esac
    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT
    trap 'exit 1' INT TERM
    new=$tmp/perftracker

    if [ -d "$dir/.release" ]; then
        upgrade=1
    elif [ -e "$dir" ] && [ -n "$(ls -A "$dir")" ]; then
        die "$dir is not empty and was not created by this script. Set PERFTRACKER_DIR to install to another directory"
    else
        upgrade=
    fi

    download
    if [ -n "$upgrade" ]; then
        # The containers belong to the old files until everything is saved
        [ -f "$dir/.env" ] || die "$dir/.env with the passwords is missing"
        backup
        say "Upgrading PerfTracker in $dir"
        save_settings "$dir/.env"
        copy_files
        remove_old_files
    else
        "$new/compose/gen-env.sh" > /dev/null
        save_settings "$new/.env"
        check_conflicts
        say "Installing PerfTracker to $dir"
        mkdir -p "$dir"
        mv "$new/.env" "$dir/.env"
        copy_files
    fi
    rm -rf "$dir/.release.new"
    cp -R "$new" "$dir/.release.new"
    rm -rf "$dir/.release"
    mv "$dir/.release.new" "$dir/.release"

    cd "$dir"
    say "Downloading the images"
    compose pull --quiet
    say "Starting"
    compose up -d || die "cannot start PerfTracker. See 'docker compose logs' in $dir. If a port is busy, change it in $dir/.env and run this script again"
    # Compose does not notice the changes in the mounted configuration files
    [ -z "$upgrade" ] || compose restart web victoriametrics grafana nginx
    wait_ready

    echo
    echo "PerfTracker is ready:"
    echo "  PerfTracker UI   http://$(address 80)/"
    echo "  Admin panel      http://$(address 80)/admin/  (admin, PERFTRACKER_ADMIN_PASSWORD in $dir/.env)"
    echo "  Grafana          http://$(address 3000)/  (no login to view; to change something: admin, GRAFANA_ADMIN_PASSWORD in $dir/.env)"
    bind=$(sed -n 's/^HTTP_BIND=//p' .env | tail -n 1)
    if [ "${bind:-127.0.0.1}" = 127.0.0.1 ]; then
        echo
        echo "It is available from this host only. Uploads need no login, so open it to a trusted"
        echo "network only: set HTTP_BIND=0.0.0.0 in $dir/.env and run 'docker compose up -d' there"
    fi
}

# Everything is in functions, so a partially downloaded script does nothing
main "$@"
