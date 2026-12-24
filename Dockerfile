FROM python:3.14-slim AS builder

# python-ldap has no binary wheels, so it is compiled here
RUN apt-get update \
    && apt-get install -y --no-install-recommends gcc libc6-dev libldap2-dev libsasl2-dev \
    && rm -rf /var/lib/apt/lists/*

COPY requirements.txt /tmp/
RUN python -m venv /opt/venv \
    && /opt/venv/bin/pip install --no-cache-dir -r /tmp/requirements.txt


FROM python:3.14-slim AS server

ENV PYTHONDONTWRITEBYTECODE=1 \
    PYTHONUNBUFFERED=1 \
    PROMETHEUS_MULTIPROC_DIR=/tmp/prometheus \
    PATH=/opt/venv/bin:$PATH

RUN apt-get update \
    && apt-get install -y --no-install-recommends libldap2 libsasl2-2 \
    && rm -rf /var/lib/apt/lists/*

COPY --from=builder /opt/venv /opt/venv

WORKDIR /usr/src/app/
COPY . .

# The named volumes mounted here inherit the ownership of these directories.
# /usr/src/app itself is writable because settings.py may create perftracker.log there.
RUN useradd --system --no-create-home perftracker \
    && mkdir -p static /var/perftracker/artifacts /tmp/prometheus \
    && chown perftracker . static /var/perftracker/artifacts /tmp/prometheus

USER perftracker

EXPOSE 8000

# The metrics files of the previous run must not be mixed with the new ones
CMD ["sh", "-c", "rm -f /tmp/prometheus/*.db && exec gunicorn --bind 0.0.0.0:8000 --workers ${GUNICORN_WORKERS:-3} --timeout 120 perftracker_django.wsgi:application"]


# A single container with SQLite to try perftracker: docker build --target demo
FROM server AS demo

USER root
RUN /opt/venv/bin/pip install --no-cache-dir whitenoise~=6.12 \
    && chown perftracker /var/perftracker
USER perftracker

ENV DJANGO_SETTINGS_MODULE=perftracker_django.settings_demo

# The secret key generated here must not get to the image, hence the temporary data directory
RUN PERFTRACKER_DATA_DIR=/tmp/build python manage.py collectstatic --noinput \
    && rm -rf /tmp/build

VOLUME /var/perftracker
CMD ["sh", "compose/demo/run.sh"]


# The last stage is what is built by default
FROM server
