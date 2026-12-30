"""The test instance of PerfTracker: the server that is built from this repository, its PostgreSQL, and the k6 client."""

import json
import logging
import os
import subprocess
import time
from pathlib import Path

import psycopg
import yaml
from perftrackerlib.containers import ptProfile
from perftrackerlib.load.k6 import ptK6
from perftrackerlib.stack import ptDockerStack

from . import world

FOLDER = Path(__file__).resolve().parents[1]
REPO = FOLDER.parents[1]
WORK = FOLDER / ".work"
# What the server runs with: the configuration of the image, plus the address and the tokens of the tenants
SERVER_CONFIG = WORK / "perftracker.yaml"
PROJECT = "perftracker-perf"
IMAGE = "perftracker-perf:latest"
START_TIMEOUT = 120
# The metrics of the server itself. Not the job `perftracker`: that is the PerfTracker with the results in its own dashboard
SCRAPE = [{
    "job_name": "tested-server", "static_configs": [{"targets": ["server:8000"]}],
    # Only what the dashboard shows, see lib/dashboard.py
    "metric_relabel_configs": [{"action": "keep", "source_labels": ["__name__"], "regex":
                                "django_http_(requests_latency_seconds_by_view_method_(sum|count)|"
                                "responses_total_by_status_view_method_total)"}],
}]


def container(role: str) -> str:
    return f"perftracker_perf_{role}"


class Stack(ptDockerStack):
    """The database stays in a Docker volume after `stop()`. The start, the logs, and the metrics are in perftrackerlib."""

    # The address inside the network of the containers
    server_url = "http://server:8000"

    def __init__(self, profile: ptProfile):
        super().__init__(PROJECT, container("%s"), [FOLDER / "stack/compose.yaml"], WORK, profile, volume="database",
                         disk_image="postgres:16", stop_timeout=60)
        self.env.update(PERF_WORK=str(WORK), PERF_SCRIPTS=str(FOLDER / "k6"), PERF_IMAGE=IMAGE,
                        PERF_USER=f"{os.getuid()}:{os.getgid()}")
        # The address of the server for this computer
        self.local_url = ""
        (WORK / "k6").mkdir(parents=True, exist_ok=True)
        ptK6.copyHelper(str(FOLDER / "k6"))  # pt.js

    def build(self) -> None:
        logging.info("building the server from %s, the first time takes some minutes", REPO)
        subprocess.run(["docker", "build", "-t", IMAGE, str(REPO)], check=True)

    def collect_metrics(self, run_id: str) -> bool:
        # Not the database of PerfTracker, so that the queries of the exporter are not among the ones of the test, see
        # lib/meter.py
        return self.collectMetrics(run_id, "postgresql://perftracker_user:perf@database:5432/postgres", SCRAPE)

    def start(self, tenants: int, existing_db: bool = False, new_db: bool = False) -> None:
        """Starts everything, with the tokens of so many tenants."""
        self.prepare(existing_db, new_db)
        self._configure(tenants)
        self.compose("up", "-d")
        self._find_server()
        logging.info("the test instance is at %s, its PostgreSQL at 127.0.0.1:%s", self.local_url, self.port("database", 5432))
        for database in ("perftracker_db", "postgres"):  # the second one is for postgres-exporter
            with self.connect(database) as db:
                db.execute("CREATE EXTENSION IF NOT EXISTS pg_stat_statements")

    def _find_server(self) -> None:
        self.local_url = f"http://127.0.0.1:{self.port('server', 8000)}"
        self.waitUntilReady(f"{self.local_url}/readyz", START_TIMEOUT)

    @staticmethod
    def _configure(tenants: int) -> None:
        """The configuration of the image, and the tokens. The server reads `${...}` of it from its environment."""
        config = yaml.safe_load((REPO / "config/perftracker.yaml").read_text())
        config["gears"]["api-gateway"]["config"]["bind_addr"] = "0.0.0.0:8000"
        config["gears"]["perftracker"]["config"]["users"] = "true"  # the tokens belong to several tenants
        config["gears"]["static-authn-plugin"]["config"]["tokens"] = world.tokens(tenants)
        SERVER_CONFIG.write_text(yaml.dump(config, Dumper=getattr(yaml, "CSafeDumper", yaml.SafeDumper)))

    def problems(self) -> list:
        """What went wrong with the containers since the last call, for example without memory. A server that has crashed is
        a result of its test, and the next tests need it, so it starts again."""
        found = super().problems()
        if not self.isRunning("server"):
            logging.warning("the server does not run any more, starting it again")
            self.restart("server")
            self._find_server()
        return found

    @staticmethod
    def give(items: list) -> str:
        """Writes the items for a k6 script, and returns the path of the file in its container. Each file has a new name:
        the container could still have the size of an old file with the same name, and then it can't read it."""
        for old in (WORK / "k6").glob("items-*.json"):
            old.unlink()
        file = WORK / f"k6/items-{time.time_ns()}.json"
        file.write_text(json.dumps(items, default=str))
        return f"/results/{file.name}"

    def connect(self, database: str = "perftracker_db") -> psycopg.Connection:
        return psycopg.connect(host="127.0.0.1", port=self.port("database", 5432), user="perftracker_user",
                               password="perf", dbname=database, autocommit=True)

    def cpu_seconds(self) -> dict:
        """The CPU time of the server and of the database since their start: {role: seconds}. Without one that has crashed."""
        found = {}
        for role in ("server", "database"):
            if not self.isRunning(role):
                continue
            text = self.docker("exec", container(role), "cat", "/sys/fs/cgroup/cpu.stat")
            found[role] = int(dict(line.split() for line in text.splitlines())["usage_usec"]) / 1e6
        return found

    def memory_mb(self, role: str) -> float:
        """The memory of the processes, without the cache of files."""
        text = self.docker("exec", container(role), "cat", "/sys/fs/cgroup/memory.stat")
        return int(dict(line.split() for line in text.splitlines())["anon"]) / 2 ** 20

    def software(self) -> dict:
        with self.connect() as db:
            postgres = db.execute("SHOW server_version").fetchone()[0].split()[0]
        return {"database": {"PostgreSQL": postgres},
                "client": {"k6": self.docker("exec", container("client"), "k6", "version").split()[1].lstrip("v")}}
