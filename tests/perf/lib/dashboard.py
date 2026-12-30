"""The Grafana dashboard of a run: what limited the server, what it did, and the load of every container.

perftrackerlib builds it, see `perftrackerlib.metrics.dashboards`. Here are only the rows about PerfTracker. The server gives
the metrics itself, at `/metrics`. The suite sends the dashboard to the PerfTracker with the results, which puts it into its
Grafana and links the job and each result to it."""

from perftrackerlib.metrics.dashboards import connectionsChart, ptChart, ptRow, responseTimeChart, runDashboard

RUN = 'run="$run"'
# The scrapes themselves are not a part of the load
SERVER = f'job="tested-server",{RUN},view!~".*metrics"'
# The metrics come every second
INTERVAL = "5s"


def by_view(expression: str) -> str:
    """`perftracker.views.pt_job_status_json` is `pt_job_status_json` in the legend."""
    return f'sum(label_replace({expression}, "view", "$1", "view", ".*[.]([^.]+)")) by (method, view)'


def rate(metric: str, more: str = "") -> str:
    return f"rate(django_http_{metric}{{{SERVER}{more}}}[$__interval])"


def rows() -> list:
    count = by_view(rate("requests_latency_seconds_by_view_method_count"))
    seconds = by_view(rate("requests_latency_seconds_by_view_method_sum"))
    errors = {f"answers {digit}xx": "sum(" + rate("responses_total_by_status_view_method_total", f',status=~"{digit}.."')
              + ") or vector(0)" for digit in (4, 5)}
    clients = f'sum(rate(container_cpu_usage_seconds_total{{{RUN},name="perftracker_perf_clients_01"}}[$__interval]))'
    return [
        ptRow("Requests and connections", [
            ptChart("Server: requests/sec", {"{{method}} {{view}}": f"{count} > 0"}, "reqps",
                    "By the counters of the server. The name is the one of the view in its code", interval=INTERVAL),
            connectionsChart(more={"CPU of the connected tenants": clients}, right={"CPU of the connected tenants": "short"},
                             help="The CPU, in cores, is the one of the clients of the progressive load"),
        ]),
        ptRow("Errors and response time", [
            ptChart("Server: errors/sec", errors, "reqps", "By the counters of the server", width=8, interval=INTERVAL,
                    colors={"answers 4xx": "yellow", "answers 5xx": "red"}),
            ptChart("Server: average time of a request", {"{{method}} {{view}}": f"{seconds} / ({count} > 0)"}, "s",
                    "By the clock of the server", width=8, interval=INTERVAL),
            responseTimeChart(width=8),
        ]),
    ]


def dashboard() -> dict:
    return runDashboard("perf-run-perftracker", "Performance: PerfTracker, whole run", rows=rows(), links={},
                        titles={"server": "Tested PerfTracker", "perftracker": "PerfTracker with the results"})
