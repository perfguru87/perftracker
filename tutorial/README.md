<!--
About this file, for its authors. It is the guide of PerfTracker: people read it on GitHub, and the server shows it as the page of the
button "?" (crates/perftracker-gear/src/guide.rs makes the HTML). GitHub does not show these comments, the server needs them:

  part: NAME                      the next chapters are under this name in the contents
  id: NAME                        the short id of the next chapter, for the links to it in PerfTracker
  class: NAMES, label: TEXT       how the next paragraph, list or table looks in PerfTracker
  charts: NAMES                   the charts of charts.json, "two" and "three" are how many are side by side
  tools                           the tools of MCP, the server shows its own list
  users, no users                 PerfTracker shows only one of them: is there a login or not
  github                          it is only here, PerfTracker does not show it
  site                            the opposite: HTML that only PerfTracker shows

A link to a chapter has its title, as everywhere on GitHub: [Your first run](#your-first-run). PerfTracker changes it to the short id.
The address http://localhost:8033 becomes the address of the server, and 0 in links
like http://localhost:8033/0/job/ becomes the project.

Do not edit what is between "contents", "charts" and "tools": run "make tutorial" after a change of a heading or of charts.json, and
UPDATE_TUTORIAL=1 cargo test -p perftracker-gear --lib guide
after a change of the tools of MCP.
-->

# How PerfTracker works

<!-- class: lead -->
This guide is for everybody. You do not need to know anything about performance testing. Read the first part from top to
bottom, it takes about 10 minutes. Come back to the other parts when you need them.

<!-- github -->
> This is the guide that PerfTracker shows when you click `?` in the right top corner of a page. There the charts show the values under
> the mouse, here open "Show the numbers" below a chart. `http://localhost:8033` is an example: use the address of your PerfTracker.
<!-- /github -->

<!-- class: gd-links -->
[Run my first test](#your-first-run) ·
[Read a result](#the-page-of-a-job) ·
[REST API](http://localhost:8033/docs) ·
[Connect an AI assistant (MCP)](#mcp-for-ai-assistants)

<!-- contents -->
**Start here**

- [What is PerfTracker?](#what-is-perftracker)<br>
  [Questions that it answers](#questions-that-it-answers)
- [Performance testing in 5 minutes](#performance-testing-in-5-minutes)<br>
  [Rate and latency](#rate-and-latency) · [What is p95?](#what-is-p95) · [Workers, and the limit of a product](#workers-and-the-limit-of-a-product) · [The typical flow](#the-typical-flow)
- [The glossary](#the-glossary)
- [Your first run](#your-first-run)<br>
  [Step 1. Install the library](#step-1-install-the-library) · [Step 2. Write a suite](#step-2-write-a-suite) · [Step 3. Run it](#step-3-run-it) · [Step 4. Look at the result](#step-4-look-at-the-result)

**Read the results**

- [The page Home](#the-page-home)
- [The page of a job](#the-page-of-a-job)<br>
  [The status of a job](#the-status-of-a-job)
- [How to read a chart](#how-to-read-a-chart)<br>
  [Common shapes and what they mean](#common-shapes-and-what-they-mean) · [Change how the charts look](#change-how-the-charts-look)
- [Compare two runs](#compare-two-runs)<br>
  [Before you believe the difference](#before-you-believe-the-difference)

**The main ideas**

- [Fillers and probes](#fillers-and-probes)<br>
  [Rounds](#rounds) · [Rules](#rules) · [Fixed load and progressive load](#fixed-load-and-progressive-load) · [Names of the tests](#names-of-the-tests)
- [Profiles](#profiles)<br>
  [Why we need them](#why-we-need-them) · [Use profiles in a suite](#use-profiles-in-a-suite) · [Common mistakes](#common-mistakes)
- [Where a job ran](#where-a-job-ran)<br>
  [See them](#see-them) · [See what differs](#see-what-differs) · [See what a suite can do](#see-what-a-suite-can-do) · [Send them from a suite](#send-them-from-a-suite)
- [Expectations](#expectations)<br>
  [1. The shape of a chart](#1-the-shape-of-a-chart) · [When is a point out of the zone a problem?](#when-is-a-point-out-of-the-zone-a-problem) · [2. How much slower with more data](#2-how-much-slower-with-more-data) · [3. What more workers give](#3-what-more-workers-give) · [4. The worst result that is still fine](#4-the-worst-result-that-is-still-fine) · [5. What happens inside the product](#5-what-happens-inside-the-product) · [6. How much the results may jump](#6-how-much-the-results-may-jump) · [Guards: can I trust the result?](#guards-can-i-trust-the-result) · [A limit that holds the product back](#a-limit-that-holds-the-product-back) · [How to choose the numbers](#how-to-choose-the-numbers)
- [Verdicts](#verdicts)<br>
  [The answers](#the-answers) · [The nine checks](#the-nine-checks) · [New, typical, or unstable?](#new-typical-or-unstable) · [A run that broke](#a-run-that-broke) · [Where more workers stop to help](#where-more-workers-stop-to-help) · [What to do with a problem](#what-to-do-with-a-problem) · [Notes](#notes)
- [Background load](#background-load)<br>
  [Where it comes from](#where-it-comes-from) · [What PerfTracker checks](#what-perftracker-checks)
- [Noise](#noise)<br>
  [Noise is not degradation](#noise-is-not-degradation) · [How it is measured](#how-it-is-measured) · [How to make it smaller](#how-to-make-it-smaller)
- [Difference between runs](#difference-between-runs)

**Write your own suite**

- [A complete example](#a-complete-example)<br>
  [Run it](#run-it) · [What you will see](#what-you-will-see) · [The parts of a suite](#the-parts-of-a-suite) · [Useful options](#useful-options) · [While it runs](#while-it-runs)
- [Test a web server](#test-a-web-server)<br>
  [Metrics and Grafana](#metrics-and-grafana)
- [Checklist](#checklist)<br>
  [Before a run](#before-a-run) · [After a run](#after-a-run) · [Common mistakes](#common-mistakes-1)

**Connect other programs**

- [REST API](#rest-api)<br>
  [Examples](#examples) · [Who can use it](#who-can-use-it)
- [MCP, for AI assistants](#mcp-for-ai-assistants)<br>
  [Connect your assistant](#connect-your-assistant) · [What you can ask](#what-you-can-ask) · [The tools](#the-tools) · [Tools that change something](#tools-that-change-something) · [How programs find it](#how-programs-find-it)

**Help**

- [Questions and problems](#questions-and-problems)<br>
  [My job is not in the list](#my-job-is-not-in-the-list) · [All my verdicts are "–"](#all-my-verdicts-are-) · [The new version is much faster. Good?](#the-new-version-is-much-faster-good) · [Two runs of the same version are very different](#two-runs-of-the-same-version-are-very-different) · [An option from this guide does not work](#an-option-from-this-guide-does-not-work)
- [List of words](#list-of-words)
<!-- /contents -->

<!-- part: Start here -->

<!-- id: what -->
## What is PerfTracker?

A program can work correctly and still be too slow. PerfTracker helps you to see **how fast** your product is, and **when it
becomes slower**.

There are two parts:

- **perftracker-lib** is a Python library. You use it to write or just report performance tests written on whatever other framework like [k6](https://k6.io/) and such. It runs the tests and sends the results.
- **PerfTracker** is this web site. It keeps the results, draws charts, compares runs, and tells you what looks wrong.

<!-- class: flow, label: From a test to an answer -->
1. **Your test suite**<br><span>A Python file that uses perftracker-lib</span>
2. **Your product**<br><span>The suite sends work to it and measures the time</span>
3. **PerfTracker**<br><span>Gets the numbers and keeps them</span>
4. **You**<br><span>See charts and answers: OK, or a problem</span>

<!-- id: questions -->
### Questions that it answers

- Is the new version slower than the old one?
- Does the product become slow when it has a lot of data?
- How many users can work at the same time?
- Can I trust this result, or did something else use the resources of the test environment?

<!-- id: basics -->
## Performance testing in 5 minutes

Think about a small cafe. Customers come, order coffee, and wait. A performance test asks two simple questions about it.

<!-- id: rate-latency -->
### Rate and latency

| Word | In the cafe | In a program | What is better |
|---|---|---|---|
| **Rate** | How many coffees per hour | How many requests per second | Higher ↑ |
| **Latency** | How long one customer waits | How long one request takes, in milliseconds (ms) | Lower ↓ |

In PerfTracker, each chart has an arrow: **↑** means higher is better, **↓** means lower is better.

<!-- id: p95 -->
### What is p95?

Not all requests take the same time. Most are fast, and a few are slow. The average hides the slow ones. So we use **p95**: 95 of 100
requests were faster than this time, and 5 were slower.

<!-- charts: p95 -->
![How long 100 requests took](charts/p95.svg)

95 requests took 70 ms or less. The other 5 were slower, up to 100 ms. The average is about 35 ms, and it does not show the slow ones.

<details><summary>Show the numbers</summary>

| ms | Requests |
|---|---|
| 10 | 8 |
| 20 | 24 |
| 30 | 29 |
| 40 | 18 |
| 50 | 10 |
| 60 | 4 |
| 70 | 2 |
| 80 | 2 |
| 90 | 2 |
| 100 | 1 |

</details>
<!-- /charts -->

In the same way, **p50** is the middle: half of the requests were faster. **p99** shows the slowest 1 of 100.

<!-- id: workers -->
### Workers, and the limit of a product

A **worker** is a program that acts like one user or API client: it sends a request, waits for the answer, and sends the next one. With 8 workers,
8 requests are in work at the same time.

More workers give a higher rate, but not forever. One day the product gets saturated. After this point, the rate stays the same, and
the requests only wait longer. In the cafe: with one barista, 50 customers do not get coffee faster than 10. They only stand in a longer line.

<!-- charts two: knee-rate knee-latency -->
<table>
<tr>
<td width="50%" valign="top">

![Rate](charts/knee-rate.svg)

Up to 8 workers the rate grows. After that the product is full.

<details><summary>Show the numbers</summary>

| workers | Rate |
|---|---|
| 1 | 1,000 |
| 2 | 1,900 |
| 4 | 3,500 |
| 8 | 5,200 |
| 16 | 5,600 |
| 32 | 5,700 |
| 64 | 5,600 |

</details>

</td>
<td width="50%" valign="top">

![Latency](charts/knee-latency.svg)

After 8 workers the requests only wait longer.

<details><summary>Show the numbers</summary>

| workers | Latency |
|---|---|
| 1 | 1 |
| 2 | 1.05 |
| 4 | 1.14 |
| 8 | 1.54 |
| 16 | 2.86 |
| 32 | 5.6 |
| 64 | 11.4 |

</details>

</td>
</tr>
</table>
<!-- /charts -->

<!-- id: typical-flow -->
### The typical flow

Performance work is usually a loop:

1. **Test.** Run the suite on the current version of the product. This run is your [baseline](#compare-two-runs).
2. **Know what you test.** Check which operations the suite runs, with how much data and how many workers, and on what environment.
3. **Check that you can trust the results.** There are no errors, the results do not jump (see [Noise](#noise)), repeated runs give close numbers,
   and the test client machine is not the limit.
4. **Find what is wrong.** Read the [verdicts](#verdicts) and the charts.
5. **Improve.** Change the product, preferably one thing at a time.
6. **Test again.** Use the same suite, computers, settings, and amount of data.
7. **Compare** with the baseline. Did it get better? Did something else get worse? Then continue from step 4.

<!-- id: words -->
## The glossary

You will see these terms on every page.

| Word | What it means | Example |
|---|---|---|
| **Suite** | A Python file with tests of one product | Tests of an online shop |
| **Test** | One thing that we measure | Find an order |
| **Job** | One run of a suite. It has a number, like #42 | The run of last night |
| **Result** | One number from a test. It is one point on a chart | 950 orders per second |
| **Line** | The results of one test, from the first to the last point | Find an order, 8 workers |
| **Volume** | How much data the product has at this moment | 200,000 orders |
| **Comparison** | Two or more jobs on the same charts | Before and after a change |
| **Baseline** | The job that others are compared with | The last released version |
| **Project** | A group of jobs, for example of one team | Default project |

More words are in the [list of words](#list-of-words) at the end.

<!-- id: first-run -->
## Your first run

You need Python 3.9 or newer.

<!-- id: install -->
### Step 1. Install the library

```bash
pip install perftrackerlib
```

<!-- id: first-suite -->
### Step 2. Write a suite

Save this file as `first_suite.py`. It measures how fast Python turns numbers into text.

```python
import time
from optparse import OptionParser

from perftrackerlib.client import ptSuite, ptTest

suite = ptSuite(suite_name="My first suite", suite_ver="1.0", product_name="My product",
                product_ver="1.0", project_name="Default project")
parser = OptionParser()
suite.addOptions(parser)                 # adds --pt-url, --pt-title and others
options, _ = parser.parse_args()
suite.handleOptions(options)             # uses them

LOOPS = 100000
begin = time.time()
for number in range(LOOPS):              # this is the work that we measure
    str(number)
seconds = time.time() - begin

suite.addTest(ptTest("Number to text", group="Python", metrics="loops/sec",
                     scores=[LOOPS / seconds], loops=LOOPS))
suite.upload()                           # sends the results to PerfTracker
```

<!-- id: first-start -->
### Step 3. Run it

```bash
python3 first_suite.py --pt-title="My first run" --pt-url=http://localhost:8033
```

If there is an error about the project, look at the name of your project on this site, and add `--pt-project="Its name"`.

<!-- id: first-look -->
### Step 4. Look at the result

Open the page [Jobs](http://localhost:8033/0/job/). Your run is the first one in the table. Click on its title. Then run the suite again and
compare the two numbers. They are not equal, although nothing has changed. It is the [difference between runs](#difference-between-runs).

<!-- part: Read the results -->

<!-- id: home -->
## The page Home

The page [Home](http://localhost:8033/0/home/) shows what needs attention:

- jobs that crashed, hang or have errors,
- regressions with tests that became worse,
- results that wait for a [decision](#what-to-do-with-a-problem), and open bugs,
- hosts that somebody has locked for longer than planned.

It also has the jobs of the last 7 days on each host, and the latest comparisons and jobs. If the same suite ran several times with the same title and
profile, only the last run counts. So a successful run removes the failed one from the list.

<!-- id: job-page -->
## The page of a job

The top of the page describes the run and sums up the answers. The results are below, in tabs.

| Look at | What it tells you |
|---|---|
| **Four cards under the title** | `Configuration`: the product, the suite and perftracker-lib, with their versions. `Environment`: the host, the infra [profile](#profiles) and the deployment. `Tests metrics`: the tests, the failed ones, the 5xx API errors, the server errors and the [noise](#noise). `Execution`: the duration, the DB volume and the number of API requests. If somebody has asked to run a test again, `Needs rerun` is here too. Put the mouse on a value to see more |
| **Verdicts by check** | How many tests fail each check, have an open problem, are unsure, or have no answer. Click a number to see these tests. See [Verdicts](#verdicts) |
| **Environment** | The hosts, virtual machines and containers, with their CPU, memory and disk limits and their load during the job |
| **Tab Summary** | One row for each test, with the answers of all checks. Start here. Click an answer to see why. The buttons above the table show only the failed, unsure, or ignored tests, or the ones with a problem. The badges are explained below the table |
| **Tab Charts** | All results as charts. The button `To check` shows only the charts with points out of the expected zone |
| **Tab Data view** | The same results as a table with numbers |
| **Tab Test log** | The executed tests, the newest first |
| **Tab Test output** | The text that the suite has printed. You can read it while the job runs |
| **Actions** | Compare with another job, export, edit, pause, stop, or delete. Open the server log, if the job has one |
| **Actions, Job details** | A panel on the right: the data volume, the parameters, the files, the command line, the comparisons with this job, the deployment and its settings, the environment and the open problems. See [Where a job ran](#where-a-job-ran) |

In the tab `Summary`, each column has a filter, for example all tests with a fail in `Volume scale`. Click a test to open it. The charts are on
the left. All expectations are on the right: what was expected, what was measured, and the answer. The address of the page remembers the filters and the
opened test, so you can send a link to them.

<!-- id: job-status -->
### The status of a job

| Status | What it means |
|---|---|
| Running | The suite works now. You see the progress and the time that is left |
| No heartbeat | The suite does not answer. Maybe its computer sleeps, or the network is down |
| Paused | A person paused it. You can resume it from `Actions` |
| Waiting for a lock | It waits until another job frees its host or its suite |
| Completed | The suite has finished. This does **not** mean that the results are good |
| Aborted | The suite stopped because of an error. Look at the tab `Test output` |
| Cancelled | A person stopped it |

<!-- id: charts -->
## How to read a chart

A chart shows how one tested metric changes. Move the mouse over a chart in this guide to see the values.

<!-- charts: anatomy -->
![Find an order, latency](charts/anatomy.svg)

Up to 450,000 orders the time stays the same. Then it grows. This needs attention: something works differently when there is more data.

<details><summary>Show the numbers</summary>

| orders in the database | Latency |
|---|---|
| 50,000 | 20 |
| 100,000 | 19.6 |
| 150,000 | 20.5 |
| 200,000 | 20.1 |
| 250,000 | 19.4 |
| 300,000 | 20.6 |
| 350,000 | 20.2 |
| 400,000 | 19.9 |
| 450,000 | 21 |
| 500,000 | 24.8 |
| 550,000 | 29 |
| 600,000 | 34 |

</details>
<!-- /charts -->

<!-- class: keys -->
1. **The arrow.** ↓ means that lower is better. Always look at it first: a line that goes up is bad here, but it is good for a rate.
2. **The vertical axis (Y)** is the result. Here it is the time of one request.
3. **The horizontal axis (X)** is what changes from point to point. Here it is the number of orders in the database.
4. **The green zone** is what the author of the test expects.
5. **A red point** is out of the zone.

<!-- id: shapes -->
### Common shapes and what they mean

The shape of a line often tells more than its numbers. These charts show a latency, so lower is better.

<!-- charts three: s-flat s-grow s-stick s-glitch s-end s-jumps -->
<table>
<tr>
<td width="33%" valign="top">

![Flat](charts/s-flat.svg)

More data, the same time. Very good.

<details><summary>Show the numbers</summary>

| orders in the database | Latency |
|---|---|
| 50,000 | 20.2 |
| 100,000 | 19.6 |
| 150,000 | 20.5 |
| 200,000 | 19.9 |
| 250,000 | 19.4 |
| 300,000 | 20.3 |
| 350,000 | 20.1 |
| 400,000 | 19.8 |
| 450,000 | 20.6 |
| 500,000 | 19.5 |
| 550,000 | 20.2 |
| 600,000 | 20 |

</details>

</td>
<td width="33%" valign="top">

![Grows evenly](charts/s-grow.svg)

Two times more data takes about two times longer. Often the product reads all data. Maybe an index is missing.

<details><summary>Show the numbers</summary>

| orders in the database | Latency |
|---|---|
| 50,000 | 8.05 |
| 100,000 | 11.4 |
| 150,000 | 15.5 |
| 200,000 | 18.7 |
| 250,000 | 21.9 |
| 300,000 | 26.3 |
| 350,000 | 29.7 |
| 400,000 | 32.9 |
| 450,000 | 37.6 |
| 500,000 | 39.7 |
| 550,000 | 44.4 |
| 600,000 | 47.6 |

</details>

</td>
<td width="33%" valign="top">

![Flat, then grows](charts/s-stick.svg)

Something is full after 350,000 orders. For example the data does not fit in the memory any more.

<details><summary>Show the numbers</summary>

| orders in the database | Latency |
|---|---|
| 50,000 | 15.1 |
| 100,000 | 14.8 |
| 150,000 | 15.3 |
| 200,000 | 15 |
| 250,000 | 14.7 |
| 300,000 | 15.2 |
| 350,000 | 15 |
| 400,000 | 21.8 |
| 450,000 | 29.6 |
| 500,000 | 35.4 |
| 550,000 | 43.4 |
| 600,000 | 50 |

</details>

</td>
</tr>
<tr>
<td width="33%" valign="top">

![One bad point](charts/s-glitch.svg)

The line came back. This is an accident, a glitch. Usually you can ignore it.

<details><summary>Show the numbers</summary>

| orders in the database | Latency |
|---|---|
| 50,000 | 20.2 |
| 100,000 | 19.6 |
| 150,000 | 20.5 |
| 200,000 | 19.9 |
| 250,000 | 19.4 |
| 300,000 | 48 |
| 350,000 | 20.1 |
| 400,000 | 19.8 |
| 450,000 | 20.6 |
| 500,000 | 19.5 |
| 550,000 | 20.2 |
| 600,000 | 20 |

</details>

</td>
<td width="33%" valign="top">

![The last point is bad](charts/s-end.svg)

Nobody knows if the line comes back. Run a longer test.

<details><summary>Show the numbers</summary>

| orders in the database | Latency |
|---|---|
| 50,000 | 20.2 |
| 100,000 | 19.6 |
| 150,000 | 20.5 |
| 200,000 | 19.9 |
| 250,000 | 19.4 |
| 300,000 | 20.3 |
| 350,000 | 20.1 |
| 400,000 | 19.8 |
| 450,000 | 20.6 |
| 500,000 | 19.5 |
| 550,000 | 20.2 |
| 600,000 | 52 |

</details>

</td>
<td width="33%" valign="top">

![Jumps up and down](charts/s-jumps.svg)

This is a lot of noise. You can't trust it. Make the test longer, and close other programs.

<details><summary>Show the numbers</summary>

| orders in the database | Latency |
|---|---|
| 50,000 | 32.2 |
| 100,000 | 17.5 |
| 150,000 | 40.6 |
| 200,000 | 25.9 |
| 250,000 | 13.3 |
| 300,000 | 36.4 |
| 350,000 | 30.1 |
| 400,000 | 21.7 |
| 450,000 | 42.7 |
| 500,000 | 15.4 |
| 550,000 | 34.3 |
| 600,000 | 28 |

</details>

</td>
</tr>
</table>
<!-- /charts -->

<!-- id: chart-settings -->
### Change how the charts look

The tab `Charts` has a small card for each chart. You can change what you see:

- **One chart:** click the icon next to `Grafana` to make it big. There you see what is expected from each line, and you can hide lines.
- **`Lines` above the charts** hides a number of workers in all charts.
- **The gear** has the settings: the lines, the colors under them, how many charts are in a row, and what is on a card. `Show expected range` shows the
  green zones. `Group by workers` puts the charts for 1, 8 and 64 workers on one card.

After a change of the settings, PerfTracker asks where to keep it: for you, for this job, or for everyone.

<!-- id: compare -->
## Compare two runs

You changed the product. Is it faster now? Run the same suite before and after the change, then:

1. Open the new job.
2. Click `Actions`, then `Compare with…`, and choose the old job. The old job is the **baseline**.
3. Each chart now has a line for each job, and the difference in percent.

<!-- charts: compare -->
![Search orders, latency](charts/compare.svg)

At the start both versions are equal. With 600,000 orders the new version is about 50% slower. A test with little data does not show this.

<details><summary>Show the numbers</summary>

| orders in the database | #41, version 1.0, the baseline | #42, version 1.1 |
|---|---|---|
| 50,000 | 20.1 | 20.1 |
| 100,000 | 21.2 | 22.8 |
| 150,000 | 23.4 | 26.7 |
| 200,000 | 24.4 | 29.2 |
| 250,000 | 25.5 | 31.7 |
| 300,000 | 27.8 | 35.9 |
| 350,000 | 29.1 | 38.7 |
| 400,000 | 30.2 | 41.3 |
| 450,000 | 32.7 | 45.7 |
| 500,000 | 32.9 | 47 |
| 550,000 | 35.3 | 51.5 |
| 600,000 | 36.5 | 54.1 |

</details>
<!-- /charts -->

<!-- id: compare-rules -->
### Before you believe the difference

- **The profile and the hardware/infrastructure must be the same.** Otherwise the difference can come from them and not from
  your change.
- **The deployment and the settings must be the same too.** Open the list of the jobs at the top of the comparison. It shows what
  [differs](#see-what-differs) between the jobs.
- **Compare at the same volume.** The number at 200,000 orders and the number at 1 million orders are different questions.
- **The difference must be bigger than the usual difference between runs.** If two equal runs differ by 5%, then a change of 3% means nothing.

To keep a comparison and send its link to other people, use `Actions`, `New comparison`.

<!-- part: The main ideas -->

<!-- id: fillers -->
## Fillers and probes

Many products are fast when they have small volume of data. The problems come later, when there is a lot of data. So a good suite does two things again and
again: it **adds data**, and it **measures**.

| | Filler | Probe |
|---|---|---|
| **What it does** | Adds data. The volume grows | Works with the data that is already there. The volume stays the same |
| **Examples** | Create orders, upload files | Get an order, search, update |
| **How long** | Until it has added a fixed number of items, a **batch** | A fixed time, or a fixed number of requests |
| **The question** | How fast does the product take new data? | How fast does it work when it has so much data? |

Think about a library with books. A filler brings new books. A probe asks: "How long do I need to find one book now?"

<!-- id: rounds -->
### Rounds

The suite repeats its tests in **rounds**. Each round adds one batch, and gives one new point on every chart.

<!-- site
<div class="rounds" role="img" aria-label="In each round the filler adds 100,000 orders, then the probes measure. The volume is 100,000, then 200,000, then 300,000 orders">
  <div><b>Round 1</b><span class="f">Filler: add 100,000 orders</span><span class="p">Probe: find an order</span><span class="p">Probe: search</span><i style="--w:33%">100,000 orders</i></div>
  <div><b>Round 2</b><span class="f">Filler: add 100,000 orders</span><span class="p">Probe: find an order</span><span class="p">Probe: search</span><i style="--w:66%">200,000 orders</i></div>
  <div><b>Round 3</b><span class="f">Filler: add 100,000 orders</span><span class="p">Probe: find an order</span><span class="p">Probe: search</span><i style="--w:100%">300,000 orders</i></div>
</div>
-->

<!-- github -->
![In each round the filler adds 100,000 orders, then the probes measure. The volume is 100,000, then 200,000, then 300,000 orders](charts/rounds.svg)
<!-- /github -->

All charts have the same X axis: the volume. So you can read them together: "With 300,000 orders, adding is still fast, but the search is three
times slower".

<!-- charts two: filler probe -->
<table>
<tr>
<td width="50%" valign="top">

![Filler: add orders, rate](charts/filler.svg)

Adding orders is as fast as at the start.

<details><summary>Show the numbers</summary>

| orders in the database | Rate |
|---|---|
| 100,000 | 4,230 |
| 200,000 | 4,120 |
| 300,000 | 4,300 |
| 400,000 | 4,180 |
| 500,000 | 4,080 |
| 600,000 | 4,270 |
| 700,000 | 4,220 |
| 800,000 | 4,150 |
| 900,000 | 4,320 |
| 1,000,000 | 4,100 |

</details>

</td>
<td width="50%" valign="top">

![Probe: search, latency](charts/probe.svg)

But the search is slower in each round.

<details><summary>Show the numbers</summary>

| orders in the database | Latency |
|---|---|
| 100,000 | 6.02 |
| 200,000 | 11.9 |
| 300,000 | 18.2 |
| 400,000 | 24 |
| 500,000 | 29.6 |
| 600,000 | 36.3 |
| 700,000 | 42.1 |
| 800,000 | 47.7 |
| 900,000 | 54.8 |
| 1,000,000 | 59.3 |

</details>

</td>
</tr>
</table>
<!-- /charts -->

<!-- id: filler-rules -->
### Rules

- A probe should not change the volume noticeably. If it creates data, it is better to remove it, but a small leftover that does
  not affect the results is fine.
- You choose the order of the tests. A usual order is: fillers first, then probes.
- There can also be a test that **deletes** data. Put a filler after it, to bring the data back.
- A small batch gives more points, but the run takes longer.

<!-- id: load-kinds -->
### Fixed load and progressive load

A probe can have one of two kinds of load:

| | Fixed load | Progressive load |
|---|---|---|
| **Workers** | Always the same number, for example 8 | More data means more workers, for example 5% of all customers |
| **What grows** | Only the data | The data and the number of users |
| **The question** | Is the same work slower with more data? | Can the product serve more and more users? |

With a progressive load, a higher latency is normal: more users wait for each other. If you are not sure, use a fixed load. It is easier to understand.

<!-- id: names -->
### Names of the tests

PerfTracker makes groups from the beginning of the names. We recommend this pattern:

```text
Filler, fixed load: add orders, rate
Probe, fixed load: find an order, latency, 8 workers
Probe, progressive load: search, latency, 5% of all customers
```

Do not change a name without a reason. If a name changes, PerfTracker can't compare this test with old jobs.

<!-- id: profiles -->
## Profiles

Throughput and latency of a web service depend on the resources of its servers and database. So results are meaningful only together with
these resources, and two runs are comparable only if the resources match.

A **profile** is a named set of limits for the containers of the test environment: how many processors (CPU), how much memory, and how fast the disk is. For
example, the profile `small` can mean:

| Container | CPU | Memory | Disk |
|---|---|---|---|
| Load client (it sends the requests) | 4 | 2 GB | No limit |
| Server | 2 | 8 GB | No limit |
| Database | 2 | 8 GB | 3,600 operations and 80 MB per second |

The names and the numbers are not fixed. The author of each suite chooses them.

<!-- id: why-profiles -->
### Why we need them

- **Every run is the same.** A strong computer does not hide a problem, because the product gets only its limits.
- **You can model the target deployment.** Give the containers the resources that the product has in production.
- **You learn what more power gives.** Run the suite with `small`, then with `medium`, and look at the difference.

<!-- charts: profiles -->
![Find an order, rate, with three profiles](charts/profiles.svg)

With 1 worker all profiles are equal: one request can't use more than one CPU. With many workers, two times more CPUs give almost two times more requests. So the CPU is the limit of this product.

<details><summary>Show the numbers</summary>

| workers | large, 8 CPUs | medium, 4 CPUs | small, 2 CPUs |
|---|---|---|---|
| 1 | 1,050 | 1,030 | 1,000 |
| 2 | 2,000 | 1,950 | 1,850 |
| 4 | 3,900 | 3,700 | 3,400 |
| 8 | 7,400 | 6,600 | 4,200 |
| 16 | 12,500 | 8,000 | 4,300 |
| 32 | 14,800 | 8,100 | 4,300 |
| 64 | 15,000 | 8,050 | 4,250 |

</details>
<!-- /charts -->

> **Compare only jobs with the same profile and the same environment,** unless one of them is what you study. An environment can be
> of any scale: from one machine that runs the client and the server in Docker to a fleet of client and server nodes. PerfTracker also separates them: on the
> page [Suites](http://localhost:8033/0/suite/), runs with another profile or in another environment have their own history and their own verdicts.

<!-- id: use-profiles -->
### Use profiles in a suite

Give the list of profiles to the suite. Then it has the option `--profile`, and the page of the job shows the profile:

```python
import json

from perftrackerlib.containers import ptDocker, ptProfiles
from perftrackerlib.growth import ptGrowthSuite

profiles = ptProfiles({
    "common": {"client": {"cpus": 4, "memory_gb": 2}},          # the same in every profile
    "profiles": {
        "small": {"about": "2 CPUs and 8 GB",
                  "server": {"cpus": 2, "memory_gb": 8},
                  "database": {"cpus": 2, "memory_gb": 8, "disk_iops": 3600, "disk_mbps": 80}},
        "medium": {"about": "4 CPUs and 16 GB",
                   "server": {"cpus": 4, "memory_gb": 16},
                   "database": {"cpus": 4, "memory_gb": 16, "disk_iops": 6000, "disk_mbps": 150}},
    },
}, default="small")

suite = ptGrowthSuite("Shop", unit="orders", batch=1000, target=10000, profiles=profiles)
options = suite.parse()

docker = ptDocker()
docker.check(suite.profile)                 # stops if a container needs more than Docker has
with open("limits.json", "w") as file:      # the limits for Docker Compose
    json.dump(suite.profile.composeFile(docker.dataDisk("postgres:18")), file)
```

`disk_iops` is how many times per second the container may read from the disk, and also how many times it may write. If your disk has two
different limits, use `disk_read_iops` and `disk_write_iops` instead (perftrackerlib 0.31.0).

Start your containers with these limits, and choose the profile when you run the suite:

```bash
docker compose -f compose.yaml -f limits.json up -d
```

```bash
python3 shop_suite.py --profile medium --pt-url=http://localhost:8033
```

If your suite is not a `ptGrowthSuite`, set the limits yourself, and only tell PerfTracker the name:

```python
suite.env_profile = {"name": "small", "about": "2 CPUs and 8 GB"}
```

<!-- id: profile-mistakes -->
### Common mistakes

- **The load client is the bottleneck.** It does not have enough resources, or it has limits of its own, and can't load the server well. The product
  is underloaded, and the results describe the client. Give the client spare resources, and check that it can send more load.
- **All limits together are bigger than the host.** Then the containers take the CPU from each other.
- **The profile keeps its name, but its limits change.** Old and new jobs look comparable, but they are not. Give the changed profile a new name.

<!-- id: where -->
## Where a job ran

A result is true only for the place where the test ran. PerfTracker keeps three things about this place. Each of them can change every result.

| Thing | The question | Example |
|---|---|---|
| **Environment** | Which hosts, virtual machines and containers ran the test, and with which resources? | A host with 16 CPUs. The database has a limit of 2 CPUs and 8 GB |
| **Deployment** | Which parts does the product have, and how many of each? | 3 servers, and a database with 2 replicas |
| **Configuration** | Which settings does each part have? | PostgreSQL has `shared_buffers` of 2 GB |

The [profile](#profiles) is a part of the environment: it is the name of the limits.

<!-- id: where-see -->
### See them

On the page of a job:

- The card `Environment` under the title names the host, the infra profile and the deployment. A click on the name of a profile or a
  deployment opens it on the page of the suite.
- The lower card `Environment` shows how much CPU and memory the containers got, and how much they used. It also shows the requests to the
  disk per second: reads go up from the middle, writes go down. `Unlim` means that there is no limit. Click the title to see a table
  of all hosts, virtual machines and containers. A switch shows charts of the load over the time of the job.
- `Actions`, `Job details` opens a panel. Its section `Deployment and configuration` has a block for each part of the
  product: its software, mode, instances, where it runs, what it uses, and its configurations. The button `Settings` opens all settings of one
  configuration. You can search them, and `Not default` shows only the changed ones, if the suite knows the defaults. The section
  `Environment` has all that is known about each node: the system, the software, the hardware and the files.

<!-- id: where-differs -->
### See what differs

A comparison shows what differs between its jobs in each of the three things. If the jobs differ, the closed list of the jobs says it, for example
`! Differs: configuration 2`. Open the list of the jobs, then click `Environment`, `Deployment` or
`Configuration`. You see only the rows that differ.

The page of a job with a baseline shows the same, under the title `What differs from the baseline`.

> **"Not known" does not mean "the same".** If a job does not tell its deployment or its settings, PerfTracker can't know if they differ.

On the page [Suites](http://localhost:8033/0/suite/), runs with another deployment have their own history, like runs with another
profile.

<!-- id: suite-page -->
### See what a suite can do

The page [Suites](http://localhost:8033/0/suite/) has one row for each suite: its infra profiles, deployments, verdicts, the main problem and the
last job. Click a suite. At the top are its description, version, source code and last jobs, then all its infra profiles and deployments next to each
other, and the options of its command line. The panel `Verdict trends` shows how much of its tests each of the last
jobs has done, and what part of the done ones fail, are unsure or have no answer. It is in percent, so you can compare a job that was interrupted with a
full one. The bars of a job that still runs are striped. Below are the tabs `Tests`, `Problems`, `Charts`, `Coverage` and
`Runs`. In `Tests`, click a test to see its command line, everything that is expected from it, and its last jobs. An expectation is
`Own` if the author of the suite has written it, and `Standard` if it is a rule of PerfTracker.

> **The suite tells all this itself.** If it has not, you see only what its jobs had.

<!-- id: where-send -->
### Send them from a suite

A `ptGrowthSuite` with profiles sends the environment and a simple deployment itself: each container is one part. For another
deployment, describe it:

```python
from perftrackerlib.deployment import ptDeployment

deployment = ptDeployment("3 servers, database with replicas")
deployment.add("server", "Shop", instances=3, mode=ptDeployment.REPLICATED, uses=["database"])
deployment.add("database", "PostgreSQL", "16.4", instances=3, mode=ptDeployment.PRIMARY_REPLICA)
suite.setDeployment(deployment)     # suite is a ptSuite. For a ptGrowthSuite: suite.describe(..., deployment=deployment)
```

Read the settings from the running product, not from the file that you wanted to use:

```python
from perftrackerlib.configs import ptConfig

suite.addConfig(ptConfig.fromPostgres(connection))                   # all settings of PostgreSQL
suite.addConfig(ptConfig.fromFile("server.yaml", "server"))          # a file: JSON, YAML, TOML, INI, or name = value
suite.addConfig(ptConfig.fromDict({"pool": {"size": 20}}, "server", "Connection pool"))
for config in stack.configs(suite.nodes):                            # ptDockerStack: each container, and the kernel
    suite.addConfig(config)
```

There are also readers for MySQL, Redis, the variables of a process, one container, and the kernel of Linux.

> **Passwords are not sent.** The library sends `***` in place of the value of a setting with a name like
> `password`, `secret`, `token` or `key`. Use `skip=["tokens.*"]` to leave settings out.

<!-- id: expectations -->
## Expectations

A test gives a number: 45 ms. Is this good? The number can't tell. A person who knows the product can. An **expectation** is this knowledge, written
in the suite. Then PerfTracker checks it in every run, and you do not need to look at hundreds of charts.

A good expectation has three parts:

1. **What** should happen: "Finding an order takes the same time when there are more orders".
2. **A number**: "not more than 20% away".
3. **Why** you think so: "it is found by its number, and there is an index".

The reason is important. When the check fails, the reason shows where you were wrong: maybe the index is not used.

All expectations are optional. Start with the shape of the most important charts, and add more later.

<!-- id: exp-shape -->
### 1. The shape of a chart

Say how the line should look. PerfTracker draws the green zone itself, you do not need to know the level.

```python
yield ptStep("Find an order", self.measure, charts=[...], expected="flat", threshold=20)
```

| `expected` | The line should |
|---|---|
| `"flat"` | Stay on the same level |
| `"linear-growing"` | Grow evenly, like a straight line |
| `"linear-stick"` | Be flat first, and grow evenly later |
| `"zero"` | Always be 0, for example lost orders |
| `"below-100"`, `"above-100"` | Be 100 or less, or 100 or more. You choose the number |

`threshold` is how far a point can be from the expected line, in percent. For the first three shapes it is 20 if you do not set it, for the others it is 0. For the first three shapes, a result that is better than
expected is fine, unless you set `strict=True`.

<!-- id: exp-tolerance -->
### When is a point out of the zone a problem?

One bad point can be an accident: something else took the resources for a second. So PerfTracker looks at the whole line:

<!-- charts two: tolerated problem -->
<table>
<tr>
<td width="50%" valign="top">

![A glitch: not a problem](charts/tolerated.svg)

One point is out of the zone, and the next one is fine again.

<details><summary>Show the numbers</summary>

| orders in the database | Latency |
|---|---|
| 50,000 | 20.2 |
| 100,000 | 19.6 |
| 150,000 | 20.5 |
| 200,000 | 19.9 |
| 250,000 | 19.4 |
| 300,000 | 20.3 |
| 350,000 | 39 |
| 400,000 | 19.8 |
| 450,000 | 20.6 |
| 500,000 | 19.5 |
| 550,000 | 20.2 |
| 600,000 | 20 |

</details>

</td>
<td width="50%" valign="top">

![The line does not come back: a problem](charts/problem.svg)

The last points are out of the zone, and each one is worse.

<details><summary>Show the numbers</summary>

| orders in the database | Latency |
|---|---|
| 50,000 | 20.2 |
| 100,000 | 19.6 |
| 150,000 | 20.5 |
| 200,000 | 19.9 |
| 250,000 | 19.4 |
| 300,000 | 20.3 |
| 350,000 | 20.1 |
| 400,000 | 19.8 |
| 450,000 | 20.6 |
| 500,000 | 25.5 |
| 550,000 | 32.2 |
| 600,000 | 38 |

</details>

</td>
</tr>
</table>
<!-- /charts -->

- **Not a problem:** one bad point with a good point after it. This is a **glitch**. But if there are many of them, a third of the line or
  more, the line is not stable, and that is a problem.
- **A problem:** the last point is clearly out of the zone, because nothing shows that the line comes back.
- **A problem:** the last three points are out, even a little.
- **A problem:** bad points that are not glitches, if they are 5% of the line or more. Points just out of the zone count only in a row of three.
- **A problem:** points that are not glitches and are three times worse than expected.

You can change the 5% with `tolerance`. With `tolerance=0` every bad point is a problem. A line without any expectation is
a problem too, if its last result is suddenly two times worse than the steady results before it.

<!-- id: exp-slower -->
### 2. How much slower with more data

Sometimes slower is fine, but not too much. Say it for the volumes that matter to you:

```python
yield ptStep("Search orders", self.measure, charts=[...],
             slower={500_000: 60, 1_000_000: 130},      # in percent, compared with the start
             because="the page has 50 rows, only the index gets bigger")
```

This means: with 500,000 orders, a request may be 60% slower than at the start. With 1 million orders, 130% slower. A rate that is two times
lower is 100% slower. Up to 10 points over the number is **unsure**, more is a **fail**.

<!-- charts: slower -->
![Search orders, latency](charts/slower.svg)

The start is about 20 ms. So the limit is 32 ms up to 500,000 orders, and 46 ms up to 1 million. The search is too slow from 900,000 orders on.

<details><summary>Show the numbers</summary>

| orders in the database | Latency |
|---|---|
| 100,000 | 20 |
| 200,000 | 21 |
| 300,000 | 22.6 |
| 400,000 | 24.5 |
| 500,000 | 26 |
| 600,000 | 29.5 |
| 700,000 | 34 |
| 800,000 | 40 |
| 900,000 | 48 |
| 1,000,000 | 55 |

</details>
<!-- /charts -->

<!-- id: exp-scaling -->
### 3. What more workers give

```python
from perftrackerlib.rules import ptScaling

yield ptStep("Find an order", self.measure, charts=[...],
             scaling=ptScaling(until=8, efficiency=0.5))
```

Up to 8 workers, each worker must give at least half of the rate of a single worker. After 8 workers, the rate must not fall below this level.
Example: one worker makes 1,000 requests per second. Then 8 workers must make 1,000 × 8 × 0.5 = 4,000 or more.

<!-- charts: scaling -->
![Find an order, rate](charts/scaling.svg)

The measured rate is always above the dashed line, so the check is OK.

<details><summary>Show the numbers</summary>

| workers | Measured rate | The lowest rate that is fine |
|---|---|---|
| 1 | 1,000 | 500 |
| 2 | 1,900 | 1,000 |
| 4 | 3,500 | 2,000 |
| 8 | 5,200 | 4,000 |
| 16 | 5,600 | 4,000 |
| 32 | 5,700 | 4,000 |
| 64 | 5,600 | 4,000 |

</details>
<!-- /charts -->

The test must also run with **one** worker, or there is nothing to compare with. Instead of a formula, you can give the numbers:
`speedup={8: 4}` means that 8 workers give at least 4 times the rate of one. A result up to 10% below what is needed is **unsure**.

<!-- id: exp-limit -->
### 4. The worst result that is still fine

A flat line can still be too slow. If you have a requirement, write it as a limit. A good limit for a big server is wrong for a small one, so
limits can depend on the [profile](#profiles) and on the environment. A result over the limit is a problem, unless it is a glitch:

```python
from perftrackerlib.limits import ptResultLimits

suite = ptGrowthSuite(..., profiles=profiles, limits=ptResultLimits({
    "common": {"*find an order, latency*": 200},                  # everywhere, in ms
    "profiles": {"small": {"*find an order, latency*": 100}},     # only with this profile
}))
```

<!-- id: exp-load -->
### 5. What happens inside the product

<!-- class: ver -->
Needs [metrics](#metrics-and-grafana)

You can also say what the server and the database should do during a test:

```python
from perftrackerlib.expect import ptExpect

yield ptStep("Find an order", self.measure, charts=[...], expect=[
    ptExpect("Disk requests: database", "reads", "<", 500, because="the order is in the memory"),
    ptExpect("Rows read", "scanned", "<", 10, per_request=True, because="it is found by its number"),
])
```

<!-- id: exp-variation -->
### 6. How much the results may jump

PerfTracker checks the [noise](#noise) of every rate and latency without your help. If you know how steady a test must be, say it with `variation`:

```python
yield ptStep("Find an order", self.measure, charts=[...],
             variation=15, because="the answer is in the cache")      # in percent
```

Then more than 15% is a **fail**, and not only a warning. Up to 18% it is **unsure**, because it is too close to say. Use a bigger number for a
test that jumps by its nature.

<!-- id: guards -->
### Guards: can I trust the result?

A **guard** is an expectation about the test itself, and not about the product. If a guard fails, the result says nothing about the product.
A `ptGrowthSuite` has standard guards without your help, and they need no metrics. The ones for the load client need a container of the
load client in the profile:

- **Load client:** its CPU is below 80% of its limit, it is stopped by the limit less than 5% of the time, its memory is below 90%.
- **Test environment:** the Docker host has its CPU below 90% and its memory below 95%. The machine around Docker has its CPU below 90%.

A guard that fails in a third of the results or more gives the answer **warning**. Fix the reason and run again. The answer is **unsure** if a
third of the results are close to the bound, or if the load ran for less than 3 seconds.

Add your own guards to the standard ones. A list without `GUARDS` replaces them:

```python
from perftrackerlib.guards import GUARDS

suite.run(tests, guards=GUARDS + [
    ptExpect("CPU: client", "throttled", "<", 1, because="a client at its limit sends too little"),
])
```

<!-- id: low-limits -->
### A limit that holds the product back

The server may use 1 CPU, and it uses all of it. But 80% of the 16 CPUs around it are free. Then you have measured the limit, and the product can probably do more.
Every suite checks this by itself, for the CPU, the memory and the disk:

- a container uses more than **80%** of its limit,
- and more than **40%** of the same resource is free in the environment around it.

Then `Test env` is **unsure**. The page says `The CPU limit does not hold the product back` as the expectation, and `Held back in 5 of 7 results` as the real data.
Below it you see which container it is, and which limit to raise. The small chart shows how much CPU was free around the container. It is 0% if no container was at its limit.
The result stays valid. If you want to test exactly this limit, turn the check off:

```python
from perftrackerlib.guards import GUARDS, LIMITS

suite.run(tests, guards=[g for g in GUARDS if g not in LIMITS])
```

<!-- id: good-expectations -->
### How to choose the numbers

- **Good:** from a requirement ("the page must open in 200 ms"), or from how the product works ("it uses an index").
- **Bad:** copy the numbers of the last run. Then the test only says that nothing has changed.
- **"I don't know" is a good answer.** Run without an expectation, look at the chart, understand it, and then write one.
- **Never make a limit wider only to hide a red mark.**

<!-- id: verdicts -->
## Verdicts

A **verdict** is the answer of PerfTracker: is this test as expected? You see the verdicts on the tab `Summary` of a job. Each row is a test, and
each column is a check:

<!-- class: pn tw mock, label: Example of the summary of a job -->
| Test | Test env | Background load | Load client | Errors | Volume scale | Concurrency | Connections | Noise | Custom check |
|---|---|---|---|---|---|---|---|---|---|
| Add orders | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | – | ✓ | ✓ |
| Find an order | ✓ | ✓ | ! warning | ✓ | ✓ | ? unsure | – | ✓ | ✓ |
| Search orders | ✓ | ✓ | ✓ | ✓ | ✕ fail | ✓ | – | ✓ | ✕ fail |

How to read this example: "Add orders" is fine. "Find an order" is not clear, because the load client was too busy. "Search orders" has a real
problem: it becomes too slow with more data. Click a row to see what was expected, what was measured, and the reason.

<!-- id: answers -->
### The answers

| Answer | What it means | What to do |
|---|---|---|
| ✓ | OK, it was checked and it is as expected | Nothing |
| ✕ fail | The product is not as expected | Open the row and [decide](#what-to-do-with-a-problem) what it is |
| ! warning | The results can't be trusted: the load client or the environment was at its limit, something else was running before the tests, or the results jump too much. The reason can be outside of the product | Fix the reason, then run again |
| ? unsure | PerfTracker can't decide. The test was too short, the value is very close to the limit, or nobody said what is fine | Read the reason in the row. Often you need a longer test or an expectation |
| – | This test can't answer this question, or there is no data | Nothing, if this is what you want |

> **"–" does not mean OK.** It means that nobody has checked it.

<!-- id: checks -->
### The nine checks

First look at the three left columns. If they have a warning, do not trust the others.

| Check | The question | Without your help | What you can add |
|---|---|---|---|
| **Test env** | Did the environment have free resources? | CPU and memory around the containers, and [limits that are too low](#a-limit-that-holds-the-product-back) | Your own guards |
| **Background load** | Was something else running before the test? | With profiles, each step waits until the containers of the product are quiet, and tells if they were not | `quiet` in `suite.run()` |
| **Load client** | Could the load client send enough load? | Its CPU and memory, see [Guards](#guards-can-i-trust-the-result) | Your own guards |
| **Errors** | Did the requests succeed? | Not more than 0.01% of the requests fail. No errors in the logs, no stopped containers | `errors_allowed` |
| **Volume scale** | Is it still fast with more data? | Up to 20% slower than at the start is OK, more is unsure | `expected`, `slower`, limits |
| **Concurrency** | Do more workers do more work? | More workers must not lower the rate by more than 10%. If 8 workers give less than 2 times the rate of one, it is unsure | `scaling`, `speedup` |
| **Connections** | How many clients can stay connected? | No connection fails | `connections` |
| **Noise** | Do the results follow a trend, or do they jump? | Up to 10% from the trend is OK, up to 20% is unsure, more is a warning. See [Noise](#noise) | `variation` |
| **Custom check** | Did the product work inside as you think? | Nothing | `expect` |

Your own guards and `expect` on the load of the product need [metrics](#metrics-and-grafana). Without metrics they are not measured.

<!-- id: new-typical -->
### New, typical, or unstable?

On the page of a suite, the tab `Problems` looks at its last big runs together. Each problem has a label:

| Label | What it means |
|---|---|
| <span class="v w">New</span> | It was fine in an earlier run. Look at it first: something has changed |
| <span class="v w">First check</span> | No earlier run has checked it |
| <span class="v w">Typical</span> | It is in at least half of the last runs. It is not new, but it is still a problem |
| <span class="v w">Critical</span> | From one moment to the end, almost all results have errors. The product or the test broke |
| <span class="v n">Not valid</span> | The test had a problem, so the results can't be trusted |
| <span class="v n">Unstable</span> | It comes and goes, it is smaller than the usual [difference between runs](#difference-between-runs), or the last run is unsure about it |
| <span class="v g">Fixed</span> | It is fine in the last two runs |

<!-- id: broken-run -->
### A run that broke

Sometimes the server dies in the middle of a run. Then all tests after that have errors. This is one problem, and not a hundred. The page of the job tells
where it began, and does not compare these results with what is expected.

<!-- id: enough-workers -->
### Where more workers stop to help

More workers help only until the product is [saturated](#workers-and-the-limit-of-a-product). The page of a job tells this number of workers next to the
verdicts, also if the suite expects nothing. It is not a problem by itself, so nobody has to decide about it.

<!-- id: decide -->
### What to do with a problem

PerfTracker finds problems, but a person decides. Open a test in the tab `Summary`, and click an expectation that is not OK. The buttons are below its
chart:

| Button | Use it when | What happens |
|---|---|---|
| `Confirm` | The product, the suite or the configuration must be fixed | It becomes an open problem on the page [Problems](http://localhost:8033/0/problem/) |
| `Ignore` | The result is fine for you | The verdict counts as OK, in the next jobs too. If the expectation is wrong, change it in the suite |
| `Needs rerun` | You do not trust this result | It puts a request on the page [Problems](http://localhost:8033/0/problem/) |

You do not have to write anything. PerfTracker fills in the title, the numbers, the charts and the link to the job. Later you can add a link to your
issue tracker.

So a verdict has two states. The first one is what PerfTracker has found: fail, warning or unsure. The second one is what a person has said:

| Badge | What it means | What you can do |
|---|---|---|
| ☐ Problem | It is confirmed, and it is not fixed yet. Later runs show it too, so nobody has to decide it again | `Close problem` when it is fixed, or `Delete problem` if it is not a problem |
| ☑ Problem | It is confirmed and fixed: somebody has closed it. If a later run has the same verdict, somebody has to decide again | `Re-open problem`, or `Delete problem` |
| ⊘ Ignored | It is not a problem. It counts as OK, in the next jobs too | `Confirm`, if it is a problem after all |

`Delete problem` takes the problem away from the page `Problems`, and the verdict is ignored from then on.

`Needs rerun` does not start the test: run the suite yourself. The card `Execution` of the job shows how many requests wait. PerfTracker closes a request
when the same test has passed in a newer job. That job must have the same product, the same suite, the same computer and the same amount of data. Their
versions can be different.

At the right end of the same row are two buttons with icons. `View code` shows how the suite sets this expectation. `AI prompt` opens a text for an AI
agent that can see your code: what is wrong, the numbers, and where to look first. Read it, copy it, and give it to the agent. The cause can be in the
product, in the suite, in the test or in the configuration.

If many charts are over the same limit of the load, for example the CPU of the client, it is one problem, and one decision covers all of them.

<!-- id: notes -->
### Notes

A **note** is a short text about a suite, a job or one test. Write what other people should know: "The database was new", or "The network was slow
this day". It is not a decision, and it changes no answer.

- **You** click `Add a note` on the page of a suite, in the menu `Actions` of a job, or in the details of a test.
- **An AI assistant** can leave a note too, see [MCP](#mcp-for-ai-assistants). The page says that an AI model has written it.
- **A suite** can send notes with its results: `suite.addNote("The database was new")` or `test.addNote("The cache was cold")`.
  It needs a perftracker-lib that has `addNote`.

The page of a suite shows the notes about the suite and about all its jobs.

<!-- id: background-load -->
## Background load

A test must measure only its own work. If something else runs at the same time, the result is about both. This other work is the
**background load**.

<!-- id: background-reasons -->
### Where it comes from

- The test before. After many writes, a database still works: it writes its files and cleans up. The next test then looks slow.
- Jobs on the server side: a backup, a scheduled task, a rebuild of an index.
- Other programs on the same nodes, for example another test.

<!-- charts: background -->
![CPU of the database](charts/background.svg)

Test 1 ends after 7 seconds, but the database is busy for 7 seconds more. If test 2 starts too early, it looks slow, and it is not its fault.

<details><summary>Show the numbers</summary>

| seconds | CPU |
|---|---|
| 0 | 0.1 |
| 1 | 0.1 |
| 2 | 3.4 |
| 3 | 3.6 |
| 4 | 3.5 |
| 5 | 3.7 |
| 6 | 3.5 |
| 7 | 3.6 |
| 8 | 2.2 |
| 9 | 1.8 |
| 10 | 1.9 |
| 11 | 1.6 |
| 12 | 1.2 |
| 13 | 0.5 |
| 14 | 0.1 |
| 15 | 0.1 |
| 16 | 0.1 |
| 17 | 0.1 |
| 18 | 0.1 |
| 19 | 0.1 |
| 20 | 0.1 |

</details>
<!-- /charts -->

<!-- id: background-check -->
### What PerfTracker checks

The suite measures the CPU and the disk of the containers of the product before the first test. Before each next test it waits until they are back
near this level: at most 0.2 CPU cores and 5 MB per second more. If they are still busy after 30 seconds, the test starts anyway, and the check
`Background load` counts it. It is a **warning** if this is so for a third of the tests or more, and **unsure** if it is less, but more than one test.

A suite with [profiles](#profiles) does it without your help. In another one, give the names of the containers:

```python
suite.run(tests, quiet=["shop_server", "shop_database"])
```

> **The check looks only between the tests, and only at these containers.** It does not see a backup that starts in the middle of a test, and work
> that already runs before the first test counts as the normal level. Do not run anything else on the nodes of the test environment during a run.

<!-- id: noise -->
## Noise

The results of one test go up and down, although nothing has changed: 100, 130, 95, 140. This is **noise**. If there is much of it, you can't trust one result,
and you can't see a small change.

<!-- id: noise-growth -->
### Noise is not degradation

A product that becomes slower with more data has a **trend**. The noise is how far the results are from this trend. These are two questions,
and two checks answer them:

<!-- charts two: v-trend v-jumps -->
<table>
<tr>
<td width="50%" valign="top">

![Degradation without noise](charts/v-trend.svg)

It becomes slower with more data, but each result is where you expect it. Volume scale tells it.

<details><summary>Show the numbers</summary>

| orders in the database | Latency |
|---|---|
| 50,000 | 10 |
| 100,000 | 13.4 |
| 150,000 | 16.8 |
| 200,000 | 20.2 |
| 250,000 | 23.6 |
| 300,000 | 27 |
| 350,000 | 30.4 |
| 400,000 | 33.8 |
| 450,000 | 37.2 |
| 500,000 | 40.6 |
| 550,000 | 44 |
| 600,000 | 47.4 |

</details>

</td>
<td width="50%" valign="top">

![Noise without degradation](charts/v-jumps.svg)

It does not become slower, but you do not know the next result. Noise tells it.

<details><summary>Show the numbers</summary>

| orders in the database | Latency |
|---|---|
| 50,000 | 32.2 |
| 100,000 | 17.5 |
| 150,000 | 40.6 |
| 200,000 | 25.9 |
| 250,000 | 13.3 |
| 300,000 | 36.4 |
| 350,000 | 30.1 |
| 400,000 | 21.7 |
| 450,000 | 42.7 |
| 500,000 | 15.4 |
| 550,000 | 34.3 |
| 600,000 | 28 |

</details>

</td>
</tr>
</table>
<!-- /charts -->

| | The results follow the trend | The results jump |
|---|---|---|
| **Flat with more data** | All is fine | `Noise` has a warning |
| **Slower with more data** | `Volume scale` tells it | Both tell it |

<!-- id: noise-measure -->
### How it is measured

PerfTracker compares each result with a smooth line through the results before and after it. The distance of a typical result is the noise of the
line, in percent. So growth does not count, a bend does not count, and one glitch does not count.

- The number is there from **three** results, also while the job runs, and it changes with each new result. With less than **five** results the answer is
  at most **unsure**.
- If a line jumps, a small step out of its zone can be a chance. Then `Volume scale` is **unsure** and not a fail. A step that is bigger than the
  noise is still a fail.

You see it in the column `Noise` of the summary, in the card `Tests metrics`, and for each line of a chart when you open a test.

<!-- id: noise-less -->
### How to make it smaller

- Make each test longer. Measure for at least 5 seconds.
- Remove the [background load](#background-load). It is one of the reasons, but not the only one.
- If it stays, look at the product: a cache that is sometimes empty, a cleanup of the memory, a lock.

<!-- id: between-runs -->
## Difference between runs

Run the same suite two times without any change. The numbers are a little different, for example 100 and 103. Nothing is wrong. If this difference is usually
5%, you can't see a change of 2% between two versions.

PerfTracker measures it from runs of the same suite and the same version of the product in the same environment. It is shown under the summary of a job and
on the page of a suite. A problem that is smaller than this difference is **unsure** and not a fail.

<!-- part: Write your own suite -->

<!-- id: own-suite -->
## A complete example

This suite tests a small shop. It has one filler and two probes. The database is SQLite, which is a part of Python, so you can run it now.
Save it as `shop_suite.py`:

```python id=shop
"""A small shop in SQLite. How fast can it add orders, and how fast can it find them?"""
import functools
import sqlite3
import sys
import time

from perftrackerlib.growth import ptGrowthSuite, ptResult, ptStep

suite = ptGrowthSuite("Shop example", unit="orders", batch=20000, target=400000,
                      quick={"batch": 2000, "target": 20000}, project_name="Default project")
db = sqlite3.connect(":memory:")


class AddOrders:
    """The filler: it adds data"""

    CHART = "Filler, fixed load: add orders, rate"

    def grows(self, options):
        return options.batch                      # so many new orders in each round

    def steps(self, options, size):
        yield ptStep("Add orders", functools.partial(self.measure, options.batch, size),
                     charts=[(self.CHART, self.CHART)], expected="flat", threshold=30)

    def measure(self, batch, size):
        rows = [(number, "customer %d" % (number % 1000)) for number in range(size, size + batch)]
        begin = time.time()
        with db:
            db.executemany("INSERT INTO orders VALUES (?, ?)", rows)
        end = time.time()
        yield ptResult(self.CHART, self.CHART, batch / (end - begin), "orders/sec",
                       loops=batch, begin=begin, end=end)


class FindOrder:
    """A probe: it only reads, so the number of orders stays the same"""

    def __init__(self, name, where, expected):
        self.chart = "Probe, fixed load: %s, latency" % name
        self.query = "SELECT count(*) FROM orders WHERE " + where
        self.expected = expected

    def grows(self, options):
        return 0                                  # a probe adds nothing

    def steps(self, options, size):
        yield ptStep(self.chart, self.measure, charts=[(self.chart, self.chart)], expected=self.expected)

    def measure(self, loops=50):
        begin = time.time()
        for _ in range(loops):
            db.execute(self.query).fetchone()
        end = time.time()
        yield ptResult(self.chart, self.chart, (end - begin) / loops * 1000, "ms", less_better=True,
                       loops=loops, begin=begin, end=end, description=self.query)


if __name__ == "__main__":
    suite.parse()
    db.execute("CREATE TABLE orders (id INTEGER PRIMARY KEY, customer TEXT)")
    suite.describe("My shop", "1.0")              # the product and its version
    sys.exit(suite.run([
        AddOrders(),
        # It uses the primary key, so more orders must not make it slower
        FindOrder("find an order by its number", "id = 100", "flat"),
        # There is no index, so it reads all orders and gets slower
        FindOrder("find the orders of a customer", "customer = 'customer 7'", "linear-growing"),
    ]))
```

<!-- id: run-own -->
### Run it

First a quick run, to check that everything works:

```bash
python3 shop_suite.py --quick --pause 0 --pt-url=http://localhost:8033
```

Then a full run. It has 20 rounds:

```bash
python3 shop_suite.py --pause 0 --pt-title="Shop, full run" --pt-url=http://localhost:8033
```

<!-- id: see-own -->
### What you will see

One probe stays flat, because the database finds the order by its number. The other one gets slower with each round, because there is no index, and the
database must read all orders:

<!-- charts two: own-flat own-grow -->
<table>
<tr>
<td width="50%" valign="top">

![Find an order by its number](charts/own-flat.svg)

With a key: always the same time.

<details><summary>Show the numbers</summary>

| orders in the database | Latency |
|---|---|
| 40,000 | 0 |
| 80,000 | 0 |
| 120,000 | 0 |
| 160,000 | 0 |
| 200,000 | 0 |
| 240,000 | 0 |
| 280,000 | 0 |
| 320,000 | 0 |
| 360,000 | 0 |
| 400,000 | 0 |

</details>

</td>
<td width="50%" valign="top">

![Find the orders of a customer](charts/own-grow.svg)

Without an index: slower and slower. The values depend on your computer.

<details><summary>Show the numbers</summary>

| orders in the database | Latency |
|---|---|
| 40,000 | 1.61 |
| 80,000 | 3.15 |
| 120,000 | 4.89 |
| 160,000 | 6.38 |
| 200,000 | 7.83 |
| 240,000 | 9.72 |
| 280,000 | 11.2 |
| 320,000 | 12.7 |
| 360,000 | 14.7 |
| 400,000 | 15.7 |

</details>

</td>
</tr>
</table>
<!-- /charts -->

Try it: add `db.execute("CREATE INDEX by_customer ON orders (customer)")` after the line with `CREATE TABLE`, run the suite again, and
[compare](#compare-two-runs) the two jobs. Finding is now much faster, but adding is slower. Every index has a price.

<!-- id: parts -->
### The parts of a suite

| Name | What it is |
|---|---|
| `ptGrowthSuite` | The suite. It runs the rounds, knows the progress, and sends the results |
| `grows()` | How many items a test adds in one round. A filler returns the batch, a probe returns 0 |
| `steps()` | The measurements of a test, for example one for each number of workers |
| `ptStep` | One measurement, with its charts and its [expectations](#expectations) |
| `ptResult` | One number: one point on one chart |
| `less_better=True` | Lower is better. Use it for a latency |

<!-- id: options -->
### Useful options

| Option | What it does |
|---|---|
| `--quick` | A very small run, only to check the suite |
| `--batch 1000` | How many items a filler adds in one round |
| `--target 100000` | Stop when the volume is so big |
| `--time-limit` | Stop after some time |
| `--workers 1,8,64` | The numbers of workers, if your tests use them |
| `--pause 2` | Seconds to wait before each step |
| `--profile small` | The [profile](#profiles), if the suite has them |
| `--pt-title "..."` | The title of the job |
| `--pt-product-version "..."` | The version of your product. Always set it |

`python3 shop_suite.py --help` shows all options.

<!-- id: live -->
### While it runs

You do not need to wait for the end. The page of the job shows new points, the progress, the test that runs now, and the output. A suite can print
passwords by mistake, and everybody who can open the job can read its output. To turn it off, use `--pt-no-live-output`.

<!-- id: real-load -->
## Test a web server

For a real server you need a program that sends many requests at the same time. The library works with [k6](https://k6.io):

```python
from perftrackerlib.client import ptTest
from perftrackerlib.load.k6 import ptK6

ptK6.copyHelper("k6")                                  # makes the file k6/pt.js, your script needs it
k6 = ptK6("/tmp/results", scripts_dir="k6")
run = k6.run("get.js", "get-8-workers", url="http://localhost/", workers=8, seconds=10)
suite.addTest(ptTest("Get a page", category="8 workers", metrics="ms, p95", less_better=True,
                     scores=[run.get("http_req_duration", "p(95)")], begin=run.begin, end=run.end))
```

The library has a full example with the script `get.js`: `examples/pt_suite_example_k6.py`.

<!-- id: grafana -->
### Metrics and Grafana

PerfTracker can also show what happened inside of the test environment during a test: CPU, memory, disk, and network. The suite sends these **metrics** if you
give it the option `--metrics-url`. Then each chart has a link to [Grafana](http://localhost:8033/grafana/), a tool that shows them over time. If a test is slow, look
there for a resource that is full.

A suite can also bring its own dashboard of Grafana, with the numbers that are important for your product. The page of the job has a link to it in
`Actions`:

```python
suite.addDashboard("grafana/my-product.json")
```

<!-- id: checklist -->
## Checklist

<!-- id: before-run -->
### Before a run

- [ ] The version of the product is set
- [ ] The profile and the environment are the same as in the job that I will compare with
- [ ] Nothing else loads the environment
- [ ] A quick run works without errors

<!-- id: after-run -->
### After a run

- [ ] The columns `Test env`, `Background load` and `Load client` have no warnings. If they have, stop here and fix this first
- [ ] The column `Errors` is OK. An error page can be very fast, so a good rate with errors means nothing
- [ ] I opened each ✕ and chose `Confirm`, `Ignore`, or `Needs rerun`

<!-- id: mistakes -->
### Common mistakes

- **Testing an empty database.** Everything is fast when there is no data.
- **Looking only at the average.** Look at p95 too.
- **One very short test.** A test of one second shows mostly accidents.
- **Work without a name.** If the suite deletes data between two tests, make it a test too. Otherwise the next test pays for it.

<!-- part: Connect other programs -->

<!-- id: rest -->
## REST API

Everything that you see on this site is also available for programs, as JSON.

<!-- class: gd-links pri -->
[Open the REST API reference](http://localhost:8033/docs) ·
[openapi.json](http://localhost:8033/openapi.json)

The reference has a list of all addresses. The file `openapi.json` has the same list for programs that make API clients.

<!-- id: rest-examples -->
### Examples

The number after `v1.0` is the project. 0 means all projects. The last 5 jobs:

```bash
curl "http://localhost:8033/api/v1.0/0/job/?length=5"
```

All results of the jobs 41 and 42 together:

```bash
curl "http://localhost:8033/api/v1.0/0/results/?jobs=41,42"
```

The verdicts of the job 42:

```bash
curl "http://localhost:8033/api/v1.0/0/verdicts/42/summary/"
```

<!-- id: rest-login -->
### Who can use it

<!-- github -->
**If PerfTracker has users with a login:**
<!-- /github -->

<!-- users -->

Usually, reading and sending results needs no login, but editing jobs and deleting comparisons does. Your administrator can also ask for a login for
everything. A program that needs a login sends a token: `Authorization: Bearer <token>`. The administrator makes tokens, see the README
of PerfTracker.

<!-- /users -->

<!-- github -->
**If PerfTracker has no users:**
<!-- /github -->

<!-- no users -->

Everybody who can open this site can also use the REST API. There is no login here: this PerfTracker works for one user. Your administrator
can turn on users, see the part "Users" in the README of PerfTracker.

<!-- /no users -->

<!-- id: mcp -->
## MCP, for AI assistants

**MCP** (Model Context Protocol) is a standard way to connect AI assistants to other programs. Connect your assistant to PerfTracker, and ask it
questions in your own words.

<p class="mcp-url">The address of the MCP server: <code id="mcp-url">http://localhost:8033/mcp</code></p>

<!-- id: mcp-connect -->
### Connect your assistant

**Claude Code.** Run this command:

```bash
claude mcp add --transport http perftracker http://localhost:8033/mcp
```

Or, for the whole team, save this file as `.mcp.json` in your repository:

```json
{
  "mcpServers": {
    "perftracker": {"type": "http", "url": "http://localhost:8033/mcp"}
  }
}
```

**Codex.** Add this to `~/.codex/config.toml`:

```toml
[mcp_servers.perftracker]
url = "http://localhost:8033/mcp"
```

**Cursor.** Save this file as `.cursor/mcp.json` in your repository:

```json
{
  "mcpServers": {
    "perftracker": {"url": "http://localhost:8033/mcp"}
  }
}
```

**Another assistant.** Choose the type "HTTP" or "Streamable HTTP", and give it the address above.

<!-- id: mcp-ask -->
### What you can ask

- "Is the last job of the suite Shop good? What are the problems?"
- "Compare the jobs 41 and 42. What became slower by more than 10%?"
- "Why did the job 40 fail? Read its output."
- "Was the load client too busy in the job 42?"
- "Find out why the job 42 is slower, and leave a note about it."

<!-- id: mcp-tools -->
### The tools

The assistant chooses the tools itself. The three tools with `api` in their names can use every address of the REST API. With `list_types`
and `get_type` it learns the format of the results, so it can write a correct upload.

<!-- tools -->
| Tool | What it does | Changes something |
|---|---|---|
| `list_projects` | The projects with their numbers. | No |
| `list_jobs` | Jobs, the newest first: title, status, suite, product, host, and numbers of tests and errors. | No |
| `get_job` | One job: its status and progress, versions, command line, links, log files, the environment where it ran, the deployment of the product and the list of its configurations. The results are in get\_results. | No |
| `get_results` | The scores of the tests of a job, or of several jobs side by side. The first job is the baseline: change\_percent is the difference from it, and 'worse' tells if it is in the wrong direction. With several jobs, 'differences' tells what was not the same in their environment, deployment and configuration: it can be the reason of other scores. | No |
| `get_job_summary` | The tests of a job with the answer of each check: test environment, background load, load client, errors, more data, more workers, connections, noise, custom check. Each expectation has what was expected, what was measured, and the reason. By default only the tests with a problem are here, so an empty list is good news. | No |
| `get_verdicts` | What some jobs say about the product, in short: the problems, and if they are new or typical for the suite. | No |
| `list_suites` | The test suites: what they test, their versions, the profiles and the deployments they ran with, and the verdicts of their latest main runs. | No |
| `get_suite` | What a suite is: its description, source code, command line options, profiles, deployments and tests. And what its runs say together: the problems with their history, and the runs. | No |
| `get_job_load` | The CPU, memory, disk and network of the computers and the containers while a job ran. | No |
| `list_api` | All operations of the REST API of PerfTracker. Use it if no other tool can answer. | No |
| `read_api` | Sends GET to an address of the REST API, and changes nothing. {project\_id} 0 is all projects. | No |
| `change_api` | Sends POST, PUT, PATCH or DELETE to an address of the REST API. It can overwrite and delete results: ask the person first. | **Yes** |
| `list_types` | The types of the Global Type System (GTS): the formats of what a suite uploads, the events about the jobs, and the fixed lists of checks, verdicts, confirmations, measures and kinds of problems. | No |
| `get_type` | One type of the Global Type System as a JSON Schema, or one value of a fixed list. Read it before you upload something with change\_api. | No |
| `list_regressions` | The regressions: sets of jobs of the same kind over time, with the first and the last job. Compare these two with get\_results. | No |
| `get_test` | One result with everything that the suite has told about it: description, command line, attributes, scores and links. | No |
| `get_test_history` | The scores of the same test in the latest jobs of its suite, the oldest first. | No |
| `get_job_output` | The last lines that the test suite has printed, also while it runs. | No |
| `list_comparisons` | The saved comparisons, the newest first, with their jobs. Give the jobs to get\_results. | No |
| `list_hosts` | The computers of the test infrastructure, and who has booked them. | No |
| `list_problems` | What people have decided about results of tests. A 'problem' is a confirmed verdict, and 'rerun' is a request to run the tests again. An ignored problem means that the result is fine, it is here only with the status 'ignored'. | No |
| `create_problem` | Confirms verdicts as a problem, asks to run tests again, or tells that a result is fine: then the status is 'ignored'. Other people see it. Without a title, the title and the description are made from the verdicts of the tests. | **Yes** |
| `list_notes` | What people, AI models and suites have written about a suite, a job or a test, the newest first. Read them before you judge a result: somebody can know the reason already. | No |
| `add_note` | Leaves a note about a suite, a job or a test for people and other models: what you have found, or why a result is as it is. It is shown as written by an AI model. A decision about a bad result is not a note, use create\_problem for it. | **Yes** |
| `pause_job` | The suite finishes the test that runs now, and waits before the next one. Its hosts stay locked. | **Yes** |
| `resume_job` | A paused job goes on. | **Yes** |
| `stop_job` | Ends the suite of a running job. It can't be continued, but its results stay. | **Yes** |
<!-- /tools -->

<!-- id: mcp-token -->
### Tools that change something

<!-- github -->
**If PerfTracker has users with a login:**
<!-- /github -->

<!-- users -->

These tools need a token, so that an assistant can't delete a job without the permission of a person. Your administrator makes the token, see the part
about MCP in the README of PerfTracker. Then add it in Claude Code like this:

```bash
claude mcp add --transport http perftracker http://localhost:8033/mcp --header "Authorization: Bearer YOUR_TOKEN"
```

> **A token is like a password.** Do not save it in a repository.

<!-- /users -->

<!-- github -->
**If PerfTracker has no users:**
<!-- /github -->

<!-- no users -->

There is no login on this site, so an assistant can use these tools at once. It can also delete a job. Read what your assistant wants to do
before you allow it.

<!-- /no users -->

<!-- id: mcp-find -->
### How programs find it

Programs that search for MCP servers read [/.well-known/ai-catalog.json](http://localhost:8033/.well-known/ai-catalog.json). It leads to the
[card of this server](http://localhost:8033/mcp/server-card).

<!-- part: Help -->

<!-- id: faq -->
## Questions and problems

<!-- id: faq-missing -->
### My job is not in the list

Check the address in `--pt-url`, and the project at the top of the page. Look for errors in the terminal where the suite ran.

<!-- id: faq-dash -->
### All my verdicts are "–"

The suite says nothing about what it expects, or it has no metrics. Add `expected="flat"` to one important test, and run it again.

<!-- id: faq-faster -->
### The new version is much faster. Good?

Maybe. First check the column `Errors`, and check that the test still does its work. A search that finds nothing is very fast.

<!-- id: faq-different -->
### Two runs of the same version are very different

See [Difference between runs](#difference-between-runs), [Noise](#noise) and [Background load](#background-load). Compare the profile and the card `Environment` of both jobs.

<!-- id: faq-old -->
### An option from this guide does not work

Your library can be older than this guide. This command shows its version:

```bash
python3 -c "import perftrackerlib; print(perftrackerlib.__version__)"
```

<!-- id: glossary -->
## List of words

<dl class="gloss">
  <dt>Background load</dt><dd>Work that is not a part of the test: of the test before, of a backup, or of other programs.</dd>
  <dt>Baseline</dt><dd>The job that you compare others with.</dd>
  <dt>Batch</dt><dd>The number of items that a filler adds in one round.</dd>
  <dt>CPU</dt><dd>The processor of a computer. It does the work.</dd>
  <dt>Configuration</dt><dd>The settings of one part of the product, for example of the database.</dd>
  <dt>Deployment</dt><dd>The parts of the product: how many instances of each run, and where.</dd>
  <dt>Difference between runs</dt><dd>How much two runs of the same version differ.</dd>
  <dt>Environment</dt><dd>The hosts, virtual machines and containers where a test ran.</dd>
  <dt>Expectation</dt><dd>What the author of a test thinks the result should be, and why.</dd>
  <dt>Filler</dt><dd>A test that adds data.</dd>
  <dt>Glitch</dt><dd>One bad result with a good one after it.</dd>
  <dt>Guard</dt><dd>A check of the test itself: can we trust the result?</dd>
  <dt>Latency</dt><dd>How long one request takes.</dd>
  <dt>Load</dt><dd>The work that the test gives to the product.</dd>
  <dt>Load client</dt><dd>The program that sends the requests.</dd>
  <dt>Noise</dt><dd>How far the results of a line are from its trend. Growth is not noise.</dd>
  <dt>p95</dt><dd>95 of 100 requests were faster than this time.</dd>
  <dt>Probe</dt><dd>A test that measures and does not noticeably change the amount of data.</dd>
  <dt>Profile</dt><dd>A named set of limits for the containers: CPU, memory, disk.</dd>
  <dt>Rate</dt><dd>How many items or requests per second.</dd>
  <dt>Regression</dt><dd>The product became worse than it was before.</dd>
  <dt>Round</dt><dd>One pass through all tests of a suite.</dd>
  <dt>Verdict</dt><dd>The answer of PerfTracker about a test: OK, fail, warning, or unsure. A person can confirm it as a problem, or ignore it.</dd>
  <dt>Volume</dt><dd>How much data the product has.</dd>
  <dt>Worker</dt><dd>A program that acts like one user.</dd>
</dl>
