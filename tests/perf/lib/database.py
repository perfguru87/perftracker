"""What has no REST API: the tenants with their projects and hosts, and the ids of the data for the tests."""

import psycopg
import requests

from . import world

PROBLEMS_PER_JOBS = 25
SMALL_TARGETS = 100
# The jobs that the probes keep running have this suite. They are not a part of the volume
RUNNING = "Running suite"


class Database:
    def __init__(self, connection: psycopg.Connection):
        self._db = connection

    def count_jobs(self) -> int:
        return self._db.execute("SELECT count(*) FROM perftracker_jobmodel WHERE suite_name <> %s", [RUNNING]).fetchone()[0]

    def add_tenants(self, first: int, last: int) -> None:
        """Adds the tenants from `first` to `last`, without the last one, if they are not there."""
        numbers = [n for n in range(first, last)]
        known = {row[0] for row in self._db.execute("SELECT id FROM perftracker_tenant")}
        new = [(world.tenant_id(n), n) for n in numbers if world.tenant_id(n) not in known]
        if not new:
            return
        hosts = "name hostname ssh_user ssh_passwd ipmi_ip ipmi_user ipmi_passwd icon_url dashboard details_url notes " \
                "description inv_id phys_location vendor model os cpu_info ram_info network_info storage_info ip".split()
        columns = ", ".join(f'"{name}"' for name in hosts)
        with self._db.transaction(), self._db.cursor() as cursor:
            with cursor.copy("COPY perftracker_tenant (id, name) FROM STDIN") as copy:
                for tenant, n in new:
                    copy.write_row((tenant, f"Tenant {n}"))
            with cursor.copy("COPY perftracker_projectmodel (name, description, nav_prio, nav_visible, tenant_id) "
                             "FROM STDIN") as copy:
                for tenant, n in new:
                    for project in range(world.PROJECTS[world.scope_of(n)]):
                        copy.write_row((f"Project {project + 1}", "", project, True, tenant))
            with cursor.copy(f'COPY perftracker_hwfarmnodemodel ({columns}, hidden, "order", hw_uuid, tenant_id) '
                             "FROM STDIN") as copy:
                for tenant, n in new:
                    for host in range(world.HOSTS[world.scope_of(n)]):
                        name = f"host-{host + 1}"
                        # The same uuid as uuid('0004', tenant, host) in k6/world.js
                        copy.write_row([name, name] + [""] * (len(hosts) - 2)
                                       + [False, host, f"{n:08x}-0004-4000-8000-{host:012x}", tenant])

    def move_recent(self) -> None:
        """Home shows the last 7 days. With the database of an older run, its newest jobs get a new time of the end."""
        self._db.execute("""
            WITH newest AS (SELECT max("end") AS moment FROM perftracker_jobmodel WHERE suite_name <> %(running)s)
            UPDATE perftracker_jobmodel SET "end" = "end" + (now() - moment), begin = begin + (now() - moment)
            FROM newest WHERE "end" > moment - interval '7 days' AND now() - moment > interval '6 hours'
              AND suite_name <> %(running)s""", {"running": RUNNING})

    def new_comparisons(self, made: int, count: int) -> list:
        """Items for k6/fill.js: 2 to 5 jobs of the same tenant, if it can be of the same project and suite."""
        step = world.JOBS_PER_COMPARISON
        rows = self._db.execute("""
            SELECT id, tenant_id, project_id, suite_name FROM (
              SELECT id, tenant_id, project_id, suite_name FROM perftracker_jobmodel WHERE suite_name <> %s
              ORDER BY id OFFSET %s LIMIT %s) new
            ORDER BY tenant_id, project_id, suite_name, id""", [RUNNING, made * step, count * step]).fetchall()
        numbers = self._numbers()
        items = []
        for place in range(count):
            first = min(place * step, len(rows) - 1)
            size = 2 + place % 4
            before, after = rows[max(first - size + 1, 0):first + 1], rows[first:first + size]
            # The first job of a tenant has none before it
            own = max(([row for row in part if row[1] == rows[first][1]] for part in (before, after)), key=len)
            items.append([numbers[own[0][1]], own[0][2], {
                "title": f"{own[0][3]}: the last {len(own)} runs", "jobs": [row[0] for row in own], "baseline": own[0][0],
            }])
        return items

    def new_problems(self, made: int, count: int) -> list:
        rows = self._db.execute("""
            SELECT j.tenant_id, j.project_id, j.id, t."group", t.tag FROM (
              SELECT id, tenant_id, project_id FROM perftracker_jobmodel WHERE suite_name <> %s
              ORDER BY id OFFSET %s LIMIT %s) j
            JOIN LATERAL (SELECT "group", tag FROM perftracker_testmodel WHERE job_id = j.id ORDER BY id LIMIT 1) t ON true
            ORDER BY j.id""", [RUNNING, made * PROBLEMS_PER_JOBS, count * PROBLEMS_PER_JOBS]).fetchall()
        numbers = self._numbers()
        items = []
        for place in range(count):
            # 27 has no common divisor with 100, so the problems have tenants of all sizes
            tenant, project, job, group, tag = rows[(place * (PROBLEMS_PER_JOBS + 2)) % len(rows)]
            items.append([numbers[tenant], project, {
                "kind": "problem", "status": "closed" if place % 4 == 1 else "open", "title": f"{tag} is slow",
                "description": "It is slower than in the run before", "links": [],
                "tests": [{"job": job, "group": group, "tag": tag}]}])
        return items

    def _numbers(self) -> dict:
        return {tenant: int(name.split()[1]) for tenant, name in self._db.execute(
            "SELECT id, name FROM perftracker_tenant WHERE name ~ '^Tenant [0-9]+$'")}

    @staticmethod
    def _probed(jobs: int) -> dict:
        small = min(world.tenants_at(jobs) - world.BUSY, SMALL_TARGETS)
        return {"large": [0], "medium": [world.LARGE], "small": list(range(world.BUSY, world.BUSY + small))}

    def _projects(self, tenants: list) -> list:
        """(tenant, the id of its first project)"""
        return self._db.execute("SELECT tenant_id, min(id) FROM perftracker_projectmodel WHERE tenant_id = ANY(%s) GROUP BY 1",
                                [tenants]).fetchall()

    def projects_of(self, numbers: list) -> list:
        """(number of a tenant, the id of its first project)"""
        known = self._numbers()
        return [(known[tenant], project) for tenant, project in self._projects([world.tenant_id(n) for n in numbers])]

    def add_running(self, jobs: int, workers: int, url: str) -> None:
        """Running jobs for the probes that report, one for each worker. They are the oldest jobs of the database, so that
        the pages with the latest jobs do not have them."""
        numbers = self._numbers()
        for tenants in self._probed(jobs).values():
            for tenant, project in self._projects([world.tenant_id(n) for n in tenants]):
                n = numbers[tenant]
                for place in range(-(-workers // len(tenants))):
                    # The same uuids as in k6/probe.js
                    requests.post(f"{url}/api/v1.0/{project}/job/{n:08x}-0005-4000-8000-{place:012x}/heartbeat", json={
                        "session": f"{n:08x}-0006-4000-8000-{place:012x}", "status": "RUNNING", "title": "A running job",
                        "suite_name": RUNNING, "suite_ver": "1", "product_name": "Shop", "product_ver": "1.0",
                    }, headers={"Authorization": f"Bearer {world.token(n)}"}, timeout=30).raise_for_status()

    def targets(self, jobs: int) -> dict:
        """What the probes ask for: {scope: [a tenant and the ids of its data]}. They are the same tenants at every volume."""
        tenants = self._probed(jobs)
        ids = [world.tenant_id(n) for scope in tenants.values() for n in scope]
        found = {tenant: {} for tenant in ids}
        with self._db.transaction():
            # The tables have no index for a tenant, so each query about one reads the whole table: ask for all at once
            self._db.execute("""
                CREATE TEMP TABLE own ON COMMIT DROP AS SELECT id, tenant_id, project_id, suite_name, tests_total
                FROM perftracker_jobmodel WHERE tenant_id = ANY(%s) AND suite_name <> %s AND NOT deleted""", [ids, RUNNING])
            for tenant, total, newest, big in self._db.execute("""
                    SELECT tenant_id, count(*), (array_agg(id ORDER BY id DESC))[1:50],
                           (array_agg(id ORDER BY tests_total DESC, id DESC))[1:20] FROM own GROUP BY 1"""):
                found[tenant].update(jobs=newest, big=big, pages=max(total // 50 // 2, 1))
            for tenant, project in self._projects(ids):
                found[tenant]["project"] = project
            for tenant, suite, host in self._db.execute("""
                    SELECT DISTINCT ON (o.tenant_id) o.tenant_id, o.suite_name, e.name
                    FROM own o JOIN perftracker_envnodemodel e ON e.job_id = o.id ORDER BY o.tenant_id, o.id DESC"""):
                found[tenant].update(suite=suite, host=host)
            for tenant, words in self._db.execute(
                    "SELECT tenant_id, (array_agg(DISTINCT lower(suite_name)))[1:20] FROM own GROUP BY 1"):
                found[tenant]["words"] = [f"nightly {word}" for word in words]
            for tenant, last in self._db.execute("""
                    SELECT tenant_id, (array_agg(ARRAY[id::text, _job_ids] ORDER BY id DESC))[1:20]
                    FROM perftracker_comparisonmodel WHERE tenant_id = ANY(%s) GROUP BY 1""", [ids]):
                found[tenant]["comparisons"] = [[int(id_), jobs_] for id_, jobs_ in last]
            for tenant, regression in self._db.execute(
                    "SELECT tenant_id, min(id) FROM perftracker_regressionmodel WHERE tenant_id = ANY(%s) GROUP BY 1", [ids]):
                found[tenant]["regression"] = regression
        return {scope: [{"tenant": n, **found[world.tenant_id(n)]} for n in numbers
                        if {"jobs", "comparisons", "regression"} <= found[world.tenant_id(n)].keys()]
                for scope, numbers in tenants.items()}

    def volume(self) -> dict:
        """It must be fast, so the numbers of rows are the ones of the statistics."""
        rows = dict(self._db.execute("SELECT relname, n_live_tup FROM pg_stat_user_tables").fetchall())
        size = self._db.execute("SELECT pg_database_size(current_database())").fetchone()[0]
        return {"Database size": (round(size / 2 ** 30, 2), "GB"), "Jobs": rows["perftracker_jobmodel"],
                "Tests": rows["perftracker_testmodel"], "Comparisons": rows["perftracker_comparisonmodel"],
                "Problems": rows["perftracker_problemmodel"], "Tenants": rows["perftracker_tenant"]}
