"""Links from PerfTracker to Grafana, and the list of comparisons for the filters of its dashboards.

A test suite that sends its metrics to Grafana gives each run a name, and adds links with `var-run=<name>`:
  - to the job, any link
  - to a test, the link `Grafana: this chart by data size`. It opens the chart of this test. Older clients call it
    `Grafana chart`
"""
import json
from urllib.parse import parse_qsl, urlencode, urlsplit, urlunsplit

# The first name that a test has. The second one is of perftrackerlib before 0.8.0
CHART_LINKS = ("Grafana: this chart by data size", "Grafana chart")


def _links(obj):
    """Links of a job or a test: {name: url}"""
    try:
        links = json.loads(obj.links or "{}")
    except ValueError:
        return {}
    return links if isinstance(links, dict) else {}


def _run(url):
    return dict(parse_qsl(urlsplit(str(url)).query)).get("var-run")


def comparison_filter(cmp_id, jobs):
    """The value of the filter `Comparison`, for example `comparison-2|5cc0b364|c0952dd4`.

    It is a regular expression for the runs. The first part makes it unique: two comparisons can have the same jobs."""
    runs = []
    for job in jobs:
        run = next(filter(None, map(_run, _links(job).values())), None)
        if run and run not in runs:
            runs.append(run)
    return "|".join(["comparison-%s" % cmp_id] + runs) if runs else ""


def chart_url(test, comparison):
    """The dashboard with the chart of the test, or an empty string"""
    links = _links(test)
    url = urlsplit(str(next((links[name] for name in CHART_LINKS if links.get(name)), "")))
    if url.scheme not in ("http", "https"):
        return ""
    query = dict(parse_qsl(url.query))
    if comparison:
        query["var-comparison"] = comparison
    return urlunsplit(url._replace(query=urlencode(query)))


def comparisons_metrics(comparisons):
    """All comparisons in the text format of Prometheus"""
    lines = []
    for cmp in comparisons:
        runs = comparison_filter(cmp.id, cmp.pt_get_jobs())
        if runs:
            title = "#%d %s" % (cmp.id, cmp.title)
            # Grafana finds the title with a regular expression that ends at a quote
            title = " ".join(title.replace("\\", "/").replace('"', "'").split())
            runs = runs.replace("\\", "").replace('"', "").replace("\n", "")
            lines.append('perf_comparison{id="%d",title="%s",runs="%s"} 1\n' % (cmp.id, title, runs))
    return "".join(lines)
