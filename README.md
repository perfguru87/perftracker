# The perftracker

PerfTracker - performance results, comparisons and build to build regression tracking server
for your R&D performance continuous integration (CI):
- Run your tests job in your jenkins/whatever
- use client library to upload job results to perftracker
- manage the jobs, compare tests results and track regressions on the perftracker

Use the [perftracker-client](https://github.com/perfguru87/perftracker-client) to upload your jobs

This is the Python version, 0.5. Version 1.0 is rewritten in Rust and is developed in the branch
[master](https://github.com/perfguru87/perftracker/tree/master).

## Features
Version 0.5.2 (current):
- performance tests jobs uploader
- jobs list view with the status and the progress of running jobs
- job details view
- job tests view
- job tests details
- jobs comparison with tables and charts
- automated regressions
- hardware locking
- home page with what needs attention
- new skin of the UI, next to the classic one
- problems: what people decided about the results of tests
- download of jobs, comparisons and regressions as Excel files
- REST API to read the results and to edit, delete and restore jobs and comparisons
- links to Grafana, with the dashboards that the test suites upload, and the load of the environment of a job from the same metrics
- ...
See [more details](http://www.perftracker.org/server/#Features_set)

## Todo
- authentication/authorisation
- fixtures
- custom screens support
- regressions AI
- integration with JIRA
- ...
See [more details](http://www.perftracker.org/server/#ToDo)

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

## Installation

| Way | You need | Good for |
|---|---|---|
| [Installer](#installer) | Docker | Most users |
| [Manual installation](#manual-installation) | Docker | Own settings before the first start |
| [Demo container](#demo-container) | Docker | A quick look, there is no Grafana and no metrics |
| [From the sources](#from-the-sources) | Docker, git, make | Development |

All of them, except for the demo, start the same stack:

| URL | What | Login |
|---|---|---|
| http://localhost:8033/ | PerfTracker UI | |
| http://localhost:8033/admin/ | PerfTracker admin panel | `admin`, `PERFTRACKER_ADMIN_PASSWORD` from `.env` |
| http://localhost:8032/ or http://localhost:8033/grafana/ | Grafana | `admin`, `GRAFANA_ADMIN_PASSWORD` from `.env` |
| http://localhost:8031/vmui/ | VictoriaMetrics UI, available from the docker host only | |

The first start creates the `.env` file with random passwords. The ports and the other settings are described in the
same file, run `docker compose up -d` after changing them.

**A new installation is available from its own host only**, because anybody who can reach it can read
everything and upload results without a login. To open it to a trusted network set `HTTP_BIND=0.0.0.0` in `.env`.
An installation without `HTTP_BIND` in its `.env` was open to the network before 0.5.0, now it is not.

### Installer

```
curl -fsSL https://github.com/perfguru87/perftracker/releases/download/v0.5.0-alpha.1/install.sh | sh
```

It installs PerfTracker to `~/perftracker`, starts it and prints the URLs. To upgrade, run the command of the new version: it saves the
database and the settings to `~/perftracker/backups`, and keeps `.env`, the data and your changes of the files in `compose`.
`docker-compose.yml` is replaced, so put your changes of it to `docker-compose.override.yml`.

The settings are environment variables of `sh`, they are described at the top of [install.sh](release/install.sh):

```
curl -fsSL https://github.com/perfguru87/perftracker/releases/download/v0.5.0-alpha.1/install.sh | HTTP_BIND=0.0.0.0 HTTP_PORT=80 sh
```

### Manual installation

```
curl -fsSL https://github.com/perfguru87/perftracker/releases/download/v0.5.0-alpha.1/perftracker.tar.gz | tar xz --no-same-owner
cd perftracker
./compose/gen-env.sh     # creates .env, edit it if needed
docker compose up -d
```

To upgrade, back up the database, unpack the new archive over the old one and run `docker compose up -d --force-recreate`.
It overwrites your changes of the files in `compose`, but not `.env`.

### Demo container

```
docker run -d --name perftracker-demo -p 127.0.0.1:8033:8000 -v perftracker-demo:/var/perftracker ghcr.io/perfguru87/perftracker:0.5.0-alpha.1-demo
docker logs perftracker-demo     # shows the password of the admin panel
```

Everything is in one container, and the data is in SQLite, in the volume `perftracker-demo`. It cannot be moved to the
full stack later, so do not use it for the results you need.

### From the sources

```
git clone https://github.com/perfguru87/perftracker.git
cd perftracker
make run
```

It builds the image from the sources, starts everything and prints the URLs. Without `make` do the same with
`./compose/gen-env.sh` (once) and `docker compose up -d --build`.

### Make targets

```
make            # show the available targets
make build      # build the perftracker docker image
make run        # build and start the whole stack in background, print its URLs
make stop       # stop the stack, the data is kept
make status     # show state of the containers
make logs       # follow logs of the perftracker server
make urls       # print URLs of the running stack
make test       # run all tests in docker, does not affect the running stack
make test-server  # only the tests of the server and the REST API
make test-ui      # only the tests of the pages of the new skin
```

The tests of the REST API are in `perftracker/tests/api`, a file for each category: jobs, comparisons, hosts, the runner and so on.
The logs of the server are shown only for the tests that fail.

### What is inside

| Service | Image | Purpose |
|---|---|---|
| `nginx` | nginx 1.30 | Web server: serves static files, proxies to `web` and `grafana` |
| `web` | `ghcr.io/perfguru87/perftracker`, in a git clone built from `Dockerfile` | perftracker server (Python 3.14, gunicorn) |
| `init` | same as `web` | Applies DB migrations, collects static files, creates the `admin` user and exits |
| `db` | PostgreSQL 16 | perftracker database, `localhost:5433` on the docker host |
| `victoriametrics` | VictoriaMetrics | Metrics storage, scrapes the perftracker server every 15 seconds |
| `grafana` | Grafana | Dashboards, comes with the VictoriaMetrics data source and the dashboards from `compose/grafana/dashboards` |

The data is kept in the docker volumes `pgdata`, `artifacts`, `vmdata` and `grafana`.

### Common tasks

```
git pull && make run     # upgrade a git clone, DB migrations are applied automatically
docker compose exec -T db pg_dump -U perftracker_user perftracker_db > backup.sql
```

Django settings (LDAP, etc) are in `compose/perftracker/settings_local.py`, run `docker compose restart web`
after changing them.

Grafana reloads the dashboards in `compose/grafana/dashboards` in about 15 seconds after a change.
`perf-chart.json` and `perf-run.json` are generated: change `compose/grafana/generate.py` and run it, see its first lines.

The dashboards of the product that you test don't belong to this folder, see [Dashboards of the test suites](#dashboards-of-the-test-suites).

If a test has a link with the name `Grafana: this chart by data size` (or `Grafana chart`, the name before perftrackerlib 0.8.0), e.g. `http://localhost:8032/grafana/d/perf-chart?var-run=5cc0b364&var-chart=Reads`,
its chart on the comparison page gets a Grafana icon. The dashboard shows one job (`var-run`), and PerfTracker
adds the comparison to the link (`var-comparison`), so that the user can select another job of it. The jobs also need a link with
`var-run`. The list of comparisons for the filters of Grafana is in the metric `perf_comparison`, from `/metrics/comparisons`.

#### Dashboards of the test suites

A test suite can bring its own Grafana dashboard, with the metrics of the product that it tests. It uploads the JSON of the
dashboard to PerfTracker at every start, and needs no address and no password of Grafana:

```
curl -fsS -X POST -H "Content-Type: application/json" -d @upload.json http://localhost:8033/api/v1.0/1/dashboard/
```

`upload.json` is `{"dashboard": <the JSON of the dashboard, with its own "uid" and "title">}`, up to 1 MB. The job names its
dashboards: `"dashboards": ["my-product"]`. With perftrackerlib 0.12.0 it is one line: `suite.addDashboard("grafana/my-product.json")`.

- PerfTracker keeps the dashboard in its database and puts it into the folder `Test suites` of Grafana. If Grafana has this
  version already, nothing happens. If Grafana was down or has lost the dashboard, the next upload or the next look at a page
  with this dashboard brings it back. A change that you make in Grafana stays until a suite uploads another version.
- The page of a job has links to its dashboards, in `Actions` and in the job details. The links have the variable `run`
  (`var-run`, the label of the metrics of this job) and the time of the job.
- The menu `Grafana` of a comparison has the dashboards of its jobs. If a dashboard has the variable `comparison` too, there is one
  link for all jobs of a saved comparison: its value is a regular expression, use it like `{run=~"${comparison:raw}"}`.
  Other dashboards have a link for each job.
- The latest version wins, for all jobs. The uids `perftracker`, `perf-run`, `perf-chart` and `perf-env` belong to PerfTracker,
  and a dashboard that somebody has made in Grafana is never replaced.
- An administrator can see and delete the dashboards on the admin site, they disappear from Grafana too.

PerfTracker signs in to Grafana as `admin` with `GRAFANA_ADMIN_PASSWORD` from `.env`. If you have changed the password in
Grafana, put the new one into `.env` as `GRAFANA_PASSWORD`. The other settings: `GRAFANA_USER`, `GRAFANA_PUBLIC_URL` (the
address of Grafana for the browsers, `/grafana` on the site of PerfTracker by default) and `GRAFANA_URL` (for the server, empty
turns the feature off). They are in `settings_local.py`: if you have your own one, add the lines `GRAFANA_...` from the new version.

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

A heartbeat can also have the test that runs now: `current_test` with `tag`, and optionally `group`, `category`,
`description`, `cmdline` and `begin`. perftrackerlib sends it on its own for the tests that run with `test.execute()`, for
other tests call `suite.setCurrentTest()`. The page of the job in the new skin shows it with the time since its start.
Without it, the page shows the latest result of the running job.

A running client also sends its new results, so they are visible before the upload of the whole job:
`PATCH /api/v1.0/<project id>/job/<job uuid>` with `{"tests": [...]}`, the same objects as in the upload. The server finds the
tests by `uuid`: it adds the new ones, updates the known ones, and keeps the rest. Only an upload changes everything else and
removes tests.

A running client also sends what its process prints to stdout and stderr:
`POST /api/v1.0/<project id>/job/<job uuid>/output` with `{"first": 5, "chunks": [{"stream": "stdout", "time": "...", "text": "..."}]}`.
A chunk is a piece of one stream, and `first` is the number of the first chunk of the request. The server skips the
chunks that it already has, so a request can be repeated, and answers with `next`, the number of the next chunk to
send. It keeps up to 64 MB of the output of a job, and answers `"full": true` after that. The tab 'Test output' of the page
of the job in the new skin shows the output while the job runs, both streams together or one of them. It reads
`GET /api/v1.0/<project id>/job/<job id>/output/?tail=<chunks>` and then `?after=<number of a chunk>`.
`?download=1` gives the whole output as a text file, and `&stream=stdout` or `&stream=stderr` only one stream.

While a job is running, its charts show the X axis of the whole run, with the points that are ready. PerfTracker takes it from
the last completed job with the same `suite_name` and `cmdline`. To have it in the first run too, add the plan to the JSON of
the job: `"planned_tests": [{"tag": "Reads", "group": "Disk", "categories": ["1 thread", "2 threads"]}]`,
or call `suite.planTests()` of perftrackerlib. When the job ends, its charts show only what was really tested.

To collect metrics from your own hosts, add them (e.g. their node_exporter) to `compose/victoriametrics/scrape.yml`
and run `docker compose restart victoriametrics`.

### New skin, problems and Excel files

The switcher on the top right selects the skin of the UI: `Classic` (the default) or `New`. A cookie keeps the choice.

The new skin has its own pages of jobs, comparisons and hosts, and the page `Problems`:
- charts with zoom and full screen, jobs side by side or against a baseline, the history of a test
- server logs: an artifact of a job with the type `text/plain` or the name `*.log`, up to 1 MB, is a log. The errors in it
  are counted for the job and its tests by the time of their lines, a time without a zone is in UTC
- jobs and comparisons can be deleted from the lists and from their pages, and restored on their pages

A problem is what people decided about the results of some tests: a bug, an expected change or a request to run the tests
again. It has a description, links to issue trackers and a list of tests of jobs.

Jobs, comparisons and regressions can be downloaded as Excel files from their menus, or by adding `?as_xlsx=1` to the
address of their page.

### REST API

The new skin takes the data from these addresses, `<project id>` 0 means all projects where it makes sense:

| Method and address after `/api/v1.0/<project id>/` | What |
|---|---|
| `GET results/?jobs=1,2,3` | All results of the jobs side by side |
| `GET job/<job id>/log/` | The executed tests of a job, the newest first |
| `GET history/?tests=1,2&jobs=3` | Scores of the same tests in the latest jobs of the suite, and in the given jobs |
| `GET job/?q=words` | Jobs that have all the words, also `ids=`, `suite=`, `host=`, `with_logs=1` |
| `PATCH job/<job id>` | Change `title`, `product_name`, `product_ver`, `suite_ver`, `links` or `deleted`, the results are not touched |
| `GET comparison/?job=<job id>` | Comparisons that have the job |
| `PATCH comparison/<id>` | Change `title`, `jobs`, `baseline` or `deleted` |
| `GET problem/`, `POST problem/` | Search and create problems: `status`, `kind`, `search`, `jobs`, `page`, `per_page` |
| `GET problem/<id>`, `PATCH problem/<id>` | A problem: `kind`, `status`, `title`, `description`, `links`, `tests`, `add_tests`, `remove_tests` |
| `GET hw_lock/timeline/` | Hosts and their bookings from the last days to the next ones |

`PATCH` and `POST` of this table take a JSON object with the `Content-Type: application/json`, and `deleted: false` restores
a deleted job or comparison.

### Production notes

- The stack serves plain HTTP. Terminate TLS in front of it and set `CSRF_TRUSTED_ORIGINS=https://your.host` in
  `.env`, otherwise the admin panel login is rejected
- Set `ALLOWED_HOSTS` to the real host name(s)
- The `perftracker` container gets at most 1 CPU and 2 GB of memory, so that it does not disturb tests on the same computer.
  For a server with many users set `PERFTRACKER_CPUS`, `PERFTRACKER_MEMORY` and `GUNICORN_WORKERS` in `.env`
- Editing and deleting of jobs, comparisons, problems and artifacts needs a login. Everything else does not: anybody who can
  reach the server can view the results, upload new ones, also over an existing job or artifact if they know its uuid, and
  create comparisons and problems. So do not expose the server to the internet
- A script signs in with `POST /api/v1.0/auth` and `{"action": "login", "encoded_email": "<base64>", "encoded_password": "<base64>"}`,
  then sends the cookies of the answer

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

HTML artifacts open in a browser sandbox: their scripts work, but have no access to PerfTracker, cookies and local storage.

To enable artifacts management add to the settings_local.py:

 ARTIFACTS_STORAGE_DIR = '/var/perftracker/pt-artifact'

A compressed artifact is unpacked when somebody opens it. The download stops at 1 GB, to change the limit (in bytes) set:

 ARTIFACTS_MAX_UNPACKED_SIZE = 1073741824

A suite can attach the logs of the tested server and of the load tool to every test. The page of a job shows them in the
sidebar of a result, as "Server logs" and "Client logs". These logs are stored for 90 days, then the server deletes them
when new logs come. To change the time (in days) set:

 ARTIFACTS_LOG_TTL_DAYS = 90

To delete the expired logs at any time, for example from cron, run:

 python3.13 ./manage.py pt_artifacts_gc

Tune the max allowed upload file size in the settings_local.py:

 DATA_UPLOAD_MAX_MEMORY_SIZE = 104857600
 MAX_UPLOAD_SIZE = 104857600

If you want to run Perftracker in production mode (behind apache or nginx), then configure static files routes
and disable debug mode:

 DEBUG = False

Note: if you set 'DEBUG = False' Django won't handle static files for you any more, your production web server
(Apache or something) should take care of that: set STATIC_ROOT, run 'python ./manage.py collectstatic' and serve
that directory as /static/. See compose/nginx/perftracker.conf for an example

## Publishing a release

A pushed tag `v*` starts [release.yml](.github/workflows/release.yml). It runs the tests, publishes the images for amd64 and
arm64 to `ghcr.io/perfguru87/perftracker` (`<version>` and `<version>-demo`), and creates the GitHub release
with `install.sh` and `perftracker.tar.gz`. It needs no secrets.

```
# set __pt_version__ in perftracker/__init__.py and all versions in this file, commit and push them, then
git tag v0.5.0
git push origin v0.5.0
```

The tag must be `v` and `__pt_version__`, otherwise the workflow fails. A release of 0.5 never becomes the latest one:
the latest release, and the images `latest` and `demo`, are of 1.0.

Only once, after the first release: GitHub creates the package as private, so make it public. Open the package on the
page of the repository owner, then `Package settings` - `Change visibility` - `Public`. Until then the installation fails with
`denied` or `unauthorized`.

A fork publishes to its own `ghcr.io/<owner>/<repository>`, and its installer uses these images.
To look at the files of a release without publishing them, run `release/make-bundle.sh 0.5.0` and see `dist`.
