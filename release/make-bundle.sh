#!/bin/sh
# Creates the files of a GitHub release in dist/: perftracker.tar.gz and install.sh
# Usage: release/make-bundle.sh <version, e.g. 0.5.0> [<owner>/<repository>]
set -e
cd "$(dirname "$0")/.."

version=${1:?usage: $0 VERSION [OWNER/REPOSITORY]}
repo=${2:-perfguru87/perftracker}
image=ghcr.io/$(echo "$repo" | tr '[:upper:]' '[:lower:]')

rm -rf dist
mkdir -p dist/perftracker

# Only the files known to git, without the leftovers of the working directory.
# COPYFILE_DISABLE keeps the metadata of macOS out of the archives
export COPYFILE_DISABLE=1
git ls-files docker-compose.yml .env.example LICENSE compose | grep -v '^compose/demo/' \
    | tar -cf - -T - | tar -xf - -C dist/perftracker

# The bundle runs the image of its own version
sed -e "s|PERFTRACKER_VERSION:-latest|PERFTRACKER_VERSION:-$version|" \
    -e "s|ghcr.io/perfguru87/perftracker|$image|" docker-compose.yml > dist/perftracker/docker-compose.yml
grep -q "$image}:\${PERFTRACKER_VERSION:-$version}" dist/perftracker/docker-compose.yml

# The installer installs its own version too: the latest release is 1.0, not 0.5
sed -e "s|perfguru87/perftracker|$repo|g" -e "s|^RELEASE=.*|RELEASE=v$version|" \
    -e "s|releases/download/v[^/]*/install.sh|releases/download/v$version/install.sh|" release/install.sh > dist/install.sh
grep -qx "RELEASE=v$version" dist/install.sh
tar -czf dist/perftracker.tar.gz -C dist perftracker
rm -rf dist/perftracker
ls -l dist
