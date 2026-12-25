"""The load of the environment of a job: CPU, memory, disk and network of each of its nodes while the job ran.

A test suite sends the metrics of its containers, of their virtual machine and of the host to VictoriaMetrics, with the
label `run`. Grafana shows them in the dashboard 'Performance: environment'. The page of a job shows the same series in
its card Environment, next to the limits of the nodes, so they are read from the same place: settings.METRICS_URL
"""
import json
import logging
import math
import re
from urllib.parse import urlencode
from urllib.request import Request, urlopen

from django.conf import settings
from django.utils import timezone

from perftracker.grafana import _links, _run
from perftracker.models.env_node import EnvNodeModel
from perftracker.models.job import JOB_RUNNING

POINTS = 120       # a chart of the page is about this wide, in pixels
TIMEOUT_SEC = 5

# A series of each container: its name is the label `name`. rate() without a window is MetricsQL: the window is the step
# of the chart, but never shorter than the interval between the samples
CONTAINERS = {
    'cpu': 'sum by (name) (rate(container_cpu_usage_seconds_total{%s}))',                # cores
    'ram': 'sum by (name) (container_memory_working_set_bytes{%s})',                     # bytes
    'rd': 'sum by (name) (rate(container_fs_reads_total{%s}))',                          # requests per second
    'wr': 'sum by (name) (rate(container_fs_writes_total{%s}))',
    'rdb': 'sum by (name) (rate(container_fs_reads_bytes_total{%s}))',                   # bytes per second
    'wrb': 'sum by (name) (rate(container_fs_writes_bytes_total{%s}))',
    'rx': 'sum by (name) (rate(container_network_receive_bytes_total{%s}))',
    'tx': 'sum by (name) (rate(container_network_transmit_bytes_total{%s}))',
    # The part of the time when the container wanted more CPU than its limit allows
    'thr': 'sum by (name) (rate(container_cpu_cfs_throttled_periods_total{%s}))'
           ' / sum by (name) (rate(container_cpu_cfs_periods_total{%s}))',
}
# The virtual machine of the containers, by node_exporter in it
VM = {
    'cpu': 'sum(rate(node_cpu_seconds_total{%s,mode!~"idle|iowait"}))',
    'ram': 'sum(node_memory_MemTotal_bytes{%s}) - sum(node_memory_MemAvailable_bytes{%s})',
}
# The computer, by the test suite itself
HOST = {
    'cpu': 'sum(rate(perf_host_cpu_seconds_total{%s,mode=~"user|system"}))',
    'ram': 'sum(perf_host_memory_used_bytes{%s})',
}

logger = logging.getLogger(__name__)


def run_of(job):
    """The value of the label `run` of the metrics of the job: it is in the links to Grafana, or the start of the uuid"""
    run = next(filter(None, map(_run, _links(job).values())), None) or str(job.uuid)[:8]
    return run if re.fullmatch(r'[\w.:-]{1,64}', run) else None


def _query(query, begin, end, step):
    """{name of the container, or '': [a value or None for each step]}"""
    data = urlencode({'query': query, 'start': begin, 'end': end, 'step': step}).encode()
    with urlopen(Request(settings.METRICS_URL.rstrip('/') + '/api/v1/query_range', data), timeout=TIMEOUT_SEC) as f:
        result = json.load(f)['data']['result']
    count, series = int((end - begin) // step) + 1, {}
    for one in result:
        values = [None] * count
        for time, value in one['values']:
            n, value = int(round((float(time) - begin) / step)), float(value)
            if 0 <= n < count and math.isfinite(value):
                values[n] = float('%.4g' % value)
        series[one['metric'].get('name', '')] = values
    return series


def job_usage(job):
    """
    {begin, end, step: seconds, nodes: {name: {cpu, ram, ...}}, vm: {cpu, ram}, host: {cpu, ram}}, the series are lists
    with a value for each step. Without the metrics there are no nodes, and `message` says why
    """
    live = job.pt_get_status()['name'] == JOB_RUNNING
    begin, end = int(job.begin.timestamp()), int((timezone.now() if live else job.end).timestamp())
    step = max(1, math.ceil((end - begin) / POINTS))
    ret = {'begin': begin, 'end': end, 'step': step, 'nodes': {}, 'vm': {}, 'host': {}}
    run = run_of(job)
    if not getattr(settings, 'METRICS_URL', '') or not run or end <= begin:
        ret['message'] = 'The server has no address of the metrics' if run and end > begin else 'The job has no metrics'
        return ret

    names = set(EnvNodeModel.objects.filter(job=job).values_list('name', flat=True))
    label = 'run="%s"' % run
    try:
        for key, query in CONTAINERS.items():
            for name, values in _query(query.replace('%s', label), begin, end, step).items():
                if name in names:
                    ret['nodes'].setdefault(name, {})[key] = values
        for part, queries in (('vm', VM), ('host', HOST)):
            for key, query in queries.items():
                series = _query(query.replace('%s', label), begin, end, step)
                if '' in series:
                    ret[part][key] = series['']
    except (OSError, ValueError, KeyError, TypeError) as e:
        logger.warning("can't read the metrics of the job #%s from %s: %s", job.id, settings.METRICS_URL, e)
        ret.update(nodes={}, vm={}, host={}, message='The metrics are not available')
    return ret
