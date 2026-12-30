"""What the users and the running suites do. Each action is in `OPS` of k6/probe.js: all requests that the page sends.

What a probe expects is from the point of view of a user, and not from what the server does today:

    PAGED   the answer has the same size at every volume, for example a page of 50 rows. Then the time must not depend on
            the volume. If it does, the server reads more than it shows
    WHOLE   the answer has all data of the tenant, so it grows with the data. Then the time may grow in proportion"""

from dataclasses import dataclass
from functools import partial

from perftrackerlib.growth import ptResult, ptStep
from perftrackerlib.load.kinds import GROWING_LATENCY, STEADY_LATENCY, STEADY_RATE

from .load import Probe, scaling

ALL = ("large", "medium", "small")
LARGE = ("large",)
SCOPES = {"large": "large tenant", "medium": "medium tenant", "small": "small tenants"}
ABOUT_SCOPES = {
    "large": "The tenant has 10% of all jobs, so its data grows with the volume.",
    "medium": "The tenant has 0.3% of all jobs.",
    "small": "The requests are spread over up to 100 tenants. Each one has 30 jobs at every volume.",
}
PAGED, WHOLE = "paged", "whole"
# The UI loads these pages rarely, so 64 at the same time are not realistic
FEW = 8


@dataclass(frozen=True)
class Action:
    op: str  # in k6/probe.js
    name: str
    about: str
    because: str
    scopes: tuple = LARGE
    most_workers: int = 0  # 0 is no limit
    kind: str = PAGED
    writes: bool = False


ACTIONS = [
    # The running suites and the menu of every open page send these all the time. The heartbeats go first: they keep the
    # running jobs alive for the next ones
    Action("heartbeat", "send a heartbeat", "A running suite reports its progress.",
           "it changes one job, found by its uuid", ALL, writes=True),
    Action("menu", "poll the menu", "The menu of every open page asks for the running jobs every 15 seconds.",
           "it only looks for the running jobs, and there are a few of them", ALL),
    Action("jobs, poll", "poll the jobs of a page", "The page of jobs asks for the state of its 50 jobs every 5 seconds.",
           "it reads 50 jobs by their ids"),
    Action("results of a running job", "update the results of a running job",
           "A running suite sends 2 results. They replace the same ones of the request before, so the volume stays the same.",
           "it changes the rows of one job", writes=True),
    Action("html", "load the HTML of a page", "The page itself, before it asks for its data.",
           "the page has the menu with the projects of the tenant, and no data", ALL),

    Action("jobs", "open the page of jobs", "The last 50 jobs, with the filters of the page.",
           "the page has 50 rows", ALL),
    Action("jobs, verdicts", "get the verdicts of a page of jobs",
           "The page of jobs asks for the verdicts of its 50 jobs, 25 in a request.",
           "a verdict needs the job and a few runs before it", ALL, FEW),
    Action("jobs, deep page", "open a page in the middle of all jobs", "50 jobs, after a half of all jobs of the tenant.",
           "the page has 50 rows", most_workers=FEW),
    Action("jobs, search", "search jobs by words", "The first 50 jobs with the words of a title.",
           "the page has 50 rows", most_workers=FEW),
    Action("jobs, filters", "filter jobs by suite and host", "The first 50 jobs of one suite on one host.",
           "the page has 50 rows", most_workers=FEW),
    Action("jobs, sort", "sort jobs by duration", "The 50 longest jobs.", "the page has 50 rows", most_workers=FEW),

    Action("job", "open the page of a job", "One of the 20 biggest jobs of the tenant, with up to 100 tests: its results, "
           "verdicts, problems, comparisons, and log.",
           "it reads one job and a few runs before it", ALL, FEW),
    Action("job, results", "get the results of a job", "Only the tests of a job with 100 of them, without the verdicts.",
           "it reads the tests of one job"),
    Action("rename a job", "rename a job", "A user changes the title of a job. The volume stays the same.",
           "it changes one row", writes=True),

    Action("home", "open Home", "The summary of the last 7 days. They have 1% of the jobs.",
           "it reads the jobs of the last week, and their number grows with the volume", ALL, FEW, WHOLE),
    Action("suites", "open the page of suites", "The suites with the verdicts of their latest runs.",
           "a page has the last runs of 50 suites, and not all jobs of the tenant", ALL, FEW),
    Action("suite", "open the page of a suite", "The runs of one suite with their verdicts.",
           "it shows the last runs of one suite, and not all jobs of the tenant", LARGE, FEW),
    Action("comparisons", "open the page of comparisons",
           "The page asks for all comparisons of the tenant, and shows 50 of them.",
           "the answer has all comparisons of the tenant", ALL, FEW, WHOLE),
    Action("comparison", "open a comparison", "A comparison of up to 5 jobs with their results.",
           "it reads the jobs of one comparison"),
    Action("regressions", "open the page of regressions", "A regression for each project.",
           "there is one row for each project, and their number stays the same", LARGE, FEW),
    Action("regression", "open a regression", "The page of one regression with the jobs of a project.",
           "the page has all jobs of the regression", LARGE, FEW, WHOLE),
    Action("problems", "open the page of problems", "The first 50 open problems.", "the page has 50 rows"),
    Action("hosts", "open the page of hosts", "All hosts of the tenant.", "the number of hosts stays the same"),
]


class Page(Probe):
    """One action of one kind of tenants: large, medium, or small."""

    def __init__(self, suite, action: Action, size: str):
        super().__init__(suite)
        self.action, self.tenants, self.scope = action, size, SCOPES[size]

    def prepare(self):
        self.suite.targets()

    @property
    def about(self) -> str:
        does = "This test changes data, but the number of rows stays the same." if self.action.writes else \
            "This test only reads."
        return f"Probe: {self.action.about} {ABOUT_SCOPES[self.tenants]} {does}"

    def loads(self, options, size):
        most = self.action.most_workers or max(options.workers)
        return (load for load in super().loads(options, size) if load.clients <= most)

    def probe(self, options, size, load):
        action, name = self.action, f"{self.action.name}, {self.scope}"
        # The part of a small tenant does not grow at all, so there the volume of the other tenants must not matter
        whole = action.kind == WHOLE and self.tenants != "small"
        because = action.because if self.tenants != "small" else "the data of the tenant stays the same, only others get more"
        charts = [self.chart(load, name, measure) for measure in ("rate", "latency")]
        yield ptStep(
            self.stepName(load, name),
            partial(self.measure, load.clients, charts, self._in_proportion(options) if whole else None), charts,
            scaling=scaling(self.suite), errors_allowed=0, because=because,
            pause=None if action.writes else options.short_pause, **({} if whole else {"slower": {options.target: 50}}))

    @staticmethod
    def _in_proportion(options) -> dict:
        """How much slower a request may be if its answer grows with the data: 10 times the jobs are 900% at most. The rate falls
        like 1/x, and PerfTracker has no zone for that, so it has this limit in the middle and at the target."""
        places = (max(options.target // 2, options.batch), options.target)
        # At least the 50% of the other answers, for a run with one or two volumes
        return {place: max(round(100 * (place / options.batch - 1)), 50) for place in places}

    def measure(self, workers, charts, whole):
        """`whole` is how much slower an answer with all data may be, or None"""
        suite, action, options = self.suite, self.action, self.suite.options
        file = suite.stack.give(suite.targets()[self.tenants])
        name = "-".join(action.op.replace(",", "").split() + [self.tenants, str(workers)])
        suite.meter.start()
        run = suite.k6.run("probe.js", f"probe-{name}", url=suite.stack.server_url, op=action.op, targets=file, workers=workers,
                           duration=options.probe_duration, loops=options.probe_loops)
        done, errors = int(run.get("op_done")), int(run.get("op_failed"))
        cost, queries = suite.meter.stop(done)
        suite.addLog(queries, "server", "The queries of the database during the test, the slowest in total first")
        about = f"{cost} The answers had {run.get('op_bytes') / max(done, 1) / 1000:,.1f} KB."
        common = {"errors": errors, "loops": done, "begin": run.begin, "end": run.end, "cmdline": run.cmdline,
                  "description": about}
        seconds = max((run.end - run.begin).total_seconds(), 0.001)
        yield ptResult(*charts[0], done / seconds, "actions/sec", **common, **({"slower": whole} if whole else STEADY_RATE))
        yield ptResult(*charts[1], run.get("op_latency", "p(95)"), "ms", less_better=True, **common,
                       **(GROWING_LATENCY if whole else STEADY_LATENCY))


def probes(suite) -> list:
    return [Page(suite, action, scope) for action in ACTIONS for scope in action.scopes]
