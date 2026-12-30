"""Many tenants that are connected at the same time, and all of them do the same thing at the same moment.

The load is progressive: 5% of all tenants, so 55 connections at 100,000 jobs and 505 at 1,000,000. Each tenant has one client
with one connection: it opens a page, and then it is a suite that runs. k6 can't keep the connections of one test for the next
one, so there is a small program for the clients, see `clients/src/main.rs`."""

import json
import logging
import math
import subprocess
import time
from datetime import datetime, timezone
from functools import partial

from perftrackerlib.growth import ptResult, ptStep
from perftrackerlib.load.kinds import GROWING_LATENCY, ptProgressiveLoad
from perftrackerlib.rules import ptConnections

from . import world
from .database import RUNNING
from .load import Probe
from .stack import FOLDER, PROJECT, WORK, container

IMAGE = "perftracker-perf-clients:latest"
# The limits of the clients, they are not what we test
CPUS, MEMORY = 2, "1g"
# How long the clients repeat a request that suites and pages send again and again. A shorter load measures nothing
REPEAT = 5


def hold(options, percent: float) -> ptConnections:
    """The connections at the target of the run. A run with less data can't open the 500 of the full one."""
    tenants = world.tenants_at(options.target)
    return ptConnections(min(500, max(round(tenants * percent / 100), 1)), because=(
        f"when {percent:g}% of all tenants have an open page or a running suite, {tenants:,} tenants have so many connections"))


# The last digits differ too: the server locks a new job by them
JOB = "/api/v1.0/{project}/job/{hex}-0008-4000-8000-0000{hex}"


def _heartbeat(size: int, status: str, **more) -> dict:
    # A new session in each round: nothing follows the final report of a session
    return {"session": f"{{hex}}-0009-4000-8000-{size:012x}", "status": status, "title": "A connected suite",
            "suite_name": RUNNING, "suite_ver": "1", "product_name": "Shop", "product_ver": "1.0", **more}


def _results(size: int) -> dict:
    now = datetime.now(timezone.utc).isoformat()
    return {"tests": [{
        "uuid": f"{{hex}}-000a-4000-8000-{place:012x}", "group": "Group 1", "tag": tag, "category": "1000 orders",
        "scores": [100], "metrics": "requests/sec", "less_better": False, "errors": 0, "loops": 1000, "status": "SUCCESS",
        "begin": now, "end": now,
    } for place, tag in enumerate(("Create an order", "Search orders"))]}


# (name of the test, what one client does, for how many seconds, method, path, body). 0 is one request of each client: nobody
# connects or starts its job again and again. The first one opens the connections
CONNECT = "connect a tenant"
STAGES = [
    (CONNECT, "connects, and loads the HTML of a page", 0, "GET", "/0/job/", None),
    ("start a job", "starts its suite: the first heartbeat creates the job", 0, "POST", f"{JOB}/heartbeat",
     lambda size: _heartbeat(size, "RUNNING")),
    ("send a heartbeat", "reports the progress of its job", REPEAT, "POST", f"{JOB}/heartbeat",
     lambda size: _heartbeat(size, "RUNNING", progress_done=1, progress_total=2, eta=60)),
    ("send results", "sends 2 results of its job", REPEAT, "PATCH", JOB, _results),
    ("poll the menu", "asks for the running jobs, as the menu of every open page does each 15 seconds", REPEAT,
     "GET", "/api/v1.0/0/job/status/", None),
    ("end a job", "ends its suite", 0, "POST", f"{JOB}/heartbeat", lambda size: _heartbeat(size, "COMPLETED")),
]


class Clients:
    """The program with the clients. If it stops, all clients of the next stages fail, and the run goes on."""

    name = container("clients_01")
    log = WORK / "clients.log"

    def __init__(self, tenants: list):
        """`tenants` are (number, the id of a project)."""
        self.remove()
        self._count = len(tenants)
        self._errors = self.log.open("w+")
        self._process = subprocess.Popen(
            ["docker", "run", "--rm", "-i", "--name", self.name, "--network", f"{PROJECT}_default", "--cpus", str(CPUS),
             "--memory", MEMORY, "--ulimit", "nofile=65536:65536", IMAGE, "server:8000"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=self._errors, text=True, bufsize=1)
        self._send(*(f"{tenant}\t{project}" for tenant, project in tenants))

    @staticmethod
    def build() -> None:
        logging.info("building the clients of the connections test")
        subprocess.run(["docker", "build", "-q", "-t", IMAGE, str(FOLDER / "clients")], check=True, stdout=subprocess.DEVNULL)

    @classmethod
    def remove(cls) -> None:
        subprocess.run(["docker", "rm", "-f", cls.name], capture_output=True)

    def _send(self, *lines) -> None:
        try:
            self._process.stdin.write("".join(f"{line}\n" for line in lines))
            self._process.stdin.flush()
        except OSError:
            pass  # it has stopped, and the answer will say so

    def run(self, name: str, timeout: float, seconds: float, method: str, path: str, body: dict = None) -> dict:
        parts = [name, f"{timeout:g}", f"{seconds:g}", method, path] + ([json.dumps(body)] if body else [])
        now = time.time()
        self._send("\t".join(parts))
        line = self._process.stdout.readline()
        if line:
            return json.loads(line)
        logging.error("the program with the clients has stopped, see %s", self.log)
        return {"begin_us": now * 1e6, "end_us": time.time() * 1e6, "connected": 0, "errors": {"no_load_client": self._count},
                "whole_us": [], "request_us": []}

    def stop(self) -> None:
        try:
            self._process.stdin.close()
            self._process.wait(timeout=10)
        except (OSError, subprocess.TimeoutExpired):
            self._process.kill()
        self._errors.close()
        self.remove()


def p95(times: list) -> float:
    return round(sorted(times)[math.ceil(len(times) * 0.95) - 1] / 1000, 2) if times else 0


class Connections(Probe):
    load = ptProgressiveLoad("tenants", count=world.tenants_at)
    scope = "connected tenants"
    about = ("Probe: a part of all tenants is connected at the same time. Each one has one client with one connection. All of "
             "them do the same at the same moment, and all tests of this kind in a round use the same connections. The connected "
             "suites always report about the same jobs, so the volume stays the same.")

    def __init__(self, suite):
        super().__init__(suite)
        self._clients = None

    def probe(self, options, size, load):
        for test, does, *request in STAGES:
            is_first = test == CONNECT
            # One request of each client takes some hundredths of a second: too short for a rate
            measures = ("open connections", "failed connections", "latency") if is_first else \
                ("rate", "latency") if request[0] else ("latency",)
            charts = [self.chart(load, test, measure) for measure in measures]
            yield ptStep(self.stepName(load, test), partial(self.measure, size, load.clients, test, request, charts, does),
                         charts,
                         description=f"Each one {does}{self._how_long(request)}.",
                         pause=None if is_first else options.short_pause, errors_allowed=0,
                         because="a connected tenant must not lose its connection or an answer",
                         connections=hold(options, load.percent) if is_first else None)

    @staticmethod
    def _how_long(request) -> str:
        return f", again and again for {request[0]} seconds" if request[0] else ""

    def measure(self, size, count, test, request, charts, does):
        suite = self.suite
        if test == CONNECT:
            self.stop()
            step = world.tenants_at(size) // count
            self._clients = Clients(suite.database.projects_of([place * step for place in range(count)]))
        seconds, method, path, body = request
        seen = Clients.log.stat().st_size
        suite.meter.start()
        found = self._clients.run(test, suite.options.stage_timeout, seconds, method, path, body and body(size))
        done, failed = len(found["whole_us"]), sum(found["errors"].values())
        cost, queries = suite.meter.stop(done)
        suite.addLog(queries, "server", "The queries of the database during the test, the slowest in total first")
        log = WORK / "step-clients.log"
        with Clients.log.open() as errors:
            errors.seek(seen)
            log.write_text(errors.read())
        suite.addLog(log, "client", "The first errors of the connected clients")
        begin, end = (datetime.fromtimestamp(found[key] / 1e6, timezone.utc).astimezone() for key in ("begin_us", "end_us"))
        details = {"connections": found["connected"], "request_p95_ms": p95(found["request_us"]),
                   **{f"error_{kind}": number for kind, number in found["errors"].items()}}
        common = {"errors": failed, "loops": done + failed, "begin": begin, "end": end, "attribs": details}
        description = f"Each one {does}{self._how_long(request)}. {cost}"
        begin = "when the client is ready to send it" if seconds else "at the common start"
        about = (f"The result is the time until a client has its answer, it begins {begin}. Most of it is the wait for the "
                 "others. `request_p95_ms` begins when the request is sent.")
        latency = {"score": p95(found["whole_us"]), "metrics": "ms, p95", "less_better": True, **common,
                   "description": f"{description} {about}"}
        if test == CONNECT:
            opened, failures, chart = charts
            # A part of all tenants, so the line is exact when nobody fails
            yield ptResult(*opened, found["connected"], "connections", expected="linear-growing", threshold=5,
                           description=description, **common)
            yield ptResult(*failures, count - found["connected"], "failed connections", less_better=True, expected="zero",
                           description=description, **common)
            yield ptResult(*chart, **latency, **GROWING_LATENCY)
            return
        if seconds:
            took = max((found["end_us"] - found["begin_us"]) / 1e6, 0.001)
            yield ptResult(*charts[0], done / took, "actions/sec", expected="flat", threshold=30,
                           description=description, **common)
        yield ptResult(*charts[-1], **latency, **GROWING_LATENCY)

    def stop(self) -> None:
        if self._clients:
            self._clients.stop()
        self._clients = None
