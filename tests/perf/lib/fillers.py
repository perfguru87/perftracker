"""The tests that add data: 1 batch of jobs in each round, and what belongs to so many jobs. See lib/world.py"""

from functools import partial

from perftrackerlib.growth import ptResult, ptStep, splitBatch
from perftrackerlib.load.kinds import STEADY_LATENCY, STEADY_RATE, ptFixedLoad

from . import world
from .database import PROBLEMS_PER_JOBS
from .load import SCALING, Filler


class Items(Filler):
    about = "Filler: this test adds data with the REST API. The jobs belong to all tenants: large, medium, and small ones."
    operation = what = unit = because = ""
    # {workers: its part of the items}. By default the parts are in proportion to the workers, and then the step of one worker is
    # too short if there are few items: a load of less than 3 seconds measures nothing
    shares = {}

    def grows(self, options) -> int:
        return 0

    def count(self, options, size: int) -> int:
        """How many items to add. `size` is the number of jobs in the database."""
        raise NotImplementedError

    def workers(self, options) -> list:
        return options.workers

    def items(self, first: int, count: int) -> list:
        """The items with their numbers from `first`, if k6 can't compute them."""
        return []

    def first(self, options, size: int) -> int:
        raise NotImplementedError

    def _parts(self, options, size: int) -> dict:
        """{workers: (the first item, how many)}. A few items are for one worker."""
        count, workers = self.count(options, size), self.workers(options)
        if count < sum(workers):
            workers = [1] if count else []
        parts, first = {}, self.first(options, size)
        shares = [self.shares.get(number) for number in workers]
        if None in shares:
            shares = workers
        for number, part in zip(workers, splitBatch(count, shares).values()) if workers else ():
            parts[number] = first, part
            first += part
        return parts

    def loads(self, options, size):
        parts = self._parts(options, size)
        return ptFixedLoad(*parts).at(options, size) if parts else ()

    def fill(self, options, size, load):
        charts = [self.chart(load, self.operation, measure) for measure in ("rate", "latency")]
        yield ptStep(self.stepName(load, self.operation),
                     partial(self.measure, load.clients, *self._parts(options, size)[load.clients], charts), charts,
                     scaling=SCALING, errors_allowed=0, slower={options.target: 50}, because=self.because)

    def measure(self, workers, first, count, charts):
        suite, items = self.suite, self.items(first, count)
        file = suite.stack.give(items) if items else ""
        suite.meter.start()
        run = suite.k6.run("fill.js", f"fill-{self.what}-{workers}", url=suite.stack.server_url, what=self.what,
                           workers=workers, count=count, epoch=suite.epoch, items=file, **{"from": 0 if items else first})
        done, errors = int(run.get("op_done")), int(run.get("op_failed"))
        cost, queries = suite.meter.stop(done)
        suite.addLog(queries, "server", "The queries of the database during the test, the slowest in total first")
        if errors > count / 100:
            # The probes would measure another volume than their names say
            suite.fail(f"{errors} of {count} requests to {self.operation} failed, see {suite.k6.results_dir}")
        common = {"errors": errors, "loops": done, "begin": run.begin, "end": run.end, "cmdline": run.cmdline,
                  "description": cost}
        seconds = max((run.end - run.begin).total_seconds(), 0.001)
        yield ptResult(*charts[0], done / seconds, f"{self.unit}/sec", **common, **STEADY_RATE)
        yield ptResult(*charts[1], run.get("op_latency", "p(95)"), "ms", less_better=True, **common, **STEADY_LATENCY)


class Jobs(Items):
    operation, what, unit = "upload a job", "jobs", "jobs"
    because = "a job is stored with its own rows, and the other jobs do not matter for it"
    # In proportion, one worker would have 1,370 of 100,000 jobs, and that is hardly 3 seconds
    shares = {1: 3, 8: 12, 64: 85}

    def grows(self, options):
        return options.batch

    def count(self, options, size):
        return options.batch

    def first(self, options, size):
        return size

    def prepare(self):
        self.suite.before_fill()


class Comparisons(Items):
    operation, what, unit = "create a comparison", "comparisons", "comparisons"
    because = "it reads its jobs by their ids, and adds a row for each of them"
    # 8 workers create about 1.5 times more of them in a second than one
    shares = {1: 4, 8: 6}

    def workers(self, options):
        # The items of a batch are enough for two steps, and 64 users do not create comparisons at the same time
        return [number for number in options.workers if number <= 8] or options.workers[:1]

    def count(self, options, size):
        return world.comparisons_at(size) - self.first(options, size)

    def first(self, options, size):
        return world.comparisons_at(size - options.batch)

    def items(self, first, count):
        return self.suite.database.new_comparisons(first, count)


class Problems(Items):
    operation, what, unit = "report a problem", "problems", "problems"
    because = "it adds one row, and one for each of its tests"

    def workers(self, options):
        # One step, so that it is long enough
        return [min(options.workers)]

    def count(self, options, size):
        return size // PROBLEMS_PER_JOBS - self.first(options, size)

    def first(self, options, size):
        return (size - options.batch) // PROBLEMS_PER_JOBS

    def items(self, first, count):
        return self.suite.database.new_problems(first, count)
