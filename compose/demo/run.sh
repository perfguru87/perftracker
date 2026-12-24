#!/bin/sh
# Starts the demo image, see the stage 'demo' in Dockerfile
set -e

mkdir -p /var/perftracker/artifacts
python manage.py migrate --noinput -v 0

# The admin user is created on the first start only
if [ ! -e /var/perftracker/admin_created ]; then
    password=${PERFTRACKER_ADMIN_PASSWORD:-$(python -c 'import secrets; print(secrets.token_urlsafe(12))')}
    DJANGO_SUPERUSER_PASSWORD=$password python manage.py createsuperuser --noinput \
        --username admin --email admin@perftracker.org -v 0
    touch /var/perftracker/admin_created
    [ -n "$PERFTRACKER_ADMIN_PASSWORD" ] || echo "Admin panel: /admin/, user 'admin', password '$password'"
fi

echo "PerfTracker demo is ready on the port you published, e.g. http://localhost:8033/"

# SQLite allows one writer at a time, so one process is enough
rm -f /tmp/prometheus/*.db
exec gunicorn --bind 0.0.0.0:8000 --workers 1 --threads 8 --no-control-socket --timeout 120 perftracker_django.wsgi:application
