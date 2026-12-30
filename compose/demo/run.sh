#!/bin/sh
# Starts the demo image, see the stage 'demo' in Dockerfile. The files in the volume are the ones of the demo of 0.5
set -e

data=${PERFTRACKER_DATA_DIR:-/var/perftracker}
random() { od -An -N"$1" -tx1 /dev/urandom | tr -d ' \n'; }

mkdir -p "$data/artifacts"
# Every installation has its own key, it is generated on the first start
[ -s "$data/secret_key" ] || (umask 077; random 32 > "$data/secret_key")
SECRET_KEY=${SECRET_KEY:-$(cat "$data/secret_key")}
DATABASE_FILE=$data/db.sqlite3
ARTIFACTS_DIR=$data/artifacts
APP__LOGGING__DEFAULT__CONSOLE_LEVEL=${APP__LOGGING__DEFAULT__CONSOLE_LEVEL:-error}
export SECRET_KEY DATABASE_FILE ARTIFACTS_DIR APP__LOGGING__DEFAULT__CONSOLE_LEVEL

# A command for the running demo: docker exec -it perftracker-demo sh compose/demo/run.sh changepassword admin
[ $# -eq 0 ] || exec perftracker-server "$@"

perftracker-server migrate --noinput > /dev/null

# The admin user is created on the first start only
if [ ! -e "$data/admin_created" ]; then
    password=${PERFTRACKER_ADMIN_PASSWORD:-$(random 8)}
    DJANGO_SUPERUSER_PASSWORD=$password perftracker-server createsuperuser --noinput \
        --username admin --email admin@perftracker.org
    touch "$data/admin_created"
    # Without users the admin panel needs no password
    [ "$USERS" != true ] || [ -n "$PERFTRACKER_ADMIN_PASSWORD" ] || echo "Admin panel: /admin/, user 'admin', password '$password'"
fi

echo "PerfTracker demo is ready on the port you published, e.g. http://localhost:8033/"
exec perftracker-server runserver 0.0.0.0:8000
