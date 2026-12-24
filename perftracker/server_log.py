"""The errors in the server logs, which are attached to the jobs as artifacts.

An error belongs to a job or a test when the time of its line is between their begin and end. The same rules are in
parseLog() of static/js/pt_new.js, which shows the lines of a log
"""
import re
from array import array
from bisect import bisect_left, bisect_right
from collections import defaultdict
from datetime import datetime, timezone

from django.db import IntegrityError, transaction
from django.db.models import Q

from perftracker.models.artifact import ArtifactLinkModel, ArtifactLogErrorsModel, ArtifactMetaModel

MAX_LOGS = 3                    # of a job
MAX_FILE_SIZE = 1000 * 1000     # as it is stored, usually compressed
MAX_TEXT_SIZE = 16 << 20
MAX_LINE_SIZE = 64 << 10
MAX_JOBS = 200
LOGS = (Q(mime__startswith='text/plain') | Q(filename__iendswith='.log')) & Q(size__lt=MAX_FILE_SIZE)

COLOR_RE = re.compile(r'\x1b\[[0-9;]*m')
LEVEL_RE = re.compile(r'\b(FATAL|CRITICAL|PANIC|ERROR|WARNING|WARN)\b', re.IGNORECASE)
ERROR_RE = re.compile(rb'FATAL|CRITICAL|PANIC|ERROR|\x1b', re.IGNORECASE)  # a quick check, colors can split a word
TIME_RE = re.compile(r'\d{4}-\d\d-\d\d[T ]\d\d:\d\d:\d\d(?:[.,]\d+)?(?:Z|[+-]\d\d:?\d\d)?', re.ASCII)


def _ms(time):
    return int(time.timestamp() * 1000)


def _lines(f):
    size = 0
    while size < MAX_TEXT_SIZE:
        line = f.readline(MAX_LINE_SIZE)
        if not line:
            return
        size += len(line)
        if ERROR_RE.search(line):
            yield line.decode('utf-8', 'replace')


def pt_error_times(lines):
    """The sorted times of the lines with errors, in milliseconds. A time without a zone is in UTC"""
    times = array('q')
    for line in lines.split('\n') if isinstance(lines, str) else lines:
        line = COLOR_RE.sub('', line)
        level = LEVEL_RE.search(line[:400])
        if not level or level.group(1).upper().startswith('W'):
            continue
        found = TIME_RE.search(line[:80])
        if not found:
            continue
        try:
            time = datetime.fromisoformat(found.group(0))
        except ValueError:
            continue
        times.append(_ms(time if time.tzinfo else time.replace(tzinfo=timezone.utc)))
    return array('q', sorted(times))


def _artifact_error_times(artifact):
    saved = getattr(artifact, 'log_errors', None)
    if saved and saved.uploaded_dt == artifact.uploaded_dt:
        return array('q', bytes(saved.times))
    try:
        with artifact.pt_open() as f:
            times = pt_error_times(_lines(f))
    except (OSError, EOFError):     # no file, or it is not what it should be
        return None
    try:
        with transaction.atomic():
            ArtifactLogErrorsModel.objects.update_or_create(
                artifact=artifact, defaults={'uploaded_dt': artifact.uploaded_dt, 'times': times.tobytes()})
    except IntegrityError:          # the artifact has been deleted
        pass
    return times


def pt_parse_server_log(artifact):
    """Called after an upload, so that the pages do not wait for it"""
    if ArtifactMetaModel.objects.filter(LOGS, id=artifact.id).exists():
        _artifact_error_times(artifact)


class PTServerLogErrors:
    """Counts the errors of many jobs with one query"""
    def __init__(self, jobs):
        self.times = defaultdict(list)
        if not ArtifactMetaModel.pt_artifacts_enabled():
            return
        uuids = [job.uuid for job in jobs[:MAX_JOBS]]
        links = ArtifactLinkModel.objects.filter(
            linked_uuid__in=uuids, deleted=False, artifact__in=ArtifactMetaModel.objects.filter(LOGS, deleted=False)) \
            .select_related('artifact__log_errors').order_by('id')
        logs = defaultdict(list)
        for link in links:
            logs[link.linked_uuid].append(link.artifact)
        for uuid, artifacts in logs.items():
            for artifact in artifacts[:MAX_LOGS]:
                times = _artifact_error_times(artifact)
                if times is not None:
                    self.times[uuid].append(times)

    def count(self, job, begin, end):
        """None if the job has no log"""
        logs = self.times.get(job.uuid)
        if not logs or not begin or not end:
            return None
        return sum(bisect_right(times, _ms(end)) - bisect_left(times, _ms(begin)) for times in logs)


def pt_add_log_errors(jobs, rows):
    """Adds 'log_errors' to the serialized jobs"""
    errors = PTServerLogErrors([job for job in jobs if job.begin and job.end])  # the others have no count
    for job, row in zip(jobs, rows):
        row['log_errors'] = errors.count(job, job.begin, job.end)
    return rows
