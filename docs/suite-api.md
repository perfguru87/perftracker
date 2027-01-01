# How a test suite talks to PerfTracker

This is for authors of clients, and for those who want to know the exact numbers. [perftracker-lib](https://github.com/perfguru87/perftracker-lib)
does all of this for you: to write a suite, read the [guide](../tutorial/README.md). It explains the ideas, this file has only the fields and the rules.

- [The place where a job ran](#the-place-where-a-job-ran)
- [While a job runs](#while-a-job-runs)
- [What a test can tell](#what-a-test-can-tell)
- [How the server decides](#how-the-server-decides)
- [Dashboards of the test suites](#dashboards-of-the-test-suites)
- [Source code of a suite](#source-code-of-a-suite)
- [The addresses that the pages use](#the-addresses-that-the-pages-use)
- [Types of the uploads](#types-of-the-uploads)

A PerfTracker shows the list of all its addresses at `/docs`. The [types of the uploads](#types-of-the-uploads) have all fields of a job and of a test.

## The place where a job ran

A test suite can register its host on the page 'Test Infrastructure': `POST /api/v1.0/<project id>/hw_farm/` with a JSON that has `hw_uuid`, `name`,
`hostname` and optionally `os`, `vendor`, `model`, `cpus_count`, `cpu_info`, `ram_gb`, `storage_tb`. Like the upload of a job, it needs no login.
A job refers to this host if its environment node has the same `hw_uuid`.

A job can have the profile of its environment, the limits that its tests ran with: `"env_profile": {"name": "small", "about": "2 vCPU
and 8 GB"}`, the text `about` is optional. The page of the job shows it next to the suite, and at the node that has the
containers. A comparison names its jobs after the profile, if they have the same title. perftrackerlib sends it from 0.13.0. For a
job of an older version, PerfTracker takes the name from the parameters of the host, if they begin with `profile=`.

A job tells the version of its library, `"lib_ver": "0.28.0"`, because another version can measure in another way. The page of the job
always shows it, and a comparison always has a row with it, also if all jobs have the same one. A job can also tell what its suite is
and all that it can run with, not only what this run had. All fields are optional:

    "suite_info": {
      "description": "Tests of the shop", "source_url": "https://git.example.com/shop/perf.py",
      "options": [{"flags": "-b, --batch", "value": "N", "default": "100", "choices": [], "help": "Rows", "group": "Load"}],
      "profiles": [{"name": "small", "about": "2 vCPU", "default": true, "containers": [{"name": "server", "cpus": 2, "memory_gb": 8}]}],
      "deployments": [{"name": "single-node", "components": [{"role": "server", "name": "Shop"}]}]}

The page of the suite shows the one of its newest job. The page of a job uses it for the popups of the profile and of the deployment.
perftrackerlib sends both since 0.28.0. The address must begin with `http://` or `https://`.

The card Environment of the page of a job has charts of the load of its nodes: CPU, RAM, disk IOps (reads up, writes down) and
network. The limit of the disk of a node is `disk_iops`, for the reads and for the writes each, or `disk_read_iops` and
`disk_write_iops`. Of a host these two are what its disk can do. A suite can select the charts in the JSON of the job:
`"env_charts": ["cpu", "ram", "disk", "api"]`, from `cpu`, `ram`, `disk`, `net` and `api`. The chart `api` shows the
requests of the tests per second and the ones with an answer 5xx, from the metric `k6_http_reqs` of the run, and marks the
moments with errors in the server log.

## While a job runs

### Heartbeats

The client sends `POST /api/v1.0/<project id>/job/<job uuid>/heartbeat` every 5 seconds with a JSON that has `session` (a random UUID of this run),
`status` (`RUNNING`, `WAITING`, `PAUSED`, `COMPLETED`, `ABORTED` or `CANCELLED`), `title` and optionally `status_msg`, `progress_done`, `progress_total`,
`eta` (seconds). The first heartbeat creates the job. A running job without heartbeats for 15 seconds is shown as stale. A job of a
client that does not send them is shown as completed.

A heartbeat can also have the test that runs now: `current_test` with `tag`, and optionally `group`, `category`,
`description`, `cmdline` and `begin`. perftrackerlib sends it on its own for the tests that run with `test.execute()`, for
other tests call `suite.setCurrentTest()`. The page of the job shows it with the time since its start.
Without it, the page shows the latest result of the running job.

`volume` of a heartbeat, or of the JSON of a job, is the size of the data in the tested product, for the job details:
`{"at": "2026-01-31T10:00:00+00:00", "values": [{"name": "Database size", "value": 1.5, "unit": "GB"}, {"name": "Tasks", "value": 40000}]}`.
The suite decides what is there, up to 32 values. The server keeps the latest one. perftrackerlib sends it since 0.19.0, see
`suite.setVolume()` and `volume` of `ptGrowthSuite.run()`.

### Stop and pause

A running job can be stopped from its page: `Actions`, `Stop`. It needs no login for now, only a confirmation. The same in the
API is `POST /api/v1.0/<project id>/job/<job id>/stop`. The server can't reach the computer of the suite, so it puts
`"stop": {"by": "<the user>"}` into the answers to the next heartbeats of this run (`somebody` without a login), and the client
ends the suite and reports `CANCELLED`. A client that can do it has `"can_stop": true` in its heartbeats, as perftrackerlib from
0.15.0, for the other ones the answer is 409. A job that is stale is cancelled at once, and its client is stopped if it reports
again.

`Actions`, `Pause` works in the same way, but needs a login: `POST /api/v1.0/<project id>/job/<job id>/pause`, then the answers to the heartbeats have
`"pause": {"by": "<the user>"}` until `POST .../resume`. The suite finishes the test that runs now, because a frozen test has wrong
results. Then it waits before the next one, sends heartbeats with the status `PAUSED`, and asks every 3 seconds if it can go on. A
paused job has its locks, so the jobs that wait for its host still wait. The client must send `"can_pause": true`, as perftrackerlib
from 0.16.0.

### Locks

Two performance tests on one computer spoil the results of each other, so a job takes a lock before its tests:
`POST /api/v1.0/<project id>/job/<job uuid>/lock` with `{"scope": "host", "key": "<the uuid of the host>", "name": "<its name>"}`,
or with the scope `suite` and the name of the suite as the key. The answer has `acquired`. If another job has the lock, it also
has `holder` (`job_id`, `job_uuid`, `title`, `since`) and a `message` for people. The client then sends heartbeats with the status
`WAITING` and this message, and asks again in a few seconds. The page 'Jobs' shows such jobs in a table of their own, between the
running ones and the rest, with the job that each of them waits for. Every heartbeat of a job renews its locks, and its final
status releases them, as `DELETE` to the same address does. The lock of a job that is silent for 60 seconds is free, so a
launcher that was killed does not block the next ones. perftrackerlib 0.14.0 takes the lock of the host on its own. These locks
are not the bookings of the page 'Test Infrastructure': a booking is made by a person, and does not stop a job.

### Results and output

A running client also sends its new results, so they are visible before the upload of the whole job:
`PATCH /api/v1.0/<project id>/job/<job uuid>` with `{"tests": [...]}`, the same objects as in the upload. The server finds the
tests by `uuid`: it adds the new ones, updates the known ones, and keeps the rest. Only an upload changes everything else and
removes tests.

A running client also sends what its process prints to stdout and stderr:
`POST /api/v1.0/<project id>/job/<job uuid>/output` with `{"first": 5, "chunks": [{"stream": "stdout", "time": "...", "text": "..."}]}`.
A chunk is a piece of one stream, and `first` is the number of the first chunk of the request. The server skips the
chunks that it already has, so a request can be repeated, and answers with `next`, the number of the next chunk to
send. It keeps up to 64 MB of the output of a job, and answers `"full": true` after that. The tab 'Test output' of the page
of the job shows the output while the job runs, both streams together or one of them. It reads
`GET /api/v1.0/<project id>/job/<job id>/output/?tail=<chunks>` and then `?after=<number of a chunk>`.
`?download=1` gives the whole output as a text file, and `&stream=stdout` or `&stream=stderr` only one stream.

While a job is running, its charts show the X axis of the whole run, with the points that are ready. PerfTracker takes it from
the last completed job with the same `suite_name` and `cmdline`. To have it in the first run too, add the plan to the JSON of
the job: `"planned_tests": [{"tag": "Reads", "group": "Disk", "categories": ["1 thread", "2 threads"]}]`,
or call `suite.planTests()` of perftrackerlib. When the job ends, its charts show only what was really tested.

## What a test can tell

Each check uses its own fields. The guide explains [the answers](../tutorial/README.md#the-answers),
[the nine checks](../tutorial/README.md#the-nine-checks) and [what to do with a problem](../tutorial/README.md#what-to-do-with-a-problem). The lists of jobs and of suites
show the checks as letters:

| Letter | Check | Fields |
|--------|-------|--------|
| T | Test env | The other `guard` items of `expectations` |
| B | Background load | `background_load` |
| C | Load client | The `guard` items of `expectations` about the load client |
| E | Errors | `errors_allowed` of `rules`, and the items of `expectations` that begin with `Errors: `, for example lines in the logs |
| V | Volume scale | `slower` of `rules`, and `expected` |
| W | Concurrency | `scaling` of `rules`, and `speedup` |
| N | Connections | `connections` of `rules` |
| O | Noise | `variation` of `rules` |
| U | Custom check | The other items of `expectations`: CPU, disk, rows that are read, temporary files |

### `expected`: the shape of a chart

A test can say how the values of its chart should change along the X axis: `"expected": {"growth": "flat", "threshold": 10}`. The
guide has [all shapes](../tutorial/README.md#1-the-shape-of-a-chart) and their thresholds. The server takes the level and the slope from the medians of the
points. `linear-growing` is Y = k * X + c, where k is not negative. The threshold is in percents of the expected value, and `zero` is always
exact.

`"strict": true` in `expected` marks also the points that are better than the zone. `zero`, `below-X` and `above-X` are always checked as they are.

The zone of a shape is made of the points of the chart itself, so a chart can have the right shape and be very slow. The page says
`Shape as expected` then, and `As expected` is only for charts with a number that the suite has set. `"limit": 50` in `expected` is
[the worst result that is still fine](../tutorial/README.md#4-the-worst-result-that-is-still-fine), in the units of the test: the highest one if lower is
better, else the lowest one. It is exact. The verdicts of a job tell how many charts have no limit.

It does not change the errors and the status of the tests. perftrackerlib sends `expected` since 0.18.0, `strict` since 0.19.0
and `tolerance` since 0.22.0, see `ptTest` and `ptStep`. `GET /api/v1.0/<project id>/results/?jobs=<job id>` has them in `expected`
of each line: the zone, the numbers of the points that are a problem in `out`, and the ones of the tolerated points in `tolerated`.

### `speedup`: what more workers give

A test can say [how much better it must be with more workers](../tutorial/README.md#3-what-more-workers-give) than with one: `"speedup": {"8": 4, "64": 12}`
is at least 4 times better with 8 workers, and 12 times with 64. The tests of a chart differ only by this number: `Read, 1 worker` and `Read, 8 workers`.
Threads, clients, users and so on work too. The server compares them at each point of the X axis, and the points that are not good
enough are in the filter `To check`. There is no default, it depends on the test. The results are in `speedup` of each line of
`/results/`. The page always shows `×9.5` next to a result with more workers: it is 9.5 times the result with one.

### `expectations`: the load

A test can say what its load should be, and what the run has said about it. This is `"expectations"`, a list of up to 50
items. The suite measures and decides, the server stores, counts and shows:

    "expectations": [{"what": "Disk requests: database: reads", "op": "<", "bound": 500, "unit": "iops",
                      "because": "the order is read from the cache", "guard": false, "value": 12.5, "verdict": "proved"}]

| Field | Meaning |
|-------|---------|
| `what` | The name of the measured thing, any text up to 200 characters |
| `op`, `bound`, `unit` | The expected value: `<`, `<=`, `>`, `>=` or `=`, a number, and its unit |
| `because` | The reason, up to 500 characters. The page shows it next to the verdict |
| `guard` | `true` if it is about the test itself and not about the product: the load client, the environment |
| `unsure` | Only for a guard, `false` by default: if it is disproved, the result is still valid, and the answer is unsure |
| `value` | The measured number, or `null` |
| `verdict` | `proved`, `disproved`, or `not_measured` when the run has no data for it. It is `not_measured` by default |

Only `what`, `op` and `bound` are required. A suite can send a test again when it knows the load: the later upload wins.

**A result with a disproved guard is not valid.** It says nothing about the product, for example because the client was at its
CPU limit. Its point is gray on the charts, and its other expectations are not counted. The expected range does not depend on the guards: it is
made from all results that have not failed. If the only results out of the range are not valid ones, the answer is `unsure` and not a fail. The tab `Charts` of a job has the filter `Load out of bounds` with the charts that have a disproved expectation, or where a third of the
results is not valid, and the list of the expectations in the details of a test. A line has no expectation if its tests have no `expected`,
no `speedup` and no `expectations`.

A guard with `"unsure": true` is softer: if it is disproved, the result stays valid for all other checks, and only the load client or the
test env is unsure. One such result of a chart is enough. perftrackerlib uses it since 0.28.0 for
[a limit that holds the product back](../tutorial/README.md#a-limit-that-holds-the-product-back). The reason of the worst result is shown, so it can tell
which container it is.

In `/results/`, a cell has two more items: the counts of its test `{"proved", "disproved", "not_measured", "not_valid"}` or null,
and the list of its failed guards as texts. Each line has the same counts in `expectations`, one for each job. Each job has them
in `expectations` too, with `no_expectation`, the number of its lines that expect nothing. A proved guard is not counted. The test
itself, `/job/<id>/group/0/test/<id>`, has the whole list.

### `rules`: the results in numbers

A test can say in numbers what its results must be. This is `"rules"`, each field is optional:

    "rules": {"slower": {"500000": 60, "1000000": 130}, "scaling": {"until": 8, "efficiency": 0.5}, "connections": {"hold": 50000},
              "errors_allowed": 0, "dimension": "data", "because": {"slower": "the index gets deeper"}}

| Field | Meaning |
|-------|---------|
| `slower` | At these places of the X axis a request may be [so many percents slower](../tutorial/README.md#2-how-much-slower-with-more-data) than at the start. The start is the median of the first 3 results, and the result at a place is the median of the 3 nearest ones |
| `scaling` | The rate with N workers is at least the rate of one, `min(N, until)` times, multiplied by `efficiency` |
| `connections` | `hold`: so many connections must be open without a failed one |
| `errors_allowed` | Percents of the requests that may fail, 0.01 without it |
| `variation` | By how many percents a typical result may be away from the trend of its line |
| `dimension` | What grows along the X axis if its unit does not tell it: `data`, `workers` or `connections` |
| `because` | The reasons of `slower`, `scaling`, `connections`, `errors_allowed` and `variation`, up to 500 characters each |

### `background_load`

`"background_load"` tells if the tested system was quiet when the test started:

    "background_load": {"quiet": false, "wait": 30, "after": "Write, 64 workers", "limit": {"cpu": 0.3, "disk": 5000000}, "samples": [[0.25, 1.8, 90000000]]}

`wait` is the time in seconds from the end of the test before it, which is `after`. `limit` is the CPU cores and the bytes per second of
the disk that are still quiet, and a sample has the seconds, the cores and the bytes per second. perftrackerlib sends both since 0.24.0, see
`ptStep(slower=, scaling=, connections=)` and `ptGrowthSuite.run(quiet=)`.

### `style`: how a chart looks

`"style"` of a test is how to draw its chart. Each field is optional, and without it the page decides:

| Field | Values | Default, higher is better | Default, lower is better |
|-------|--------|---------------------------|--------------------------|
| `line` | `solid`, `dashed`, `dotted` | `solid` | `solid` |
| `shading`, the area under the line | `true`, `false` | `true` | `false` |
| `shading_color` | `#rrggbb` | The color of the line | The color of the line |
| `shading_transparency` | 0 to 100 | 85 | 85 |
| `background` | `#rrggbb` | White | White |
| `background_transparency` | 0 to 100 | 0 | 80 |

A color or a transparency of the shading turns the shading on. perftrackerlib sends `style` and `speedup` since 0.21.0, see
`ptStyle`, `ptTest`, `ptStep` and `ptResult`.

The gear on the tab `Charts` has the settings of the charts: the shading, the line and the transparency of the background,
separately for the charts where higher and lower is better, `Group by workers`, `Show expected range`, the number of charts in a
row, and what a card has: `First to last`, `Range`, `Expected`, the buttons `Confirm problem`, `Ignore problem` and `Needs rerun`, and the height of its
chart in pixels, from 40 to 600. A chart of 120 pixels or higher has the numbers on its axes. The page shows a change at once, and then asks where to keep it: for the user, for this job, or for everyone. The first of these
that has a setting decides, then the style of the test, and then the default. `Auto` is the style of the test or the default. Any
user who is signed in can change the settings of a job and of everyone. Without a login, the own settings stay in the browser.
The API is `GET` and `PATCH /api/v1.0/<project id>/chart_settings/`:

```json
{"scope": "job", "job": 1, "settings": {"higher_line": "dashed", "lower_transparency": 50, "columns": null}}
```

The scope is `user`, `job` or `all`, and `null` removes a setting.

### The names of the tests

The page of a job puts its charts into panels by the beginning of their names, up to two levels, and a click on the name of a panel closes it.
`Filler, fixed load: create a task, rate` is in the panel `Filler`, and there in `Filler, fixed load`. A comma, a colon and a
dash between spaces end a part of a name. A panel needs at least two groups of tests.

### Notes

[Notes](../tutorial/README.md#notes) are texts in Markdown about a suite, a job, a test, or one point of a test. A person leaves them on the pages, an
AI model with the tool `add_note` of MCP, a script with the REST API, and a suite in its upload:

```bash
curl -H 'Content-Type: application/json' -d '{"suite": "Shop", "text": "Runs each night"}' http://localhost:8033/api/v1.0/1/note/
curl -H 'Content-Type: application/json' -d '{"job": 42, "group": "Disk", "tag": "Read, latency", "text": "The cache was cold"}' http://localhost:8033/api/v1.0/1/note/
curl 'http://localhost:8033/api/v1.0/1/note/?suite=Shop&with_jobs=1'
```

`note/<id>` reads, changes (`PATCH`) or deletes (`DELETE`) one, the last two need a login. A note about a test of the job can have its
`category`, then it is about this point only. `notes` of a job and of a test in an upload is a list of texts, `suite.addNote()` and
`test.addNote()` of perftracker-lib fill it. The next upload of the job replaces only such notes, the ones of people and models stay. An
exported job has its notes, and their texts say who has written them. The notes about a suite are not in the file.

## How the server decides

An answer is also unsure if the suite expects something that the run has not measured. A group of tests has the worst verdict of its charts,
and a job has the worst one of its groups.

### What a person says about a verdict

The guide tells [what the buttons do](../tutorial/README.md#what-to-do-with-a-problem). In the API all of it is a `problem`:

| `kind` | `status` | What it is |
|---|---|---|
| `problem` | `open`, `closed` | A confirmed verdict |
| `problem` | `ignored` | The verdict is fine. The lists do not have it, only `status=ignored` and `status=any` return it |
| `rerun` | `open`, `closed` | A request to run the tests again. It can't be ignored |

- Without a `title`, `POST problem/` writes the title and the `description` from the verdicts of `tests`. If `tests` have no results, it is an error.
- An open and an ignored problem are about the next jobs of the project too: the same `group`, `tag` and `reason`. A closed problem and a request are only
  about the jobs in their `tests`. `add_tests` adds one.
- `DELETE problem/<id>` makes the status `ignored` if it is a problem with `tests`. A request, and a problem without `tests`, are removed. The answer tells
  which one it was: `{"id": 5, "deleted": true, "ignored": true}`.
- In `verdicts/<job id>/summary/` each expectation has its `reason`, its `tests` (the lines that are not OK), `confirmation` (`null`, `open`, `closed` or
  `ignored`), `problem` and `rerun`. `shown` of a row has a letter for each check, as `answers` has: the same one, or `o`, `c` and `i` for the three
  confirmations. `answers` do not depend on people.
- The kinds `bug` and `expected` of the older versions are not known any more. The update of the database makes an open and an ignored problem from them.

A request is closed when a job ends, or its results are uploaded, and all of this is so:

- the job began later than each job of the request, in the same project, and has the same product, suite and computer. The versions, the infra profile and
  the deployment are not compared. If the computer of a job is not known, nothing is closed
- it has the same `group` and `tag`, with each point of the X axis that the old line has. The numbers of the amount of data can differ by 10%. If the X axis is
  not an amount of data, the numbers of `volume` of the two jobs are compared so
- the expectations of the `reason` are proved for this line, and none of them fails, is unsure or not valid. Without a `reason` these are all
  expectations of the line

Then PerfTracker writes the number of the job at the end of the `description`.

### Points out of the zone

The guide tells [when a point out of the zone is a problem](../tutorial/README.md#when-is-a-point-out-of-the-zone-a-problem), and what a **glitch** is.
PerfTracker decides it for each line of a chart. The details:

- A point is just out of the zone if it is out by a tenth of the threshold or less: up to 22% with a threshold of 20%.
- A result with errors does not count as 3 times worse than expected, it is in the filter `Test errors` already.
- `"tolerance": 10` in `expected` allows 10% of the results of the line in place of 5%. With `"tolerance": 0` a glitch is a problem too, for
  example for a chart of lost data.
- `zero`, `below-X`, `above-X`, `limit` and `speedup` have glitches too.
- In a chart that the suite expects nothing from, the last result is checked if there are at least 6. It is a problem of the check
  `Volume scale` if it is 2 times worse than the line before it, and worse than each result before it.

### Many charts, one problem

If the load of many charts is out of the same bound, it is one problem with all these charts, and one decision covers them. A decision
that is made in the summary covers only its reason: a problem with temporary files does not hide that the same chart has become slow. A
decision from a chart covers the whole chart. Such a check has glitches as a chart does, but a bound with `=`, for example no deadlocks,
has none. The results with a failed guard are left out of the other checks, and a chart is unsure only if they are a third of its
results or more. If many charts have a glitch at the same place of the X axis, the page tells it once: the reason is rather the computer.

### A run that broke

It is one problem. If the server dies, all tests after that have errors. When a run ends with errors in at least 10
charts, and at least 80% of the results from the first of them are bad, the page of the job tells where it began. These results are not
compared with the expected zones, and the number on a card is the last result without errors.

### Where more workers stop to help

It is the smallest number of workers such that no bigger one gives 25% more throughput, if the tests have at least twice as many. The latency next to it is from the test
with the same name: `Create a task, rate` and `Create a task, latency`. This is not a problem by itself, so nobody has to decide about it.

### Noise

The noise is [not the growth](../tutorial/README.md#noise-is-not-degradation), and the guide tells [how it is measured](../tutorial/README.md#how-it-is-measured).
The smooth line goes through the two neighbours of a result, at the real places of the X axis: it is a straight line, a logarithm or a power.
One glitch does not count in a line with five results or more. It is measured for rates and latencies, and for any other metric with a rule.
With `"variation": 15` in `rules` up to 15% is OK, up to 1.2 times the bound is unsure, and more is a fail. If a line has more than 10%, a point that
is out of its zone by less than the noise makes `Volume scale` unsure and not a fail.

### Difference between runs

The [difference between runs](../tutorial/README.md#difference-between-runs) of a job is how much its charts differ from other main runs of the same suite,
profile, host, product and version. A main run has at least a third of the tests of the biggest one of the last 10 runs. It can have ended early: a long run that
broke says more than a short one that did not. If the version ends with `+changes`,
the code was not committed and can differ between the runs, so the difference is only shown and does not make a problem unsure.

A [typical problem](../tutorial/README.md#new-typical-or-unstable) is in at least a half of the last 8 main runs. The verdicts, charts and runs of a suite are of one
environment, because runs with another profile, deployment or host can't be compared.

## Dashboards of the test suites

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
- The menu `Actions` of a comparison has the dashboards of its jobs. If a dashboard has the variable `comparison` too, there is one
  link for all jobs of a saved comparison: its value is a regular expression, use it like `{run=~"${comparison:raw}"}`.
  Other dashboards have a link for each job.
- The latest version wins, for all jobs. The uids `perftracker`, `perf-run`, `perf-results`, `perf-chart` and `perf-env` belong to PerfTracker,
  and a dashboard that somebody has made in Grafana is never replaced.
- An administrator can see and delete the dashboards on the admin site, they disappear from Grafana too.

If a test has a link with the name `Grafana: this chart by data size` (or `Grafana chart`, the name before perftrackerlib 0.8.0), e.g. `http://localhost:8032/grafana/d/perf-chart?var-run=5cc0b364&var-chart=Reads`,
its chart on the comparison page gets a Grafana icon. The dashboard shows one job (`var-run`), and PerfTracker
adds the comparison to the link (`var-comparison`), so that the user can select another job of it. The jobs also need a link with
`var-run`. The list of comparisons for the filters of Grafana is in the metric `perf_comparison`, from `/metrics/comparisons`.

## Source code of a suite

A suite can send its own code, then people see how each expectation is configured (`View code` in the details of an expectation) and what a
command runs (`View test code` below the command line of a test). perftrackerlib does it since 0.24, if the suite does not run with
`--pt-no-code`. It is an artifact of the job with the `kind` `source`, one JSON file:

    {"version": 1,
     "files": [{"path": "tests/perf/suite.py", "language": "python", "text": "..."}, {"path": "tests/perf/k6/get.js", "language": "javascript", "text": "..."}],
     "charts": [{"group": "Orders", "tag": "Read, 8 workers", "rules": {"scaling": [[0, 12, 14, "SCALING"]], "test": [[0, 40, 44, ""]]}}],
     "scripts": [{"container": "perf_client", "seen": "/scripts/get.js", "file": 1}]}

- `rules`: the places in the files, each one is `[number of the file, first line, last line, name]`. The names of the rules are `expected`, `limit`,
  `speedup`, the fields of `"rules"`, and `expect: ` with the `what` of an item of `"expectations"`. `test` is the test itself.
- `scripts`: `seen` is the path in the command line of a test.
- Everybody who can open the job can read the code. perftrackerlib hides the full paths, and the texts that are assigned to names like `password`.

## The addresses that the pages use

`<project id>` 0 means all projects where it makes sense. The guide has [examples](../tutorial/README.md#examples).

| Method and address after `/api/v1.0/<project id>/` | What |
|---|---|
| `GET results/?jobs=1,2,3` | All results of the jobs side by side |
| `GET job/<job id>/log/` | The executed tests of a job, the newest first |
| `GET history/?tests=1,2&jobs=3` | Scores of the same tests in the latest jobs of the suite, and in the given jobs |
| `GET job/?q=words` | Jobs that have all the words, also `ids=`, `suite=`, `env=` (the name of the first node of the environment), `host=`, `with_logs=1`. `with_filters=1` adds the suites and the environments of all jobs |
| `PATCH job/<job id>` | Change `title`, `product_name`, `product_ver`, `suite_ver`, `links` or `deleted`, the results are not touched |
| `GET comparison/?job=<job id>` | Comparisons that have the job |
| `PATCH comparison/<id>` | Change `title`, `jobs`, `baseline` or `deleted` |
| `GET problem/`, `POST problem/` | Search and create problems: `status`, `kind`, `search`, `jobs`, `page`, `per_page`, see [what a person says](#what-a-person-says-about-a-verdict) |
| `GET problem/<id>`, `PATCH problem/<id>`, `DELETE problem/<id>` | A problem: `kind`, `status`, `title`, `description`, `links`, `tests`, `add_tests`, `remove_tests`. A test can have a `reason`, which the decision covers: a check, `3`, or one expectation of it, `8:CPU`, as in `reason` of `verdicts/<job id>/summary/`. Without it the decision covers the whole chart |
| `GET verdicts/?jobs=1,2` | The verdicts of up to 25 jobs that have ended, `run_difference=1` adds the difference between runs of each line. `variation` is the noise, how much the lines jump: a typical one and the worst one. `causes` are the failed checks of the load with their charts, `moments` the places where many charts have a glitch |
| `GET verdicts/<job id>/summary/` | The table of the page of a job: each test with its answers, its problems, and all its expectations with what was measured. It works for a running job too |
| `GET suite/?search=words&page=1`, `GET suite/<id>` | The suites with the verdicts of their latest full runs, and one suite with its lines and runs |
| `GET hw_lock/timeline/` | Hosts and their bookings from the last days to the next ones, unless `HOST_BOOKING` is `false` |
| `GET job/<job id>/usage/?tests=1,2,3` | The load during these tests, with one value for each of them, at most 60 tests |

`PATCH` and `POST` of this table take a JSON object with the `Content-Type: application/json`, and `deleted: false` restores
a deleted job or comparison.

## Types of the uploads

The formats of the uploads and the words of PerfTracker are types of the [Global Type System](https://github.com/GlobalTypeSystem/gts-spec):

| Address | What |
|---|---|
| `GET /api/v1.0/schema/` | All types, and the values of the fixed lists |
| `GET /api/v1.0/schema/gts.pt.perftracker.core.job.v0~` | The JSON Schema of a type |
| `GET /api/v1.0/schema/gts.pt.perftracker.core.job.v0~?bundle=1` | The same with all types that it needs, so any validator of JSON Schema can check an upload before it is sent |

- `job.v0~` is the upload of a job, `test.v0~` a test in it. They have `profile.v0~` and the types of `expectation.v0~`: the expected shape or
  level of a chart, the load, and the rules in numbers. `job_export.v0~` is `manifest.json` of an exported job.
- `verdict.v0~`, `check.v0~`, `measure.v0~`, `problem_kind.v0~` and `confirmation.v0~` are the fixed lists. An upload has the short `code` of a value,
  for example `proved`. `problem.v0~` is a problem of the API.

All types have the version 0: they can still change, also in a way that is not compatible. The types are types of Rust, a field is written only there: a job, its nodes and its tests in
`crates/perftracker-gear/src/job_upload.rs`, the others in `contract.rs` next to it. The server reads an upload into the type, stores it and
returns it. An import checks `manifest.json` in the same way. After a change there, `UPDATE_SCHEMAS=1 cargo test -p perftracker-gear --lib gts`
writes the files in `crates/perftracker-gear/schemas` for other languages.

The outer fields of a job, a node and a test can also be as the old suites send them, for example a number in a text. The schemas do not describe
that. `crates/perftracker-server/tests/e2e/uploads.json` has all such forms and what the server does with them. After a change that is meant to
change it, `UPDATE_UPLOADS=1 cargo test -p perftracker-server uploads` writes the file.

The vendor of these types is `pt`. `registration_policy` in `config/perftracker.yaml` allows it: a server with an own copy of this file needs it too.
The registry of the types refuses values with the version 0, so it has only the types. The values of the fixed lists are in `/api/v1.0/schema/`.
