"""Writes the dashboards of performance tests, `dashboards/perf-run.json`, `perf-results.json` and `perf-chart.json`:

    perf-run      the whole run over time, with a marker for each step: the used part of the limits of each node, the load,
                  and what the containers, the host and PostgreSQL did. A suite can upload its own version, with more rows
    perf-results  all charts of the results of a job
    perf-chart    one chart of PerfTracker, with its X-axis and its lines. The X-axis of the load of the environment is
                  the size of the data

Do not edit these files by hand. Change this script or perftrackerlib, and run it:

    python3 -m venv .venv && .venv/bin/pip install 'perftrackerlib~=0.31.0'
    .venv/bin/python compose/grafana/generate.py

`perf-run` is in perftrackerlib (`metrics/dashboards.py`), because the suites build their own versions of it. The list of the
charts of `perf-chart` is there too (`metrics/usage.py`): the suites send its data, and it finds them by the titles of the
charts. The server does not need this script and this version of perftrackerlib.
"""

import json
from pathlib import Path

from perftrackerlib.metrics.dashboards import (
    RUN, RUN_DASHBOARD, SOURCE, STICKY, Dashboard, dashboard_link, right_axis, run_dashboard_variable, run_variables,
    runDashboard, variable, whole_run,
)
from perftrackerlib.metrics.run import CHART_DASHBOARD, RESULTS_DASHBOARD
from perftrackerlib.metrics.usage import ROWS, Chart, Expressions, charts

ERRORS = "test errors"
SERVER = "Gears server"
# The titles of the rows
ROW_TITLES = {**ROWS, "server": SERVER}
P95 = "Each dot is the 95th percentile of all samples during the load of one test."


def over_size(title: str, query: str, column: str, unit: str = "short", overrides: list = (), x: str = "size",
              x_name: str = "size of the data", **more) -> dict:
    """A chart with the label `x` as the X-axis, by default the size of the data. `column` is the label that gives the
    name of a line."""
    size = f"{x}\\{column}"
    return {
        "type": "xychart", "title": title, **more,
        "targets": [{"refId": "A", "datasource": SOURCE, "expr": query, "instant": True, "range": False, "format": "table"}],
        "transformations": [
            {"id": "groupingToMatrix", "options": {"rowField": x, "columnField": column, "valueField": "Value"}},
            {"id": "convertFieldType", "options": {"conversions": [{"targetField": size, "destinationType": "number"}]}},
            {"id": "sortBy", "options": {"sort": [{"field": size}]}},
        ],
        "fieldConfig": {
            "defaults": {"unit": unit, "min": 0,
                         "custom": {"show": "points+lines", "lineWidth": 2, "pointSize": {"fixed": 5}, "axisLabel": " "}},
            "overrides": [{"matcher": {"id": "byName", "options": size}, "properties": [
                {"id": "unit", "value": "short"}, {"id": "displayName", "value": x_name}]}, *overrides],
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


def own_x(query: str) -> str:
    """The label `x` of every series is its X value: its own one, or the size of the data.

    A test can have another X-axis than the size of the data, for example the number of clients. Then perftrackerlib
    0.10.0 sends the labels `x` and `x_name`, and the size of the data is the line of the chart, in the label `line`."""
    return f'(label_match({query}, "x", ".+") or label_copy(label_mismatch({query}, "x", ".+"), "size", "x"))'


def named(query: str) -> str:
    """The label `line` of every series is the name of its line: its own one, or the name of the chart."""
    return f'(label_match({query}, "line", ".+") or label_copy(label_mismatch({query}, "line", ".+"), "chart", "line"))'


def chart_dashboard() -> dict:
    chart = variable("chart", "Chart", whole_run("perf_result", RUN), '/chart="([^"]+)"/')
    # The step that gave this result. One step can give several results, for example a rate and a latency.
    step = variable("step", "Step", whole_run("perf_result", f'{RUN},chart="$chart"'), '/step="([^"]+)"/', hide=2)
    # The range of the X-axis: the cards and all charts use only the selected sizes
    size = variable("size", "Size of the data", whole_run("perf_result", f'{RUN},chart="$chart"'), '/size="([^"]+)"/', sort=3,
                    multi=True, includeAll=True, allValue=".*", current={"text": ["All"], "value": ["$__all"]})
    # The name of the X-axis of the main chart
    of_chart = whole_run("perf_result", f'{RUN},chart="$chart"')
    x_name = variable("x_name", "x_name", f'label_match({of_chart}, "x_name", ".+") or label_set(label_mismatch({of_chart}, '
                      '"x_name", ".+"), "x_name", "size of the data")', '/x_name="([^"]+)"/', hide=2)
    # The time of the run, for the link to its dashboard. Unix time in ms
    def moment(name, query):
        return variable(name, name, f"1000 * ({query})", r"/ (\d+) \d+$/", hide=2)

    begin = moment("begin", f'min({whole_run("perf_run", RUN).replace("last_", "tfirst_")}) - 15')
    end = moment("end", f'max({whole_run("perf_result", RUN).replace("last_", "tlast_")}) + 15')
    board = Dashboard(
        CHART_DASHBOARD, "Performance: one chart",
        [*run_variables(), run_dashboard_variable(), chart, step, size, x_name, begin, end],
        timepicker={"hidden": True},
        links=[{**dashboard_link("Whole run", "$board"),
                "url": dashboard_link("", "$board")["url"] + "&from=$begin&to=$end"},
               dashboard_link("Results", RESULTS_DASHBOARD)],
    )
    selected = f'{RUN},chart="$chart",size=~"$size"'
    result, errors = whole_run("perf_result", selected), whole_run("perf_errors", selected)
    # Grafana draws two lines with the same unit on one axis, so the errors have their own unit
    red = right_axis(ERRORS, "suffix: errors")
    red["properties"] += [{"id": "color", "value": {"mode": "fixed", "fixedColor": "red"}}, {"id": "decimals", "value": 0}]
    # The main chart is the chart of PerfTracker: the same X-axis and the same lines. The errors of all lines are one line
    main = f'{named(own_x(result))} or label_set(sum({own_x(errors)}) by (x), "line", "{ERRORS}")'
    board.add(over_size("$chart", main, "line", overrides=[red], x="x", x_name="$x_name"), 18, 8, STICKY)
    board.column([
        card("Average", f"avg({result})", "green", description="Average of the main chart for the selected sizes of the data"),
        card("Test errors", f"sum({errors})", "red", description="Sum for the selected sizes of the data. A dash is no errors, "
             "`no data` is a run of an old suite that did not send them."),
    ], 6, 8)
    add_usage(board, lambda chart, title, unit: over_size(
        title, whole_run("perf_usage", f'{RUN},step="$step",size=~"$size",panel="{chart.title}"'), "series", unit,
        usage_overrides(chart), description=f"{P95} {chart.help}".strip()))
    return board.json


def results_dashboard() -> dict:
    board = Dashboard(
        RESULTS_DASHBOARD, "Performance: results", run_variables(),
        links=[dashboard_link("Whole run", "$board", keepTime=True)],
    )
    result = over_size("$chart", whole_run("perf_result", f'{RUN},chart=~"$chart"'), "chart")
    result["options"]["legend"]["showLegend"] = False
    board.add({**result, "repeat": "chart", "repeatDirection": "h", "maxPerRow": 4, "links": [{
        "title": "Open the dashboard of this chart",
        "url": f"/grafana/d/{CHART_DASHBOARD}?var-run=$run&${{comparison:queryparam}}&var-chart=${{chart:percentencode}}"}]})
    board.json["templating"]["list"] += [run_dashboard_variable(), variable(
        "chart", "Results", whole_run("perf_result", RUN), '/chart="([^"]+)"/', multi=True, includeAll=True,
        current={"text": ["All"], "value": ["$__all"]})]
    return board.json


if __name__ == "__main__":
    folder = Path(__file__).resolve().parent / "dashboards"
    run = runDashboard(titles={"server": SERVER})
    for name, dashboard in ((CHART_DASHBOARD, chart_dashboard()), (RUN_DASHBOARD, run), (RESULTS_DASHBOARD, results_dashboard())):
        (folder / f"{name}.json").write_text(json.dumps(dashboard, indent=2) + "\n")
