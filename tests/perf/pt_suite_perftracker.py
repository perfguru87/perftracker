#!/usr/bin/env python3
"""How fast is PerfTracker itself when it has more and more data? See README.md"""

import logging
import sys
import time

import yaml
from perftrackerlib.configs import ptConfig
from perftrackerlib.containers import ptDockerException, ptProfiles
from perftrackerlib.deployment import ptDeployment
from perftrackerlib.growth import gitVersion, ptGrowthSuite, ptLog
from perftrackerlib.load.k6 import ptK6
from perftrackerlib.load.kinds import parsePercents
from perftrackerlib.stack import ptNotReady

from lib import world
from lib.connections import STAGES, Clients, Connections
from lib.dashboard import dashboard
from lib.database import Database
from lib.fillers import Comparisons, Jobs, Problems
from lib.meter import Meter
from lib.probes import probes
from lib.stack import FOLDER, REPO, SERVER_CONFIG, WORK, Stack, container


class Suite(ptGrowthSuite):
    def __init__(self):
        profiles = ptProfiles(yaml.safe_load((FOLDER / "stack/profiles.yaml").read_text()), default="default")
        super().__init__(
            "perftracker", unit="jobs", batch=100_000, target=1_000_000, workers=[1, 8, 64],
            quick={"batch": 2000, "target": 6000, "probe_duration": 1, "settle": 5},
            profiles=profiles, container_names=container("%s"), job_title="PerfTracker performance",
            project_name="Default project", pt_server_url="http://localhost:8033",
            metrics_url="http://localhost:8031", grafana_url="http://localhost:8032/grafana", disk_path=str(FOLDER))
        self.setRunDashboard(dashboard())
        # The requests and their errors are more useful on the page of the job than the network
        self.suite.env_charts = ["cpu", "ram", "disk", "api"]
        add = self.parser.add_option
        add("--only", default="", help="only the probe tests with this text in the name, for example 'page of jobs'. The "
            "tests that add data always run")
        add("--probe-duration", type=float, default=5, help="duration of one probe test (seconds), default %default")
        add("--probe-loops", type=int, default=0,
            help="stop a probe test earlier, after this number of actions, default: no limit")
        add("--load-percents", default="5", help="the part of all tenants that is connected in the progressive load tests, "
            "default %default. 1,5 runs them two times in a round")
        add("--stage-timeout", type=float, default=60,
            help="the longest time of one test of the connected tenants (seconds), default %default")
        add("--short-pause", type=float, default=0.3,
            help="pause before a test that only reads (seconds), instead of --pause, default %default")
        add("--min-free-disk", type=float, default=5,
            help="stop if the disk of Docker or of this computer has less free space (GB), default %default. A full disk "
                 "breaks every database on it")
        add("--skip-build", action="store_true", help="use the image that was built before")
        add("--keep", action="store_true", help="do not stop the containers after the run. The database always stays")
        add("--existing-db", action="store_true", help="continue with the database of the run before, at its volume")
        add("--new-db", action="store_true", help="remove the database of the run before, and start with an empty one")
        self.parser.set_defaults(pause=0.5)
        self.stack = self.database = self.meter = self.k6 = None
        self._connections = Connections(self)
        self.epoch = int(time.time() * 1000)
        self._jobs, self._targets = 0, None

    def execute(self) -> int:
        options = self.parse()
        if options.existing_db and options.new_db:
            sys.exit("error: --existing-db and --new-db can't be used together")
        try:
            options.load_percents = parsePercents(options.load_percents)
        except ValueError as error:
            self.parser.error(str(error))
        tests = [Jobs(self), Comparisons(self), Problems(self)]
        tests += [probe for probe in probes(self) if options.only.lower() in probe.action.name.lower()]
        # They need the connections of the first one, so either all of them run or none
        if any(options.only.lower() in f"connected tenants, connections: {stage[0]}" for stage in STAGES):
            tests.append(self._connections)
        try:
            self.stack = Stack(self.profile)
        except ptDockerException as error:
            sys.exit(f"error: {error}")
        if not options.skip_build:
            self.stack.build()
            Clients.build()
        if options.metrics_url and not self.stack.collect_metrics(self.run_id):
            options.metrics_url = ""
        try:
            self.stack.start(world.tenants_at(options.target), options.existing_db, options.new_db)
            return self._execute(tests)
        except (ptDockerException, ptNotReady) as error:
            sys.exit(f"error: {error}")
        finally:
            self._connections.stop()
            self.stack.saveLog(tail=100000)
            if options.keep:
                logging.info("the containers still run, remove them with: docker compose -p perftracker-perf down")
            else:
                self.stack.stop()

    def _execute(self, tests) -> int:
        self.database, self.meter = Database(self.stack.connect()), Meter(self.stack)
        self.k6 = ptK6(WORK / "k6", "/scripts", container=container("client"), container_results_dir="/results",
                       otlp_url=self.stack.otlp_url, tags={"run": self.run_id}, on_start=self.reportCommand, on_log=self.addLog)
        start = 0
        if self.options.existing_db:
            # A whole batch, so that the X axis is the same as in other runs. An unfinished one is uploaded again
            start = self.database.count_jobs() // self.options.batch * self.options.batch
            self.database.move_recent()
            logging.info("the database has data already, the run starts at %d jobs", start)
        self._jobs = start
        version = gitVersion(REPO)
        self.describe("PerfTracker", version, docker=True)
        for role, software in self.stack.software().items():
            self.nodes[role].software = software
        self._describe_deployment(version)
        self._add_configs()
        return self.run(tests, after_round=self._after_round, problems=self.stack.problems, logs=self._logs_of_step,
                        start=start, volume=self.database.volume)

    def _describe_deployment(self, version: str) -> None:
        """One server with one database. The software of the other parts comes from their nodes."""
        uses = {"client": ["server"], "server": ["database"]}
        deployment = ptDeployment()
        for role, node in self.nodes.items():
            name, its_version = ("PerfTracker", version) if role == "server" else ("", "")
            deployment.add(role, name, its_version, nodes=[node], uses=[used for used in uses.get(role, []) if used in self.nodes])
        self.suite.setDeployment(deployment)

    def _add_configs(self) -> None:
        """The settings that the parts really run with: a changed one can change every result."""
        with self.stack.connect() as db:
            self.suite.addConfig(ptConfig.fromPostgres(db, node=self.nodes.get("database")))
        # Without the tokens of the tenants: they are secrets, and there are thousands of them
        self.suite.addConfig(ptConfig.fromFile(SERVER_CONFIG, "server", "perftracker.yaml", node=self.nodes.get("server"),
                                               skip=["gears.static-authn-plugin.config.tokens*"]))
        for config in self.stack.configs(self.nodes):
            self.suite.addConfig(config)

    def before_fill(self) -> None:
        """The tenants of the next batch must be there before their jobs."""
        self._check_disk()
        self._jobs += self.options.batch
        self._targets = None
        self.database.add_tenants(0, world.tenants_at(self._jobs))
        # In each round, because a small run has more small tenants to probe after each batch. It changes nothing for the others
        self.database.add_running(self._jobs, max(self.options.workers), self.stack.local_url)

    def targets(self) -> dict:
        if self._targets is None:
            self._targets = self.database.targets(self._jobs)
        return self._targets

    def _check_disk(self) -> None:
        for disk, free in self.stack.freeDisk("/var/lib/postgresql/data").items():
            logging.info("%.1f GB are free on %s", free, disk)
            if free < self.options.min_free_disk:
                self.fail(f"only {free:.1f} GB are free on {disk}, see --min-free-disk")

    def fail(self, reason: str) -> None:
        """Ends the run. The job keeps its results, and its page shows the reason."""
        self.suite.abort(reason)
        sys.exit(f"error: {reason}")

    def _after_round(self) -> None:
        self._connections.stop()
        self.stack.saveLog(tail=100000)
        self.suite.attachFile(str(self.stack.log), "Log of the tested server", mime="text/plain")

    def _logs_of_step(self, begin, end) -> list:
        about = {"server": "Log of the tested server during the test", "database": "Log of PostgreSQL during the test"}
        return [ptLog(file, "server", about[role]) for role, file in self.stack.saveStepLogs(begin, end).items()]


if __name__ == "__main__":
    sys.exit(Suite().execute())
