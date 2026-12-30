# Performance tests of PerfTracker

The suite answers one question: what gets slower when PerfTracker has more data? It starts its own PerfTracker, fills it
step by step, and after each step it does what the pages of the UI and the running suites do. It ends at

- 1,000,000 jobs with about 3.7M tests,
- 10,100 tenants,
- 100,000 comparisons.

The results go to a PerfTracker, by default to the one at `http://localhost:8033`. It is not the tested one.

## Run it

It needs Docker with 14 CPUs and 16 GB, about 15 GB of free disk there, and Python 3.10 or newer.

```bash
cd tests/perf
python3 -m venv .venv && .venv/bin/pip install -r requirements.txt
.venv/bin/python pt_suite_perftracker.py --quick --pt-to-file quick.json     # some minutes, checks only that the suite works
.venv/bin/python pt_suite_perftracker.py                                     # the full run, some hours
```

| Option | Meaning |
|--------|---------|
| `--target 200000`, `--batch 20000` | Fewer jobs, and smaller steps. The tenants and the comparisons follow the jobs |
| `--only "page of jobs"` | Only the probes with this text in the name. The data is added anyway |
| `--workers 1,8` | The numbers of parallel workers |
| `--existing-db` | Continue with the database of the last run, at its volume. `--new-db` removes it. Without both, the suite does not start if there is one |
| `--profile medium` | Other limits of the containers, see `--help` and `stack/profiles.yaml` |
| `--load-percents 1,5` | The part of all tenants that is connected at the same time |
| `--keep` | Leave the containers running after the run |
| `--skip-build` | Do not build the image again |
| `--pt-url`, `--pt-to-file` | Where the results go |
| `--metrics-url ''` | No metrics, see [below](#the-metrics) |

Do not use the computer for builds or other tests during a run: they take the CPU from the containers. To see what a change of
the server gives, fill the database once, then compare two short runs with `--existing-db` and `--only`.

## The test instance

`stack/compose.yaml` starts the server, built from this repository, `postgres:16`, and a container with k6. The project is
`perftracker-perf`, all names begin with `perftracker_perf_`, the ports are free ones of `127.0.0.1`, and the data is in the
volume `perftracker-perf_database`. So a PerfTracker on the same computer is not touched. There is no nginx.

The server is limited to 4 CPUs and 4 GB, the database to 4 CPUs and 8 GB. PostgreSQL has its default settings, because an
installation has them too. `--profile small` has the limits of `docker-compose.yml`, 1 CPU and 2 GB for the server.

The job tells where it ran, in three parts, and a comparison of two jobs tells what differs in each of them:

- the environment: the computer, the virtual machine of Docker, and the containers with the limits of the profile
- the deployment: one server that uses one database, and the client
- the configuration: all settings of the running PostgreSQL (`pg_settings`), the `perftracker.yaml` of the server without the
  tokens, how Docker runs each container (image, command, variables, limits), and the settings of the kernel. Passwords are
  sent as `***`

The tenants are the tokens in the configuration of the server, and rows that the suite adds with SQL: there is no API for them.
Everything else comes through the REST API.

The suite stops if the disk of Docker or of this computer has less than 5 GB of free space (`--min-free-disk`). To remove everything:

```bash
docker compose -p perftracker-perf down --volumes
```

## The metrics

The suite sends its metrics to the VictoriaMetrics of the PerfTracker with the results, and its dashboard
`Performance: PerfTracker, whole run` to the Grafana there. The job, its card Environment, and each result have links to it. The
dashboard shows what limited the server, its requests, errors and connections, and the load of each container, of the computer, and of
PostgreSQL. Its own rows are in `lib/dashboard.py`, the others come from perftrackerlib.

perftrackerlib starts the collectors in the project of the suite, see `perftrackerlib/metrics/collectors.py`:

| Container | What it collects |
|-----------|------------------|
| `cadvisor` | CPU, memory, disk and network of each container |
| `node-exporter` | The computer that runs Docker |
| `sockets` | The TCP connections of the server |
| `postgres-exporter` | PostgreSQL and its slowest queries |
| `vmagent` | The metrics of the server at `/metrics`, the ones of k6 and of the other collectors. It sends all of them, with the label `run` |

It needs the container `perftracker_victoriametrics` on this computer. Without it, the suite says so and runs without metrics. The
collectors need some CPU too, so compare a run with metrics only with others that have them.

## The data

Nothing is random: everything follows from the number of a job, see `lib/world.py` and `k6/world.js`.

| Tenants | How many | Jobs of each at 1M | Projects |
|---------|----------|--------------------|----------|
| Large | 4 | 100,000 | 10 |
| Medium | 96 | 3,125 | 3 |
| Small | 1 for each 100 jobs | 30, at every volume | 1 |

- 90% of the jobs have 2 tests, 9% have 10, and 1% has 100.
- 1% of the jobs ended in the last 6 days, the others in the two years before.
- A comparison has 2 to 5 runs of the same suite, and there is one for each 10 jobs. There is a problem for each 25 jobs.

## The tests

The **fillers** upload the jobs with 1, 8, and 64 workers, and create the comparisons and report the problems with 1.
A load of less than 3 seconds measures nothing, so the small batches have fewer steps.

The **probes** are in `ACTIONS` of `lib/probes.py`, and their requests in `OPS` of `k6/probe.js`. One action is all that a page
asks for, and its latency is the time until the last answer. All of them run for the large tenant, the most important ones also for a
medium one and for small ones. The small ones show what a tenant pays for the data of others.

| Who | Actions |
|-----|---------|
| Every open page | Poll the menu, poll the jobs of a page, load the HTML |
| Running suites | Heartbeat, new results |
| Jobs | The first page, its verdicts, a page in the middle, search, filters, sort by duration, rename |
| A job | The whole page, only the results |
| Connected tenants | 5% of all tenants at the same moment: connect, start a job, heartbeat, results, poll the menu, end the job |
| Other pages | Home, suites, a suite, comparisons, a comparison, regressions, a regression, problems, hosts |

**The connected tenants** are the test of the connections, in `lib/connections.py`. Its load is progressive: 55 connections at
100,000 jobs, 505 at 1,000,000 (`--load-percents`). Each tenant has one client with one connection, and all of them begin at the
same moment. So the latency is mostly the wait for the others, and `request_p95_ms` in the details is the time of the request
alone. A client that has no answer after `--stage-timeout` is an error. The clients repeat the heartbeat, the results, and the
menu for 5 seconds. Nobody connects, starts, or ends a job again and again, so these three tests are one request of each client.
They have no rate, they take less than 3 seconds, and PerfTracker is unsure about their load client and environment. The clients
are a small program in `clients`, because k6 can't keep its connections from one test to the next.

If the UI sends a new request, add it to both files. The requests come from `static/js/pt_new.js`.

## What the suite expects

The expectations are what a user needs, not what the server does today. So a failed one can be a known weak place.

- **Paged answers**, like 50 jobs, must take the same time at every volume. At the target a request may be at most 50% slower
  than at the start.
- **Whole answers** have all data of the tenant: Home, comparisons, a regression. Their time may grow in proportion
  to the data.
- **Small tenants** always have the same data, so nothing may get slower for them.
- **More workers** together must get at least half of what the CPUs allow: with 4 CPUs it is 2 times the rate of one worker from 4
  workers on. With one CPU (`--profile small`) it is 0.9 times.
- **No request may fail.** An answer without rows, where there must be some, is a failed one too.
- **500 connected tenants** must keep their connections. With a smaller `--target` it is 5% of its tenants.
- **The load client and the computer have room, the containers are quiet before each test, and no log has an error.** perftrackerlib
  expects this from every suite, see its README. `--no-guards` turns off all of it except the quiet containers.

The verdicts of a `--quick` run say only that the suite works: its probes take 1 second, and PerfTracker is unsure about them.

If the server crashes, the test has errors, the suite starts the server again, and the run goes on.

Each result says in its description what one action needed: the CPU of the server and of the database, the number of queries, and the
pages that they read. The slowest queries of each test are in its server logs, in `queries.txt`. They come from `pg_stat_statements`
and from the control groups, so they need no metrics.

With a limit of the CPUs, Docker stops a busy server until the next period of 100 ms. So with `--profile small` and 8 or 64 workers
many fast requests have a 95th percentile of 60 to 100 ms. Use the rate or the latency with 1 worker to compare them.
