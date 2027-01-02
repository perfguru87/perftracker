# The perftracker

PerfTracker - performance results, comparisons and build to build regression tracking server
for your R&D performance continuous integration (CI):
- Run your tests job in your jenkins/whatever
- use client library to upload job results to perftracker
- manage the jobs, compare tests results and track regressions on the perftracker

**New here?** The [guide](tutorial/README.md) explains the main ideas in simple words: [the first run](tutorial/README.md#your-first-run), how to read
[a job](tutorial/README.md#the-page-of-a-job) and [a chart](tutorial/README.md#how-to-read-a-chart), and how to write [your own suite](tutorial/README.md#a-complete-example).
This file is about the server: its installation, its settings and its development. The formats of the uploads are in [docs](docs/suite-api.md).

Use the [perftracker-client](https://github.com/perfguru87/perftracker-client) to upload your jobs

**Version 1.0 is rewritten in Rust**, on top of [gears-rust](https://github.com/constructorfabric/gears-rust). It has the same
REST API, database and Docker installation as 0.5, so the clients do not change, see [Upgrading from 0.5](#upgrading-from-05).
The Python version continues in the branch [0.5.x](https://github.com/perfguru87/perftracker/tree/0.5.x).

## Features
Version 1.0.0-alpha.24 (current):
- performance tests jobs uploader
- jobs list view with the status and the progress of running jobs, in a table of their own, and their number in the menu; the jobs that wait for a lock of a computer or of a suite are in a table of their own too
- popups about the jobs that have ended, in the top right corner of every page, until a click on them
- job details view
- job tests view
- job tests details
- jobs comparison with tables and charts, and a table of the differences of the jobs: status, errors, product, suite, profile. The menu `Actions` has the views
- automated regressions
- hardware locking
- home page with what needs attention, and the jobs of the last days on each host
- verdicts of jobs, comparisons and suites: what is a problem, is it new or typical, and is it more than the usual difference between runs
- a summary of a job: a row for each test, with its answers about the test environment, background load, the load client, errors, more data, more workers, connections and noise, and all its expectations next to the real data
- a warning if a limit holds the product back: a container is at its CPU, memory or disk limit while the computer around it has much left
- problems: what people decided about the results of tests
- notes about a suite, a job or a test, from people, AI models and the suites themselves
- the three things about where a job ran, each on the page of the job: the environment (computers, containers, limits), the deployment (the parts of the product, their instances and modes) and the configuration (the settings of each part, as PostgreSQL or the server itself). A comparison tells what differs in each of them
- export of a job as one file with its results, logs, output, metrics and Grafana dashboards, and import of it on another PerfTracker
- download of jobs, comparisons and regressions as Excel files
- REST API to read the results and to edit, delete and restore jobs and comparisons
- MCP server for AI assistants, with all of the REST API
- `pt-bench`, a benchmark of the computer, virtual machine or container where it runs: CPU, memory, operating system and storage, with 1 and 32 workers. It is a program, a command of the server and a REST API, and it can upload its results as a job
- a [guide for newcomers](tutorial/README.md), with examples of code and charts. It is also on the site: the button `?` in the right top corner of each page
- admin panel, and optional users with a login, also via Active Directory
- links to Grafana, with the dashboards that the test suites upload
- ...
See [more details](http://www.perftracker.org/server/#Features_set)

## Todo
- authorisation
- fixtures
- custom screens support
- regressions AI
- integration with JIRA
- more than one tenant
- ...
See [more details](http://www.perftracker.org/server/#ToDo)

## Versions convention
The versions like 1.0.0-alpha.24 are for a trial, make a backup of the database before an upgrade

Versions after 1.0 will guarantee backward compatibility and upgrade steps

## Requirements

- Docker with Docker Compose v2 to run the whole stack, or
- Rust 1.95.0 and `protoc` and `cmake` to build and run the server on its own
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
| http://localhost:8033/admin/ | PerfTracker admin panel | Not needed. With [users](#users): `admin`, `PERFTRACKER_ADMIN_PASSWORD` from `.env` |
| http://localhost:8032/ or http://localhost:8033/grafana/ | Grafana | Not needed to view. To change something: `admin`, `GRAFANA_ADMIN_PASSWORD` from `.env` |
| http://localhost:8031/vmui/ | VictoriaMetrics UI, available from the docker host only | |

The first start creates the `.env` file with random passwords. The ports and the other settings are described in the
same file, run `docker compose up -d` after changing them.

**A new installation is available from its own host only**, because anybody who can reach it can read
and change everything without a login. To open it to a trusted network set `HTTP_BIND=0.0.0.0` in `.env`, and `USERS=true` if edits must
need a login, see [Users](#users).

### Installer

```
curl -fsSL https://github.com/perfguru87/perftracker/releases/latest/download/install.sh | sh
```

It installs PerfTracker to `~/perftracker`, starts it and prints the URLs. Run the same command to upgrade: it saves the
database and the settings to `~/perftracker/backups`, and keeps `.env`, the data and your changes of the files in `compose`.
`docker-compose.yml` is replaced, so put your changes of it to `docker-compose.override.yml`.

The settings are environment variables of `sh`, they are described at the top of [install.sh](release/install.sh):

```
curl -fsSL https://github.com/perfguru87/perftracker/releases/latest/download/install.sh | HTTP_BIND=0.0.0.0 HTTP_PORT=80 sh
```

### Manual installation

```
curl -fsSL https://github.com/perfguru87/perftracker/releases/latest/download/perftracker.tar.gz | tar xz --no-same-owner
cd perftracker
./compose/gen-env.sh     # creates .env, edit it if needed
docker compose up -d
```

To upgrade, back up the database, unpack the new archive over the old one and run `docker compose up -d --force-recreate`.
It overwrites your changes of the files in `compose`, but not `.env`.

### Demo container

```
docker run -d --name perftracker-demo -p 127.0.0.1:8033:8000 -v perftracker-demo:/var/perftracker ghcr.io/perfguru87/perftracker:demo
docker logs perftracker-demo     # shows the password of the admin panel
```

Everything is in one container, and the data is in SQLite, in the volume `perftracker-demo`. Only the commands
`dumpdata` and `loaddata` can move it to the full stack later, so do not use it for the results you need.

### From the sources

```
git clone https://github.com/perfguru87/perftracker.git
cd perftracker
make run
```

It builds the image from the sources, starts everything and prints the URLs. The first build compiles all dependencies, so it
takes much longer than the next ones. Without `make` do the same with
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
make test-ui      # only the tests of the pages of the UI
```

The performance tests, up to 1M jobs, are in [tests/perf](tests/perf/README.md).

### What is inside

| Service | Image | Purpose |
|---|---|---|
| `nginx` | nginx 1.30 | Web server: serves static files, proxies to `web` and `grafana` |
| `web` | `ghcr.io/perfguru87/perftracker`, in a git clone built from `Dockerfile` | perftracker server (Rust) |
| `init` | same as `web` | Applies DB migrations, collects static files, creates the `admin` user and exits |
| `db` | PostgreSQL 16 | perftracker database, `localhost:5433` on the docker host |
| `victoriametrics` | VictoriaMetrics | Metrics storage, scrapes the perftracker server every 15 seconds |
| `grafana` | Grafana | Dashboards, comes with the VictoriaMetrics data source and the dashboards from `compose/grafana/dashboards` |

The data is kept in the docker volumes `pgdata`, `artifacts`, `vmdata` and `grafana`.

### Upgrading from 0.5

The installer and `git pull && make run` upgrade an installation of 0.5 with its data, users and passwords.

- **Make a backup first**, see [Common tasks](#common-tasks). The installer makes it on its own. The first start adds the column
  `tenant_id` to the tables of PerfTracker
- `compose/perftracker/settings_local.py` is not used any more. Copy your settings to `.env`: the login via
  [Active Directory](#login-via-active-directory) is there now, see also [Configuration](#configuration). If `git pull` stops because
  of your changes in this file, save a copy and run `git checkout compose/perftracker/settings_local.py`
- `GUNICORN_WORKERS` is not needed, one process uses all CPUs that the container has
- The classic skin of the UI is gone, the new one is the only one
- `python manage.py <command>` is `perftracker-server <command>` now, see [Commands](#commands)
- 0.5.0-alpha.1 works with the upgraded database too, so it is possible to go back. The backup is needed only if something is wrong with
  the data
- From a version before 0.5 upgrade to 0.5 first, its README has the steps

### Common tasks

```
git pull && make run     # upgrade a git clone, DB migrations are applied automatically
docker compose exec -T db pg_dump -U perftracker_user perftracker_db > backup.sql
docker compose exec web perftracker-server changepassword admin
docker compose exec web perftracker-server check --deploy --database     # looks for problems in the settings and the database
```

Grafana reloads the dashboards in `compose/grafana/dashboards` in about 15 seconds after a change.
`perf-run.json`, `perf-results.json` and `perf-chart.json` are generated: change `compose/grafana/generate.py` and run it, see its first lines.

The dashboards of the product that you test don't belong to this folder: a test suite [brings them](tutorial/README.md#metrics-and-grafana).
PerfTracker signs in to Grafana as `admin` with `GRAFANA_ADMIN_PASSWORD` from `.env`. If you have changed the password in
Grafana, put the new one into `.env` as `GRAFANA_PASSWORD`. The other settings are in [Configuration](#configuration).

To collect metrics from your own hosts, add them (e.g. their node_exporter) to `compose/victoriametrics/scrape.yml`
and run `docker compose restart victoriametrics`.

### Moving a job to another PerfTracker

`Export…` in the menu `Actions` of a job makes a `*.zip` file, and `Import` on the list of jobs of another PerfTracker reads it. So
two people can share results without a common server.

- The file has the results, the logs of the client and of the server, the output of the suite, the attached files, the metrics of
  the run from VictoriaMetrics and the dashboards of the suite. The dialog shows the size of each part, and any of them but
  the results can be left out. `Import` also takes a `*.json` file with results only.
- The limit is 4 GB, `transfer_max_size` in `config/perftracker.yaml`. The file waits for a download for an hour, in the temporary
  folder of the server.
- The links to Grafana open the Grafana of the server with the import. An imported dashboard is a copy with its own uid, like
  `my-product-5cc0b364`, so it does not replace the version that a suite uses there. The server keeps only the latest
  version of each dashboard, so the file has that one, also for an old job.
- VictoriaMetrics drops metrics older than its retention period, 90 days without `VICTORIAMETRICS_RETENTION`.
- If the server already has the job, it asks before it replaces the results. An import that is repeated adds what is missing.
- The logs and the output can have names of hosts and passwords: check them before you send the file.

### Problems, logs and Excel files

- charts with zoom and full screen, jobs side by side or against a baseline, the history of a test
- server logs: an artifact of a job with the type `text/plain` or the name `*.log`, up to 1 MB, is a log. The errors in it
  are counted for the job and its tests by the time of their lines, a time without a zone is in UTC
- jobs and comparisons can be deleted from the lists and from their pages, and restored on their pages

A problem is [what people decided](tutorial/README.md#what-to-do-with-a-problem) about the results of some tests. It has a description, links to issue
trackers and a list of tests of jobs.

Jobs, comparisons and regressions can be downloaded as Excel files from their menus, or by adding `?as_xlsx=1` to the
address of their page.

### Test suites and the REST API

- To write a suite, read the [guide](tutorial/README.md#a-complete-example). perftracker-lib sends everything that PerfTracker needs
- Each PerfTracker has the reference of its REST API at `/docs`, and the guide has [examples](tutorial/README.md#examples)
- To write your own client, or to know the exact rules of the verdicts, see [How a test suite talks to PerfTracker](docs/suite-api.md)

### MCP, for AI assistants

The server speaks the [Model Context Protocol](https://modelcontextprotocol.io) at `/mcp` (Streamable HTTP). The guide tells
[how to connect an assistant](tutorial/README.md#connect-your-assistant), [what you can ask](tutorial/README.md#what-you-can-ask), and what [the tools](tutorial/README.md#the-tools) do. This
repository has `.mcp.json`, `.cursor/mcp.json` and `.codex/config.toml` for the server on `localhost:8033`: an assistant that starts here
finds it, and asks you before the first use.

The tools can use everything in the REST API, only the login and files with raw bytes are not available. The addresses by which
[programs find the server](tutorial/README.md#how-programs-find-it) are public, even when `allow_anonymous` is off, and have no data. The server supports the
versions of the protocol from `2024-11-05` to `2026-07-28`.

Without [users](#users), which is the default, an assistant can use all the tools at once. With `USERS=true` reading works as in the REST API:
without a user, if `allow_anonymous` is on. The tools that change something (`create_problem`, `add_note`, `pause_job`, `resume_job`, `stop_job`,
`change_api`) need a token then. Add it to `static-authn-plugin` in `config/perftracker.yaml`:

```yaml
tokens:
  - token: "<a long random text>"
    identity:
      subject_id: "<any uuid, it is shown as the user>"
      subject_tenant_id: "00000000-df51-5b42-9538-d2b56b7ee953"
      token_scopes: ["*"]
```

Then [give it to the client](tutorial/README.md#tools-that-change-something). The assistant sees and may do only what the API allows to this token.

### pt-bench, the benchmark of an environment

`pt-bench` measures the place where it runs: a computer, a virtual machine or a container, with its operating system. It
works on Linux, macOS and Windows. Later it will measure other things too, a database or a REST API server: the option
`--target` is for that, and `environment` is the only target now.

First it listens to the background noise: what the other programs do with the CPUs and the disks, and how much the time of
the same work jumps. A busy environment gives lower scores, and the report says so. Then it runs every test with 1 worker
and with 32 workers (`-w` sets other numbers), and reports each score, the speedup, and the weighted geometric mean of each group:

| Group | Tests | Workers by default |
|---|---|---|
| `cpu` | a loop of register operations, gzip, a mix of records, strings and branches, Blowfish, RSA-2048 with the public and with the private key, MD5, SHA-256, parsing of JSON. The data that a test reads again and again fits into the cache of one core, so the tests measure the CPU and not the memory | 1 and 32 |
| `memory` | copies of blocks of 4 KiB, 1 MiB and 32 MiB, random reads and writes in 512 MiB | 1 and 32 |
| `os` | map and unmap of memory, allocations, a ping-pong of two threads over TCP and over pipes, page faults, calls into the kernel, creation and removal of small files | 1 and 32 |
| `storage` | random reads and writes of 4 KiB, sequential reads and writes of 1 MiB, sequential reads after random writes, writes that are made durable one by one. All of them go past the cache of the system | 1 and 32 |

```
pt-bench                                   # everything, about 5 minutes
pt-bench --quick                           # a short run to try, its scores are less exact
pt-bench -g cpu,memory -w 1,4,16 -t 10 -i 3   # two groups, three numbers of workers, 10 seconds, 3 times each
pt-bench -e gzip,rsa-decrypt               # only these tests
pt-bench -g storage -d /mnt/data --storage-size 16G   # the storage where /mnt/data is
pt-bench noise                             # only listen to the background noise
pt-bench list                              # the groups and the tests
pt-bench info                              # the environment
pt-bench version                           # the versions of the benchmark and of its algorithms
pt-bench -f json -o report.json            # also csv, and perftracker: a job for the upload
```

`cargo build --release -p pt-bench` builds the program from the sources, as `target/release/pt-bench`. It needs only Rust
and a C compiler, and it is one file that can be copied to a computer with the same system.

`pt-bench --help` has all options. The report goes to the standard output while the tests run. This one is from a laptop
with other programs open, and the report says what that means:

```
pt-bench 1.0.0-alpha.24 (benchmark 1.0, aarch64-apple-darwin, rustc 1.95.0 (59807616e 2026-04-14))

ENVIRONMENT
  Host          bench-host
  System        macOS 15.5 Sequoia, kernel 24.5.0
  CPU           Apple M4 Max, 16 logical CPUs, 16 cores, arm64
  Memory        128.0 GiB, 116.9 GiB free, 0.0 GiB of swap
  Kind          no hypervisor or container was found
  Work folder   /tmp/pt-bench-65168-1d7e1c20 (apfs, 10.1 GiB free)

BACKGROUND NOISE, 5 s
     CPUs busy    disks read   disks write
        13.2 %     0.2 MiB/s     4.6 MiB/s
        22.1 %     2.9 MiB/s     1.3 MiB/s
        21.7 %     3.2 MiB/s     1.3 MiB/s
        17.3 %     0.0 MiB/s    14.3 MiB/s
        14.6 %     0.0 MiB/s     0.8 MiB/s
  Jitter of the CPU time 9.1 %, load average 10.70 7.62 10.16
  Most active: browser 63 %, chat 17 %, virtual machine 7 %
  The environment is NOISY, the scores can be lower than they should be:
    - other programs use 17.8 % of the CPUs, that is 2.8 of 16
    - other programs read and write 5.7 MiB/s on the disks
    - the same work takes 9.1 % longer on average than at its best time

CPU                                                                        1 thread      32 threads   speedup
  spin              loop of register operations          M iter/s             708.1            8664    x12.24
  gzip              gzip -9 of 16 MiB of text            MiB/s                41.91           527.2    x12.58
  intmix            records, strings and branches        M steps/s            59.41           779.8    x13.13
  blowfish          Blowfish-CBC, a new key per 4 KiB    MiB/s                78.19            1037    x13.26
  rsa-encrypt       RSA-2048, public key operation       K ops/s              31.59           359.2    x11.37
  rsa-decrypt       RSA-2048, private key operation      ops/s                 1634           17415    x10.66
  md5               MD5 of 64 KiB blocks                 MiB/s                800.8           10524    x13.14
  sha256            SHA-256 of 64 KiB blocks             MiB/s                 2460           32251    x13.11
  json              parsing of a 64 KiB JSON document    MiB/s                687.9            8262    x12.01

MEMORY                                                                     1 thread      32 threads   speedup
  copy-4k           copy of 4 KiB blocks                 GiB/s                96.31            1014    x10.52
  copy-1m           copy of 1 MiB blocks                 GiB/s                77.79           262.8    x3.378
  copy-32m          copy of 32 MiB blocks                GiB/s                65.58           163.9    x2.499
  random-access     random reads and writes in 512 MiB   M ops/s              198.0            1657    x8.370

OPERATING SYSTEM                                                           1 thread      32 threads   speedup
  map               map and unmap of anonymous memory    K ops/s              536.7           114.6    x0.214
  alloc             allocations of 16 B to 256 KiB       K ops/s               7707           28734    x3.728
  tcp-switch        ping-pong of two threads over TCP    K trips/s            57.73           149.5    x2.590
  pipe-switch       ping-pong of two threads over pipes  K trips/s            203.8           309.8    x1.520
  page-fault        first write to pages of new memory   K faults/s            1125            1378    x1.224
  syscall           calls into the kernel                M calls/s            10.64           96.16    x9.037
  files             create and remove small files        files/s               8365            2528    x0.302

STORAGE                                                                1 I/O thread  32 I/O threads   speedup
  random-read       random reads of 4 KiB                ops/s                12558          249463    x19.87
  sequential-read   sequential reads of 1 MiB            MiB/s                 2722            6234    x2.290
  random-write      random writes of 4 KiB               ops/s                 7979           54178    x6.790
  sequential-reread sequential reads after random writes MiB/s                 1913            5008    x2.618
  sequential-write  sequential writes of 1 MiB           MiB/s                 4183            2272    x0.543
  sync-write        writes of 4 KiB, each made durable   syncs/s              55.15           562.2    x10.19

SCORES, the weighted geometric means of the groups: 1.00 is the nominal computer of the benchmark
  CPU               1 thread: 2.124             32 threads: 26.49
  Memory            1 thread: 8.351             32 threads: 43.61
  Operating system  1 thread: 2.532             32 threads: 4.101
  Storage           1 I/O thread: 1.480         32 I/O threads: 8.407

WARNINGS
  - the environment was noisy before the tests: other programs use 17.8 % of the CPUs, that is 2.8 of 16; other programs read and write 5.7 MiB/s on the disks; the same work takes 9.1 % longer on average than at its best time

The run took 309 s, from 2026-12-31T12:00:31.494+02:00 to 2026-12-31T12:05:40.080+02:00
```

- A higher score is better. `SCORES` are relative to fixed nominal scores, which are about one core of a server of 2020 and
  a SATA SSD: `2.00` is two times faster than that. A group has a score only if all of its tests ran.
- `Ctrl-C` stops a run and removes its files. The storage tests need `--storage-size` of free space, 2 GiB by default, in
  the folder of `--dir`, which is the temporary folder of the system by default.
- With `-i 3` and more every measurement is repeated, and the report has the largest deviation from the mean.
- `--wait-quiet 300` waits up to 5 minutes until the environment is quiet, and then starts anyway.

#### Which scores can be compared

The benchmark has a version of its own, `1.0` now, next to the version of the program. It changes only when a test, its
data or its algorithm changes, so the scores of the same version of the benchmark can be compared between computers,
systems and releases of PerfTracker. gzip, RSA, Blowfish, MD5, SHA-256, CRC-32 and the parser of JSON come from crates with
exactly fixed versions, `pt-bench version` lists them, and the data of the tests comes from a fixed generator of random
numbers. The program uses the same allocator on every system.

#### In the server

The server has the same program inside, so a computer with PerfTracker needs nothing else:

```
perftracker-server bench --quick
docker run --rm ghcr.io/perfguru87/perftracker perftracker-server bench
```

It starts no server and needs no database. In the stack of `docker compose` the container `web` has at most 1 CPU and 2 GB
of memory, so `docker compose exec web perftracker-server bench` measures exactly that.

#### Results in PerfTracker

```
pt-bench --pt-url http://localhost:8000 --pt-project "Default project"
```

uploads the report as a job of the suite `pt-bench`: a test for each score, in the groups of the benchmark, with the
category `1 thread` or `32 threads`. Then the jobs of two computers can be compared as any other jobs. `--pt-title` and
`--pt-regression-tag` set the title and the regression of the job, and `--token` a token if the server needs one.

#### REST API

The gear `pt-bench` of the server measures the computer of the server itself:

| Method and address after `/pt-bench/v1/` | What |
|---|---|
| `GET version`, `GET catalog`, `GET environment` | The versions, the groups with their tests, the computer |
| `POST noise` | Listens for `{"seconds": 5}` and answers with the noise and the verdict |
| `POST runs` | Starts a run and answers at once. `{}` is the full run. The fields are the options of the program: `groups`, `tests`, `skip_tests`, `workers`, `storage_workers`, `seconds`, `iterations`, `noise_seconds`, `wait_quiet_seconds`, `storage_bytes` |
| `GET runs`, `GET runs/<id>` | The last runs, and one run with its state, its progress and, when it is finished, its report |
| `GET runs/<id>/report` | The report as a text |
| `POST runs/<id>/cancel` | Stops a run |

A run takes all CPUs, the memory and the storage of the server for minutes. So the API is closed until you open it:

- every request needs a token with the scope `bench`. Add it to `static-authn-plugin` in `config/perftracker.yaml`, like
  [the token of an assistant](#mcp-for-ai-assistants), with `token_scopes: ["bench"]`
- one run measures at a time, the next ones wait, and only a few can wait
- the limits of a run and the folder of its files are in the section `pt-bench` of the config, and a request cannot change
  them. `PT_BENCH_DIR` sets the folder, `enabled: false` removes the API. The command `bench` works always

`pt-bench --server http://host:8000 --token <token>` runs the tests on that server and prints the report here, with all
formats and with the upload. The token can also be in the variable `PT_BENCH_TOKEN`. `/docs` describes the API.

### Production notes

- The stack serves plain HTTP. Terminate TLS in front of it and set `CSRF_TRUSTED_ORIGINS=https://your.host` in
  `.env`, otherwise the admin panel login is rejected. Over HTTPS the cookies are `Secure`, so a browser does not send them
  to the same name over plain HTTP
- Set `ALLOWED_HOSTS` to the real host name(s)
- The `perftracker` container gets at most 1 CPU and 2 GB of memory, so that it does not disturb tests on the same computer.
  For a server with many users set `PERFTRACKER_CPUS` and `PERFTRACKER_MEMORY` in `.env`
- Without [users](#users), which is the default, anybody who can reach the server can change and delete everything
- With `USERS=true` editing of jobs, comparisons, problems and artifacts needs a login, and so do deleting of comparisons and artifacts, and pausing
  a job. Everything else does not: anybody who can reach the server can view the results, upload new ones, also over an existing
  job or artifact if they know its uuid, create comparisons and problems, and stop, delete and restore jobs. So do not expose the
  server to the internet
- With `USERS=true` a script signs in with `POST /api/v1.0/auth` and `{"action": "login", "encoded_email": "<base64>", "encoded_password": "<base64>"}`,
  then sends the cookies of the answer

## Installation without Docker

### Install Rust, protoc and cmake

The build needs Rust 1.95.0. Install [rustup](https://rustup.rs): `rust-toolchain.toml` of this repository selects this version, and rustup installs it at the
first build, also if another version is the default one. So `cargo` is enough here, without `+1.95.0`. An older Rust refuses to build, and without
rustup any Rust from 1.95.0 on works. `protoc` with its standard files, `cmake` and a C++ compiler are needed for the build too.

Debian/Ubuntu:
```
sudo apt-get install build-essential protobuf-compiler libprotobuf-dev cmake
```

Fedora:
```
sudo dnf install gcc gcc-c++ protobuf-compiler protobuf-devel cmake
```

MacOS:
```
xcode-select --install
brew install protobuf cmake
```

### Build and run

In the root of the repository:

```
cargo build --release
export SECRET_KEY=$(openssl rand -hex 32)     # it signs the sessions, so keep it and use the same one every time
export DATABASE_FILE=var/perftracker.sqlite3
export ARTIFACTS_DIR=var/artifacts            # without it the server stores no artifacts
target/release/perftracker-server migrate
target/release/perftracker-server createsuperuser
target/release/perftracker-server
```

The server is at http://localhost:8000/. It creates the database and applies new migrations at every start, so `migrate` is needed
only to create the user before the first start. For development use `cargo run -- <command>` instead of
`target/release/perftracker-server <command>`: it builds faster, but the server is slower.

The server listens on this computer only. For a trusted network run `perftracker-server runserver 0.0.0.0:8000`.

To use PostgreSQL, create an empty database and set these variables instead of `DATABASE_FILE`:

```
export DB_HOST=127.0.0.1 DB_PORT=5432 DB_NAME=pt DB_USER=pt DB_PASSWORD='my secret password'
```

In production put a web server with TLS in front of it, see [perftracker.conf](compose/nginx/perftracker.conf) for an example.
`STATIC_ROOT=<folder> perftracker-server collectstatic` copies the static files for it. The server exposes its own metrics in the
Prometheus format at `/metrics`, close this URL on the web server if it is public. `/readyz` answers 200 when the server is ready.

To run the server from another folder, set `PERFTRACKER_CONFIG` to the path of `config/perftracker.yaml` and `STATIC_DIR` to the
path of `static`.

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

1. Create a regression in the admin panel with a TAGNAME:
$PERF_TRACKER_URL/admin/perftracker/regressionmodel/

2. Use --pt-regression-tag TAGNAME (or ptSuite(regression_name=TAGNAME, ...) in the perftracker client

## Release Notes

See [http://www.perftracker.org/server/#Release_Notes](http://www.perftracker.org/server/#Release_Notes)

## Configuration

The settings are environment variables. In the Docker installation they are in `.env`, run `docker compose up -d` after a change.

| Variable | Meaning |
|---|---|
| `SECRET_KEY` | It signs the sessions. After a change of it everybody has to sign in again |
| `DB_HOST`, `DB_PORT`, `DB_NAME`, `DB_USER`, `DB_PASSWORD` | PostgreSQL. Docker Compose sets them on its own |
| `DATABASE_FILE` | A file of SQLite instead of PostgreSQL |
| `ALLOWED_HOSTS` | The names of the site, with commas between them: `perf.example.com,.example.org`. Other names get the status 400. `*` by default |
| `CSRF_TRUSTED_ORIGINS` | When TLS ends in a proxy: `https://perftracker.example.com` |
| `TIME_ZONE` | `Europe/London`, UTC by default |
| `HOST_BOOKING` | `false` turns off the bookings of the hosts: the pages do not show them, and `hw_lock/` answers with 404. The saved ones stay in the database. `true` by default. The locks of the runs do not depend on it |
| `METRICS_URL` | VictoriaMetrics with the metrics of the test suites: the page of a job shows the load of its environment from there. Docker Compose sets it to the one of the stack. Empty: the page shows only the limits |
| `GRAFANA_URL`, `GRAFANA_USER`, `GRAFANA_PASSWORD` | Grafana that gets the [dashboards of the test suites](docs/suite-api.md#dashboards-of-the-test-suites). Docker Compose sets them to the one of the stack. An empty `GRAFANA_URL`: the pages have no links to these dashboards |
| `GRAFANA_PUBLIC_URL` | The address of Grafana for the browsers. `/grafana` by default, on the site of PerfTracker |
| `ARTIFACTS_DIR` | The folder of the artifacts. Empty: the artifacts are off |
| `STATIC_DIR`, `STATIC_ROOT` | The static files, and where `collectstatic` copies them |
| `USERS` | `true` turns on the [users](#users), their login and the tenants. `false` by default |
| `AUTH_LDAP_...` | [Login via Active Directory](#login-via-active-directory), it needs `USERS=true` |

The other settings are in [perftracker.yaml](config/perftracker.yaml), in the image it is `/etc/perftracker.yaml`, and in `Config`
in [app.rs](crates/perftracker-gear/src/app.rs). A variable overrides any of them. With Docker add it to `docker-compose.override.yml`:

```yaml
services:
  web:
    environment:
      APP__GEARS__PERFTRACKER__CONFIG__ARTIFACTS_LOG_TTL_DAYS: "30"
```

With `USERS=true` uploading and viewing still need no login, `APP__GEARS__PERFTRACKER__CONFIG__ALLOW_ANONYMOUS: "false"` changes it for all requests.
Grafana follows the same rule: everybody can view its dashboards, or only those who are signed in to PerfTracker. Only the admin of Grafana can
change them, with the button `Sign in` or on the page `/grafana/login`.

### Artifacts storage

Perftracker can store artifacts (binary/text files). It can be useful to store
logs or any arbitrary files and link them to the jobs or tests. Single artifact can be linked to multiple
tests or jobs and vice versa. The Docker installation keeps them in the volume `artifacts`.

HTML artifacts open in a browser sandbox: their scripts work, but have no access to PerfTracker, cookies and local storage.

A compressed artifact is unpacked when somebody opens it. The download stops at 1 GB, `ARTIFACTS_MAX_UNPACKED_SIZE` (in bytes, with the
prefix `APP__GEARS__PERFTRACKER__CONFIG__`) changes the limit.

A suite can attach the logs of the tested server and of the load tool to every test. The page of a job shows them in the
sidebar of a result, as "Server logs" and "Client logs". These logs are stored for 90 days, then the server deletes them
when new logs come. `ARTIFACTS_LOG_TTL_DAYS` with the same prefix changes the time (in days).

To delete the expired logs at any time, for example from cron, run:

```
docker compose exec -T web perftracker-server pt_artifacts_gc
```

A request can have up to 100 MB. To change it, change `client_max_body_size` in `compose/nginx/perftracker.conf`, and
`body_limit_bytes` and `max_body_limit_bytes` in a copy of `perftracker.yaml` that is mounted as `/etc/perftracker.yaml`.

### Users

By default PerfTracker is for one user in one tenant: there is no login, and everybody who can open the site may do everything. The pages
have no button `Sign in`, `/api/v1.0/auth` answers with 404, and the admin panel opens without a password and has no users and groups.
A page of another site can't edit anything through your browser: a request with a foreign `Origin` may do only what a test suite does.

Set `USERS=true` in `.env` to have users:

- editing needs a login, see [Production notes](#production-notes)
- the admin panel needs the password of an administrator, and has the users and their groups
- the users can come from [Active Directory](#login-via-active-directory)
- a token can belong to another [tenant](#tenants)

The users in the database are never deleted, so they are back after `USERS=true`.

**Upgrade from 1.0.0-alpha.22 and older:** these versions always had users. Set `USERS=true` before the upgrade to keep them. A server with
`AUTH_LDAP_SERVER_URI`, or with `allow_anonymous: false`, does not start without `USERS=true`, so that it can't become open by mistake.

### Login via Active Directory

It needs `USERS=true`, see [Users](#users).

| Variable | Meaning |
|---|---|
| `AUTH_LDAP_SERVER_URI` | `ldaps://dc.example.com`. Empty: only the local passwords work |
| `AUTH_LDAP_BIND_DN`, `AUTH_LDAP_BIND_PASSWORD` | The account that searches for the users |
| `AUTH_LDAP_USER_SEARCH_BASE` | Where the users are: `ou=users,dc=example,dc=com` |
| `AUTH_LDAP_USER_SEARCH_FILTER` | `(sAMAccountName=%(user)s)` by default, for Active Directory. OpenLDAP usually needs `(uid=%(user)s)` |
| `AUTH_LDAP_START_TLS` | `true`: encrypt a connection to `ldap://` |
| `AUTH_LDAP_USER_DN_TEMPLATE` | `uid=%(user)s,ou=users,dc=example,dc=com`: the user signs in without a search |

In `settings_local.py` of 0.5 the base and the filter were together in `AUTH_LDAP_USER_SEARCH`.

- Only the members of a group: `(&(sAMAccountName=%(user)s)(memberOf=cn=perf,ou=groups,dc=example,dc=com))`
- The local password goes first, so `admin` can sign in when the directory does not work
- The first login creates a user without any rights in the admin site. The name and the email are updated with every login
- A user of the directory with the name of a local user is the same user, with the same rights. But an administrator with a local
  password can't sign in via the directory: somebody else can have the same name there. If it is the same person, delete the local
  password with `perftracker-server changepassword --unusable <name>`
- A user who is not active here can't sign in, whatever the directory says
- If the certificate of the directory is signed by a CA of your company, give the server a file with this CA: mount it and set
  `SSL_CERT_FILE` to its path in the container. It replaces the list of the public CAs
- `perftracker-server check --deploy` checks the settings, and warns if the passwords are sent without encryption. The reason why a
  directory can't be used is in the log of the server

## Commands

`perftracker-server --help` shows all commands, and `perftracker-server <command> --help` the options of one. They have the names of
the commands of `manage.py` in 0.5.

```
docker compose exec web perftracker-server showmigrations
docker exec -it perftracker-demo sh compose/demo/run.sh changepassword admin
```

| | |
|---|---|
| Server | `run` (the default), `runserver`, `testserver`, `check`, `diffsettings`, `print-config` |
| Benchmark | `bench`, see [pt-bench](#pt-bench-the-benchmark-of-an-environment) |
| Migrations | `migrate`, `showmigrations`, `sqlmigrate`, `makemigrations` |
| Users | `createsuperuser`, `changepassword`, `clearsessions` |
| Data | `dumpdata`, `loaddata`, `flush`, `sqlflush`, `sqlsequencereset`, `dbshell`, `inspectdb`, `remove_stale_contenttypes`, `createcachetable` |
| Files | `collectstatic`, `findstatic`, `pt_artifacts_gc` |

`dumpdata` and `loaddata` also move the data between PostgreSQL and SQLite, and from 0.5.

## Development

### Tests

| Command | What it runs |
|---|---|
| `make test` | All tests in docker, with PostgreSQL, SQLite, OpenLDAP and Node.js |
| `cargo test` | The tests of the server on this computer, with SQLite. `TEST_POSTGRES=postgres://user:password@host:port` adds PostgreSQL (its user must be able to create databases), `TEST_LDAP` the login via a directory, see `docker-compose.test.yml`. One of them needs Node.js 24 and `npm ci` in `tests/ui` |
| `cd tests/ui && npm ci && npm test` | The tests of the pages on this computer, with Node.js 24 |

`crates/perftracker-server/tests/e2e` starts the server for every test, with a database of its own, and sends requests to it. There is a
file for each category: jobs, comparisons, hosts, the runner and so on.

### The guide

The text of the guide is [tutorial/README.md](tutorial/README.md). GitHub shows it, and the server makes the page of the button `?` from
it. The comment at the top of the file explains its marks. The data of the charts is `tutorial/charts.json`. `make tutorial` makes the
pictures, the contents and the numbers next to the charts, and
`UPDATE_TUTORIAL=1 cargo test -p perftracker-gear --lib guide` the list of the tools of MCP. The tests fail if something of it is old.

### How it is made

A request goes through the API gateway to the gear `perftracker` (`crates/perftracker-gear`):

1. `routes.rs` finds the view. `/openapi.json` and `/docs` describe the API.
2. `identity.rs` finds the user: a session, or `Authorization: Bearer` for the AuthN resolver, or nobody.
   The tenant resolver confirms the tenant, and the AuthZ resolver gives the scope: the rows that the user can see.
3. `views.rs` and `pages.rs` answer. All queries go through the secure ORM of toolkit-db with this scope (`db.rs`), so
   a query can't forget the tenant.

`templates` has the pages, and `static` in the root of the repository has their CSS and JS.

#### Notifications

A view that ends a job (its last heartbeat, a new upload without heartbeats, or a stop of a silent job) publishes the event
`gts.cf.core.events.event.v1~pt.perftracker.core.job_ended.v0~` to the gear `event-broker`, which works in the same process.
`static/js/pt_notify.js` reads the events from the API of the broker, `/event-broker/v1`, and shows them. A browser is one
consumer group and its visible tabs are the members. Other gears and services can subscribe to the same topic.

The gateway checks the token of every request to the broker with the AuthN resolver. A page gets a token for 10 minutes from
`/api/v1.0/{project}/event/token/`, if its user may see PerfTracker. The plugin `perftracker-page-token` accepts these tokens and
gives all others to the plugin in its setting `next`. They have the scope `events:read`, and `route_policies` of the gateway let
them only read events. If you add a gear with an API of its own, add a rule for its path too.

The broker keeps the events of the last day in the folder `var/event-broker`. In Docker they live as long as the container.
A suite that died without its last heartbeat gives no event: its job is only shown as stale. A config of your own needs the
sections `cluster`, `event-broker` and `perftracker-page-token`, the `route_policies` and the `registration_policy` of
[perftracker.yaml](config/perftracker.yaml).

#### pt-bench

The benchmark is four crates, so that a new thing to measure or a new way to start it is one new part:

| Crate | What |
|---|---|
| `crates/pt-bench-sdk` | The models of a request and of a report, the trait `PtBenchClient`, and with the feature `rest-client` its client for the REST API |
| `crates/pt-bench-core` | The engine. It has no network, no printing and no async runtime |
| `crates/pt-bench-gear` | The gear `pt-bench`: the queue of the runs, the REST API, and `PtBenchClient` in the ClientHub for other gears |
| `crates/pt-bench` | The command line: the program `pt-bench`, and the command `bench` of the server |

In the engine a `Target` (`environment` now) has groups, a group has tests, and a test is a `Workload`: it prepares a
`Task` for a number of workers, and the task counts its work while its threads run. `harness.rs` starts the threads, waits
for the warm-up and reads the counters at the begin and at the end of the measured time, so the start and the stop of the
threads are not in the score. `runner.rs` plans a run, calls the harness and computes the geometric means, `noise.rs`
listens, and `render` writes a report as a text, CSV or a job of PerfTracker. A new test is a new `Workload` in the list
of its group, with its nominal score and its weight. A new target is a new implementation of `Target` in `target.rs`.

The version of the benchmark is `BENCHMARK_VERSION` in `version.rs`. Change it when the scores of a test change their
meaning: a new test, other data, or a new version of the crate of an algorithm in `crates/pt-bench-core/Cargo.toml`. A test
checks that the list of `pt-bench version` and that file say the same.

#### Tenants

There is one tenant now, `00000000-df51-5b42-9538-d2b56b7ee953`, the default one of gears-rust. To have more:

- set `USERS=true`: without [users](#users) a token of another tenant is refused
- replace `single-tenant-tr-plugin` and the static AuthN and AuthZ plugins with real ones, in
  `crates/perftracker-server` and in the config
- add the tenants to the table `perftracker_tenant`

The local users and the requests without a user always belong to the default tenant. Only a token can have another one.

#### Schema of the database

The server has all migrations as SQL files (`migrations/<app>/<name>.sql`), in both directions and for both databases. It
applies the new ones before it starts, like `migrate` does. The history is in the table `django_migrations`: the name is
old, so that the databases of 0.5 continue to work.

To change the tables:

1. Change `crates/perftracker-gear/src/models.json`: it has every model with its fields.
2. `cargo run -- makemigrations` (with any `SECRET_KEY` and `DATABASE_FILE`) compares it with the models of the last
   migration and writes a new one. It applies the migration to an empty SQLite, undoes it and applies it again before it
   writes the file. A field that can't be empty needs a
   `default` for the rows that exist. `--rename projectmodel.name=title` renames a field and keeps its data, `--empty -n fill_titles`
   makes an empty file for your own SQL, `--dry-run` only shows the changes.
3. Read the file, it is SQL and you can edit it.
4. Change `entity.rs` in the same way, `inspectdb` prints an entity. A new table also needs a line in the list in `rows.rs`.

`cargo test` fails if `models.json`, the migrations and `entity.rs` differ, and `perftracker-server check --database` tells if
the tables of a database differ from them.

#### Admin panel

`admin.rs` has the list of the models with their columns, filters and rules. The forms come from
`models.json`. The permissions, the log of the actions and the sessions are in the tables that Django has made in 0.5.

### Publishing a release

A pushed tag `v*` starts [release.yml](.github/workflows/release.yml). It runs the tests, publishes the images for amd64 and
arm64 to `ghcr.io/perfguru87/perftracker` (`<version>`, `latest`, `<version>-demo` and `demo`), and creates the GitHub release
with `install.sh` and `perftracker.tar.gz`. It needs no secrets.

```
# set the version in Cargo.toml and in this file, run "cargo check" to update Cargo.lock, commit and push them, then
git tag v1.0.0-alpha.24
git push origin v1.0.0-alpha.24
```

The tag must be `v` and the version in `Cargo.toml`, otherwise the workflow fails. Every release becomes the latest one, alphas too, so
the installer offers it to everybody.

Only once, after the first release: GitHub creates the package as private, so make it public. Open the package on the
page of the repository owner, then `Package settings` - `Change visibility` - `Public`. Until then the installation fails with
`denied` or `unauthorized`.

A fork publishes to its own `ghcr.io/<owner>/<repository>`, and its installer uses these images.
To look at the files of a release without publishing them, run `release/make-bundle.sh 1.0.0-alpha.24` and see `dist`.
