# The perftracker

PerfTracker - performance results, comparisons and build to build regression tracking server
for your R&D performance continuous integration (CI):
- Run your tests job in your jenkins/whatever
- use client library to upload job results to perftracker
- manage the jobs, compare tests results and track regressions on the perftracker

Use the [perftracker-client](https://github.com/perfguru87/perftracker-client) to upload your jobs

## Features
Version 0.4.7 (current):
- performance tests jobs uploader
- jobs list view
- job details view
- job tests view
- job tests details
- jobs comparison with tables and charts
- automated regressions
- hardware locking
- ...
See [more deatils](http://www.perftracker.org/server/#Features_set)

## Todo
- authentication/authorisation
- fixtures
- custom screens support
- regressions AI
- integration with JIRA
- ...
See [more deatils](http://www.perftracker.org/server/#ToDo)

## Versions convention
Versions before 1.0 are considered as early alpha and will not guarantee upgrade from each other

Versions after 1.0 will guarantee backward compatibility and upgrade steps

Primary criteria for version 1.0 are:
- REST API documentation
- email notifications about newly detected regressions/improvements
- integration with JIRA
- CPU/RAM usage chart from Prometheus on the hosts view
- Change SSH login message on a host when it is locked

## Requirements

- Docker with Docker Compose v2 to run the whole stack, or
- Python 3.12+ (3.14 is recommended) to run the server on its own. It uses Django 5.2 LTS
- PostgreSQL 14+ (16 is recommended) or SQLite

## Quick start with Docker Compose

```
git clone https://github.com/perfguru87/perftracker.git
cd perftracker
make run
```

It builds and starts everything, and prints the URLs:

| URL | What | Login |
|---|---|---|
| http://localhost:8033/ | PerfTracker UI | |
| http://localhost:8033/admin/ | PerfTracker admin panel | `admin`, `PERFTRACKER_ADMIN_PASSWORD` from `.env` |
| http://localhost:8032/ or http://localhost:8033/grafana/ | Grafana | `admin`, `GRAFANA_ADMIN_PASSWORD` from `.env` |
| http://localhost:8031/vmui/ | VictoriaMetrics UI, available from the docker host only | |

The first run creates the `.env` file with random passwords. To change the ports set `HTTP_PORT`, `GRAFANA_PORT` and
`VICTORIAMETRICS_PORT` there, the other settings are described in the same file.

Without `make` do the same with `./compose/gen-env.sh` (once) and `docker compose up -d --build`.

### Make targets

```
make            # show the available targets
make build      # build the perftracker docker image
make run        # build and start the whole stack in background, print its URLs
make stop       # stop the stack, the data is kept
make status     # show state of the containers
make logs       # follow logs of the perftracker server
make urls       # print URLs of the running stack
make test       # run the tests in docker, does not affect the running stack
```

### What is inside

| Service | Image | Purpose |
|---|---|---|
| `nginx` | nginx 1.30 | Web server: serves static files, proxies to `web` and `grafana` |
| `web` | built from `Dockerfile` | perftracker server (Python 3.14, gunicorn) |
| `init` | same as `web` | Applies DB migrations, collects static files, creates the `admin` user and exits |
| `db` | PostgreSQL 16 | perftracker database, `localhost:5433` on the docker host |
| `victoriametrics` | VictoriaMetrics | Metrics storage, scrapes the perftracker server every 15 seconds |
| `grafana` | Grafana | Dashboards, comes with the VictoriaMetrics data source and the dashboards from `compose/grafana/dashboards` |

The data is kept in the docker volumes `pgdata`, `artifacts`, `vmdata` and `grafana`.

### Common tasks

```
git pull && make run     # upgrade, DB migrations are applied automatically
docker compose exec -T db pg_dump -U perftracker_user perftracker_db > backup.sql
```

Django settings (LDAP, etc) are in `compose/perftracker/settings_local.py`, run `docker compose restart web`
after changing them.

Grafana reloads the dashboards in `compose/grafana/dashboards` in about 15 seconds after a change.

If a test has a link with the name `Grafana chart`, e.g. `http://localhost:8032/grafana/d/perf-chart?var-run=5cc0b364&var-chart=Reads`,
its chart on the comparison page gets a Grafana icon. The dashboard shows one job (`var-run`), and PerfTracker
adds the comparison to the link (`var-comparison`), so that the user can select another job of it. The jobs also need a link with
`var-run`. The list of comparisons for the filters of Grafana is in the metric `perf_comparison`, from `/metrics/comparisons`.

A test suite can register its host on the page 'Test Infrastructure': `POST /api/v1.0/<project id>/hw_farm/` with a JSON that has `hw_uuid`, `name`,
`hostname` and optionally `os`, `vendor`, `model`, `cpus_count`, `cpu_info`, `ram_gb`, `storage_tb`. Like the upload of a job, it needs no login.
A job refers to this host if its environment node has the same `hw_uuid`.

The page 'Home' shows what needs attention: jobs that crashed, hang or have errors, regressions with degraded tests, and
overdue locks of hosts. If a job was run several times (the same suite and title), only its latest run of the last 7 days counts,
so a successful run removes it from the list.

The column 'Status' of the page 'Jobs' shows which jobs are running, their progress and the remaining time. The client sends
`POST /api/v1.0/<project id>/job/<job uuid>/heartbeat` every 5 seconds with a JSON that has `session` (a random UUID of this run),
`status` (`RUNNING`, `COMPLETED`, `ABORTED` or `CANCELLED`), `title` and optionally `status_msg`, `progress_done`, `progress_total`,
`eta` (seconds). The first heartbeat creates the job. A running job without heartbeats for 15 seconds is shown as stale. A job of a
client that does not send them is shown as completed.

A running client also sends its new results, so they are visible before the upload of the whole job:
`PATCH /api/v1.0/<project id>/job/<job uuid>` with `{"tests": [...]}`, the same objects as in the upload. The server finds the
tests by `uuid`: it adds the new ones, updates the known ones, and keeps the rest. Only an upload changes everything else and
removes tests.

While a job is running, its charts show the X axis of the whole run, with the points that are ready. PerfTracker takes it from
the last completed job with the same `suite_name` and `cmdline`. To have it in the first run too, add the plan to the JSON of
the job: `"planned_tests": [{"tag": "Reads", "group": "Disk", "categories": ["1 thread", "2 threads"]}]`,
or call `suite.planTests()` of perftrackerlib. When the job ends, its charts show only what was really tested.

To collect metrics from your own hosts, add them (e.g. their node_exporter) to `compose/victoriametrics/scrape.yml`
and run `docker compose restart victoriametrics`.

### Production notes

- The stack serves plain HTTP. Terminate TLS in front of it and set `CSRF_TRUSTED_ORIGINS=https://your.host` in
  `.env`, otherwise the admin panel login is rejected
- Set `ALLOWED_HOSTS` to the real host name(s)
- Jobs upload and viewing do not require authentication, so do not expose the server to the internet

### Upgrading from the previous docker-compose.yml

- The UI has moved from port 80 to 8033. Set `HTTP_PORT=80` in `.env` to keep the old address
- The database volume is reused, and it keeps its old password: set `POSTGRES_PASSWORD=perftracker_password` in `.env`.
  The admin panel password does not change either
- The PostgreSQL version was not pinned before. If `db` complains about incompatible database files, the volume was
  created by another major version: dump it with that version and restore into 16
- Artifacts used to be stored inside the container. Copy them out **before** the upgrade:
  `docker cp perftracker_backend:/usr/src/app/perftracker/artifacts ./artifacts-backup`, and back after it:
  `docker cp ./artifacts-backup/. perftracker_backend:/var/perftracker/artifacts/` followed by
  `docker compose exec -u root web chown -R perftracker /var/perftracker/artifacts`

## Installation without Docker

### Install system packages

They are needed to build `python-ldap`.

Debian/Ubuntu:
```
sudo apt-get install python3-venv python3-dev gcc libldap2-dev libsasl2-dev
```

RHEL/Fedora:
```
sudo dnf install python3-devel gcc openldap-devel cyrus-sasl-devel
```

MacOS: the Xcode command line tools are enough
```
xcode-select --install
```

### Install Django and other requirements

```
python3 -m venv .venv
. .venv/bin/activate
pip install -r requirements.txt
```

### Connecting to a database
By default django uses the sqlite database, but you can define the connection to your database in the perftracker_django/settings_local.py file:
```
cat >> perftracker_django/settings_local.py << EOD
DATABASES = {
    'default': {
        'ENGINE': 'django.db.backends.postgresql',
        'NAME': 'pt',
        'USER': 'pt',
        'PASSWORD': 'my secret password',
        'HOST': '127.0.0.1',
        'PORT': '5432',
    }
}
EOD
```

NOTE: please refer to Django [documentation](https://docs.djangoproject.com/en/5.2/ref/databases/) to see which databases are supported

### Create DB schema (apply migrations)
```
python ./manage.py migrate
```

### Create Django admin panel superuser

```
python ./manage.py createsuperuser
```

### Authenticate via Active Directory
In order to use AD `settings_local.py` should contain the following:
```python
import ldap
from django_auth_ldap.config import LDAPSearch

AUTH_LDAP_SERVER_URI = "ldap://ldap.example.com"
AUTH_LDAP_BIND_DN = "username"
AUTH_LDAP_BIND_PASSWORD = "password"
AUTH_LDAP_USER_SEARCH = LDAPSearch(
                        "ou=users,dc=example,dc=com",
                        ldap.SCOPE_SUBTREE,
                        "(uid=%(user)s)")
```
For more information please refer to [documentation](https://django-auth-ldap.readthedocs.io/en/latest/authentication.html).

## Running the server

For development:
```
python ./manage.py runserver 0.0.0.0:8000
```

In production use gunicorn behind a web server, see also the [Perftracker Configuration](#perftracker-configuration):
```
gunicorn --bind 127.0.0.1:8000 --workers 3 --timeout 120 perftracker_django.wsgi:application
```

The server exposes its own metrics in the Prometheus format at `/metrics`, close this URL on the web server if it is public.

## Managing the contents

### Managing the projects

You can add several projects which will be displayed as dropdown list in the menu then. To add/modify/delete the projects go to:
$PERF_TRACKER_URL/admin/perftracker/projectmodel/

### Managing the hardware farm

You can add your hardware fleet and specify in which projects it is used:
$PERF_TRACKER_URL/admin/perftracker/hwfarmnodemodel/

So then you will be able to manage hardware locking on the 'Test Infrastructure' tab

### Configuring the hardware lock types

Perftracker lets you mark the hosts as locked. You can configure needed lock types in the admin panel:
$PERF_TRACKER_URL/admin/perftracker/hwfarmnodelocktypemodel/

For example it can be useful to have the types like: Under maintenance; Autotest; Manual test; Permanent assignment; etc

### Managing the regressions

1. Create a regression in Django admin panel with a TAGNAME:
$PERF_TRACKER_URL/admin/perftracker/regressionmodel/

2. Use --pt-regression-tag TAGNAME (or ptSuite(regression_name=TAGNAME, ...) in the perftracker client

### Managing custom screens

TODO

## Release Notes

See [http://www.perftracker.org/server/#Release_Notes](http://www.perftracker.org/server/#Release_Notes)
See [http://www.perftracker.org/server/#ToDo](http://www.perftracker.org/server/#ToDo)

# Perftracker Configuration

There are two configuration files:
- perftracker_django/settings.py - standard
- perftracker_django/settings_local.py - custom settings file

To keep the 'git' diff empty it's recommended to create and maintain all the custom parameters such as timezone
or artifacts storage location in the perftracker_django/settings_local.py file

## Timezone

Add to the settings_local.py:
TIME_ZONE = 'Europe/London'

## Artifacts storage

Perftracker can be configured to support artifacts (binary/text files) storage. It can be useful to store
logs or any arbitrary files and link them to the jobs or tests. Single artifact can be linked to multiple
tests or jobs and vice versa

To enable artifacts management add to the settings_local.py:

 ARTIFACTS_STORAGE_DIR = '/var/perftracker/pt-artifact'

Tune the max allowed upload file size in the settings_local.py:

 DATA_UPLOAD_MAX_MEMORY_SIZE = 104857600
 MAX_UPLOAD_SIZE = 104857600

If you want to run Perftracker in production mode (behind apache or nginx), then configure static files routes
and disable debug mode:

 DEBUG = False

Note: if you set 'DEBUG = False' Django won't handle static files for you any more, your production web server
(Apache or something) should take care of that: set STATIC_ROOT, run 'python ./manage.py collectstatic' and serve
that directory as /static/. See compose/nginx/perftracker.conf for an example
