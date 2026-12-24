"""Writes the dashboards of performance tests, `dashboards/perf-chart.json` and `dashboards/perf-run.json`:

    perf-chart   one chart of PerfTracker. The X-axis is the size of the data
    perf-run     the whole run over time, with a marker for each step

Do not edit these files by hand. Change this script and run it:

    python3 -m venv .venv && .venv/bin/pip install 'perftrackerlib~=0.4.0'
    .venv/bin/python compose/grafana/generate.py

Both dashboards have the same charts of the containers, the host and PostgreSQL. Their list is in perftrackerlib
(`metrics/usage.py`), because the test suites need it too: they send the data of `perf-chart`, and it finds them by the titles
of the charts. The server does not need this script and this version of perftrackerlib.
"""

import json
from pathlib import Path

from perftrackerlib.metrics.run import CHART_DASHBOARD, RUN_DASHBOARD
from perftrackerlib.metrics.usage import ROWS, Chart, Expressions, charts

SOURCE = {"type": "prometheus", "uid": "victoriametrics"}
RUN = 'run="$run"'
# nginx of PerfTracker keeps the panel with this number at the top of the page
STICKY = 1000
ERRORS = "test errors"
# The titles of the rows
ROW_TITLES = {**ROWS, "server": "Gears Server"}
P95 = "Each dot is the 95th percentile of all samples during the load of one test."


def whole_run(metric: str, labels: str = "") -> str:
    """Finds single samples of a run for any time range of the dashboard: 30 days back and 30 days ahead."""
    return f"last_over_time({metric}{{{labels}}}[60d] offset -30d)"


class Dashboard:
    def __init__(self, uid: str, title: str, variables: list, **more):
        self._panels, self._y, self._x = [], 0, 0
        self._number = 0
        self.json = {
            "uid": uid, "title": title, "tags": ["perf"], "timezone": "browser", "schemaVersion": 39, "graphTooltip": 1,
            "time": {"from": "now-30m", "to": "now"}, "templating": {"list": variables}, "panels": self._panels, **more,
        }

    def row(self, title: str) -> None:
        self._line_end()
        self._add({"type": "row", "title": title, "collapsed": False, "panels": []}, 24, 1)

    def add(self, panel: dict, width: int = 6, height: int = 7, number: int = None) -> None:
        self._add({"datasource": SOURCE, **panel}, width, height, number)

    def _add(self, panel, width, height, number=None):
        if self._x + width > 24:
            self._line_end()
        self._number += 1
        self._height = height
        self._panels.append({"id": number or self._number, **panel,
                             "gridPos": {"x": self._x, "y": self._y, "w": width, "h": height}})
        self._x += width

    def column(self, panels: list, width: int, height: int) -> None:
        """Puts panels below each other, to the right of the last panel. `height` is the height of all together."""
        each = height // len(panels)
        for n, panel in enumerate(panels):
            self._number += 1
            self._panels.append({"id": self._number, "datasource": SOURCE, **panel,
                                 "gridPos": {"x": self._x, "y": self._y + n * each, "w": width, "h": each}})
        self._x += width

    def _line_end(self):
        if self._x:
            self._y += self._height
            self._x = 0


def variable(name: str, label: str, query: str, regex: str, **more) -> dict:
    query = f"query_result({query})"
    return {"name": name, "label": label, "type": "query", "datasource": SOURCE, "refresh": 2, "regex": regex,
            "query": {"query": query, "refId": name}, "definition": query, "sort": 7, **more}


def run_variables() -> list:
    """The filters `Comparison` and `Job`. A comparison is optional, and it limits the choice of jobs.

    PerfTracker lists its comparisons in the metric `perf_comparison`. The value of the filter is a regular expression
    for the names of the runs, for example `comparison-2|5cc0b364|c0952dd4`.
    """
    jobs = whole_run("perf_run", 'run=~"${comparison:raw}"').replace("last_", "tlast_")
    return [
        # The comparisons of now: the user can create them later than the time range of the dashboard
        variable("comparison", "Comparison", "perf_comparison @ now()", '/runs="(?<value>[^"]+)".*title="(?<text>[^"]+)"/', sort=4,
                 includeAll=True, allValue=".*", current={"text": "All", "value": "$__all"}),
        # The newest job is the first
        variable("run", "Job", f"sort_desc({jobs})", '/run="(?<value>[^"]+)".*title="(?<text>[^"]+)"/', sort=0),
    ]


def right_axis(name: str, unit: str) -> dict:
    return {"matcher": {"id": "byName", "options": name}, "properties": [
        {"id": "unit", "value": unit}, {"id": "custom.axisPlacement", "value": "right"},
        {"id": "custom.lineStyle", "value": {"fill": "dash", "dash": [6, 4]}},
    ]}


def over_size(title: str, query: str, column: str, unit: str = "short", overrides: list = (), **more) -> dict:
    """A chart with the size of the data as the X-axis. `column` is the label that gives the name of a line."""
    size = f"size\\{column}"
    return {
        "type": "xychart", "title": title, **more,
        "targets": [{"refId": "A", "datasource": SOURCE, "expr": query, "instant": True, "range": False, "format": "table"}],
        "transformations": [
            {"id": "groupingToMatrix", "options": {"rowField": "size", "columnField": column, "valueField": "Value"}},
            {"id": "convertFieldType", "options": {"conversions": [{"targetField": size, "destinationType": "number"}]}},
            {"id": "sortBy", "options": {"sort": [{"field": size}]}},
        ],
        "fieldConfig": {
            "defaults": {"unit": unit, "min": 0,
                         "custom": {"show": "points+lines", "lineWidth": 2, "pointSize": {"fixed": 5}, "axisLabel": " "}},
            "overrides": [{"matcher": {"id": "byName", "options": size}, "properties": [
                {"id": "unit", "value": "short"}, {"id": "displayName", "value": "size of the data"}]}, *overrides],
        },
        "options": {"mapping": "auto", "series": [], "tooltip": {"mode": "single"},
                    "legend": {"showLegend": True, "displayMode": "list", "placement": "bottom"}},
    }


def card(title: str, query: str, color: str, unit: str = "short", **more) -> dict:
    """One big number. Zero is a dash. Zero and `no data` have no color."""
    dash = {"type": "value", "options": {"0": {"text": "-"}}}
    steps = [{"value": None, "color": "text"}, {"value": 1e-9, "color": color}]
    return {
        "type": "stat", "title": title, **more,
        "targets": [{"refId": "A", "datasource": SOURCE, "expr": query, "instant": True, "range": False}],
        "fieldConfig": {"defaults": {"unit": unit, "noValue": "no data", "mappings": [dash],
                                     "color": {"mode": "thresholds"}, "thresholds": {"mode": "absolute", "steps": steps}},
                        "overrides": []},
        "options": {"colorMode": "value", "graphMode": "none", "textMode": "value", "justifyMode": "center",
                    "reduceOptions": {"calcs": ["lastNotNull"], "fields": "", "values": False}},
    }


def over_time(title: str, targets: list, unit: str, overrides: list = (), **more) -> dict:
    return {
        "type": "timeseries", "title": title, "interval": "2s", **more,
        "targets": [{"refId": chr(65 + n), "datasource": SOURCE, "expr": query, "legendFormat": name}
                    for n, (name, query) in enumerate(targets)],
        "fieldConfig": {"defaults": {"unit": unit, "min": 0, "custom": {"showPoints": "never", "spanNulls": 15000}},
                        "overrides": list(overrides)},
        "options": {"tooltip": {"mode": "multi", "sort": "desc"}, "legend": {"displayMode": "list", "placement": "bottom"}},
    }


def usage_overrides(chart: Chart) -> list:
    return [right_axis(series.name, series.right) for series in chart.series if series.right]


def add_usage(board: Dashboard, draw) -> None:
    row = None
    for chart in charts(Expressions("$run", "$__interval"), rows=ROW_TITLES):
        if chart.row != row:
            row = chart.row
            board.row(row)
        unit = "short" if chart.unit == "cores" else chart.unit
        title = f"{chart.title}, cores" if chart.unit == "cores" else chart.title
        board.add(draw(chart, title, unit))


def chart_dashboard() -> dict:
    chart = variable("chart", "Chart", whole_run("perf_result", RUN), '/chart="([^"]+)"/')
    # The step that gave this result. One step can give several results, for example a rate and a latency.
    step = variable("step", "Step", whole_run("perf_result", f'{RUN},chart="$chart"'), '/step="([^"]+)"/', hide=2)
    # The range of the X-axis: the cards and all charts use only the selected sizes
    size = variable("size", "Size of the data", whole_run("perf_result", f'{RUN},chart="$chart"'), '/size="([^"]+)"/', sort=3,
                    multi=True, includeAll=True, allValue=".*", current={"text": ["All"], "value": ["$__all"]})
    # The time of the run, for the link to its dashboard. Unix time in ms
    def moment(name, query):
        return variable(name, name, f"1000 * ({query})", r"/ (\d+) \d+$/", hide=2)

    begin = moment("begin", f'min({whole_run("perf_run", RUN).replace("last_", "tfirst_")}) - 15')
    end = moment("end", f'max({whole_run("perf_result", RUN).replace("last_", "tlast_")}) + 15')
    board = Dashboard(
        CHART_DASHBOARD, "Performance: one chart", [*run_variables(), chart, step, size, begin, end],
        timepicker={"hidden": True},
        links=[{"type": "link", "title": "Whole run", "url": f"/grafana/d/{RUN_DASHBOARD}?var-run=$run&${{comparison:queryparam}}"
                                                                    "&from=$begin&to=$end",
                "icon": "dashboard"}],
    )
    selected = f'{RUN},chart="$chart",size=~"$size"'
    result, errors = whole_run("perf_result", selected), whole_run("perf_errors", selected)
    # Grafana draws two lines with the same unit on one axis, so the errors have their own unit
    red = right_axis(ERRORS, "suffix: errors")
    red["properties"] += [{"id": "color", "value": {"mode": "fixed", "fixedColor": "red"}}, {"id": "decimals", "value": 0}]
    board.add(over_size("$chart", f'{result} or label_set({errors}, "chart", "{ERRORS}")', "chart", overrides=[red]),
              18, 8, STICKY)
    board.column([
        card("Average", f"avg({result})", "green", description="Average of the main chart for the selected sizes of the data"),
        card("Test errors", f"sum({errors})", "red", description="Sum for the selected sizes of the data. A dash is no errors, "
             "`no data` is a run of an old suite that did not send them."),
    ], 6, 8)
    add_usage(board, lambda chart, title, unit: over_size(
        title, whole_run("perf_usage", f'{RUN},step="$step",size=~"$size",panel="{chart.title}"'), "series", unit,
        usage_overrides(chart), description=f"{P95} {chart.help}".strip()))
    return board.json


def run_dashboard() -> dict:
    markers = {
        "name": "Steps", "enable": True, "iconColor": "rgba(130, 140, 255, 0.35)", "datasource": SOURCE,
        "expr": f"last_over_time(perf_step{{{RUN}}}[$__interval])", "step": "5s", "useValueForTime": "on",
        "titleFormat": "Start: {{step}}", "textFormat": "size of the data: {{size}}",
    }
    board = Dashboard(
        RUN_DASHBOARD, "Performance: whole run", run_variables(), annotations={"list": [markers]},
        links=[{"type": "dashboards", "tags": ["perf-gear"], "title": "Gear", "includeVars": True, "keepTime": True}],
    )
    requests = f"rate(sum(last_over_time(k6_http_reqs{{{RUN}}}[1d])) by (name)[10s:2s])"
    latency = f"histogram_quantile(0.95, sum(last_over_time(k6_http_req_duration_bucket{{{RUN}}}[3s])) by (le, name))"
    slow = {"matcher": {"id": "byRegexp", "options": "/p95/"}, "properties": right_axis("", "ms")["properties"]}
    board.add(over_time("Load: requests per second, and their p95 latency",
                        [("{{name}}", requests), ("{{name}}, p95", latency)], "reqps", [slow]), 24, 8, STICKY)
    add_usage(board, lambda chart, title, unit: over_time(
        title, [(series.name, series.expression) for series in chart.series], unit, usage_overrides(chart),
        description=chart.help))
    board.row("More about the database and the Docker host")
    slowest = f"topk(5, sum(rate(pg_stat_statements_seconds_total{{{RUN}}}[$__interval])) by (datname, queryid))"
    board.add(over_time("Slowest statements by total time", [("{{datname}} {{queryid}}", slowest)], "s",
                        description="Seconds per second. Find the text by queryid in pg_stat_statements."), 12)
    host = f"sum(rate(node_cpu_seconds_total{{{RUN},mode!='idle'}}[$__interval])) by (mode)"
    board.add(over_time("CPU of the Docker host, cores", [("{{mode}}", host)], "short"))
    free = f"node_memory_MemAvailable_bytes{{{RUN}}}"
    board.add(over_time("Memory of the Docker host", [
        ("used", f"node_memory_MemTotal_bytes{{{RUN}}} - {free}"), ("free", free)], "bytes"))
    board.row("Results: the X-axis is the size of the data")
    result = over_size("$chart", whole_run("perf_result", f'{RUN},chart=~"$chart"'), "chart")
    result["options"]["legend"]["showLegend"] = False
    board.add({**result, "repeat": "chart", "repeatDirection": "h", "maxPerRow": 4, "links": [{
        "title": "Open the dashboard of this chart",
        "url": f"/grafana/d/{CHART_DASHBOARD}?var-run=$run&${{comparison:queryparam}}&var-chart=${{chart:percentencode}}"}]})
    board.json["templating"]["list"].append(variable(
        "chart", "Results", whole_run("perf_result", RUN), '/chart="([^"]+)"/', multi=True, includeAll=True,
        current={"text": ["All"], "value": ["$__all"]}))
    return board.json


if __name__ == "__main__":
    folder = Path(__file__).resolve().parent / "dashboards"
    for name, dashboard in ((CHART_DASHBOARD, chart_dashboard()), (RUN_DASHBOARD, run_dashboard())):
        (folder / f"{name}.json").write_text(json.dumps(dashboard, indent=2) + "\n")
