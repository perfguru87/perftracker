"""What a request costs the server and the database. It asks PostgreSQL and the control groups of
the containers before and after each step. It is in the description of each result, and the queries of the
step are in its logs. So these numbers need no metrics, and they are exact, also for a short step."""

from pathlib import Path

from .stack import WORK, Stack

QUERIES = """
    SELECT calls, total_exec_time, rows, shared_blks_hit + shared_blks_read, temp_blks_written, query
    FROM pg_stat_statements s JOIN pg_database d ON d.oid = s.dbid
    WHERE datname = current_database() AND query NOT LIKE '%pg_stat%' ORDER BY total_exec_time DESC"""
SHOWN = 15


class Meter:
    def __init__(self, stack: Stack):
        self._stack = stack
        self._db = stack.connect()

    def start(self) -> None:
        self._db.execute("SELECT pg_stat_statements_reset()")
        self._cpu = self._stack.cpu_seconds()

    def stop(self, requests: int) -> tuple:
        """What one action needed, for people, and the file with the queries. `requests` is the number of actions."""
        cpu = {role: seconds - self._cpu.get(role, 0) for role, seconds in self._stack.cpu_seconds().items()}
        rows = self._db.execute(QUERIES).fetchall()
        requests = max(requests, 1)
        text = (f"One action needed {1000 * cpu['database'] / requests:.2f} ms of CPU of the database, "
                f"{sum(r[0] for r in rows) / requests:.1f} queries with {sum(r[1] for r in rows) / requests:.2f} ms, which "
                f"read {sum(r[3] for r in rows) / requests:,.0f} pages of 8 KB")
        if "server" in cpu:
            text += (f", and {1000 * cpu['server'] / requests:.2f} ms of CPU of the server. The server had "
                     f"{self._stack.memory_mb('server'):,.0f} MB of memory after the test.")
        else:
            text += ". The server crashed during the test."
        file = WORK / "queries.txt"
        lines = [text, "", "   calls    ms per call   % of the time   rows per call   pages per call   temp pages  query"]
        total = sum(r[1] for r in rows) or 1
        for calls, ms, count, pages, temp, query in rows[:SHOWN]:
            lines.append(f"{calls:8d} {ms / calls:14.3f} {100 * ms / total:15.1f} {count / calls:15.1f} {pages / calls:16.1f} "
                         f"{temp:12d}  {' '.join(query.split())[:1500]}")
        Path(file).write_text("\n".join(lines) + "\n")
        return text, file
