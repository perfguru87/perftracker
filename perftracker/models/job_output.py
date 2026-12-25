"""
The output of the launcher of a job: what it has printed to its stdout and stderr, in the order of the prints.

A running client sends it in chunks together with its heartbeats, so the page of a job shows it while the job runs.
A chunk is a piece of one stream. The chunks of a job have numbers from 0 without gaps.
"""

from django.core.exceptions import SuspiciousOperation
from django.db import models, transaction
from django.utils import timezone
from django.utils.dateparse import parse_datetime

from perftracker.helpers import pt_storable
from perftracker.models.job import JobModel, pt_lock_job_uuid

STREAMS = ('stdout', 'stderr')
# A launcher in a loop must not fill the database. What comes after the limit is dropped, and the page says so
MAX_JOB_OUTPUT_CHARS = 64 * 1024 * 1024
MAX_CHUNK_CHARS = 1024 * 1024
MAX_CHUNKS_PER_REQUEST = 1000
MAX_CHUNKS_PER_READ = 5000


class JobOutputModel(models.Model):
    job    = models.ForeignKey(JobModel, related_name='output', on_delete=models.CASCADE)
    seq    = models.IntegerField(help_text="Number of the chunk in the job, from 0")
    stream = models.CharField(max_length=6, help_text="stdout or stderr")
    time   = models.DateTimeField(help_text="The launcher printed it at this time")
    text   = models.TextField()
    end    = models.BigIntegerField(help_text="Characters in the output of the job until the end of this chunk")

    class Meta:
        constraints = [models.UniqueConstraint(fields=['job', 'seq'], name='perftracker_job_output_seq')]


def pt_job_output_append(job_uuid, json_data):
    """
    Adds the chunks {"first": 5, "chunks": [{"stream": "stdout", "time": "...", "text": "..."}]} to the output of a job.
    `first` is the number of the first chunk. The chunks that the job already has are skipped, so a client can repeat
    a request that got no answer.

    Returns {"next": the number of the next chunk to send, "full": True if the output has reached its limit}, or None if
    there is no such job
    """
    first, chunks = json_data.get('first'), json_data.get('chunks')
    if not isinstance(first, int) or isinstance(first, bool) or first < 0:
        raise SuspiciousOperation("'first' must be a non-negative number")
    if not isinstance(chunks, list) or len(chunks) > MAX_CHUNKS_PER_REQUEST:
        raise SuspiciousOperation("'chunks' must be a list of up to %d objects" % MAX_CHUNKS_PER_REQUEST)
    now = timezone.now()
    rows = []
    for chunk in chunks:
        if not isinstance(chunk, dict) or chunk.get('stream') not in STREAMS or not isinstance(chunk.get('text'), str):
            raise SuspiciousOperation("a chunk must have 'stream' (%s) and 'text'" % ' or '.join(STREAMS))
        time = parse_datetime(chunk['time']) if isinstance(chunk.get('time'), str) else None
        if time is None or time.tzinfo is None:
            time = now
        rows.append((chunk['stream'], time, pt_storable(chunk['text'])[:MAX_CHUNK_CHARS]))

    with transaction.atomic():
        # Two requests of one job must not add the same numbers
        pt_lock_job_uuid(job_uuid)
        job_id = JobModel.objects.filter(uuid=job_uuid).values_list('id', flat=True).first()
        if job_id is None:
            return None
        last = JobOutputModel.objects.filter(job_id=job_id).order_by('-seq').values_list('seq', 'end').first()
        seq, end = (last[0] + 1, last[1]) if last else (0, 0)
        if first > seq:
            # The server has lost a part, e.g. the job was deleted and created again. The client goes on from here
            seq = first
        new = []
        for stream, time, text in rows[max(0, seq - first):]:
            if end >= MAX_JOB_OUTPUT_CHARS:
                break
            end += len(text)
            new.append(JobOutputModel(job_id=job_id, seq=seq, stream=stream, time=time, text=text, end=end))
            seq += 1
        JobOutputModel.objects.bulk_create(new)
    # The client must not send the dropped chunks again and again
    return {'next': max(seq, first + len(rows)), 'full': end >= MAX_JOB_OUTPUT_CHARS}


def pt_job_output_read(job, after=-1, tail=0, limit=MAX_CHUNKS_PER_READ):
    """
    The chunks of a job with the numbers above `after`, or its last `tail` chunks.

    Returns {"chunks": [[seq, stream, time, text]], "next": pass it as `after` to get what comes later,
             "more": True if this answer does not reach the end, "skipped": True if the answer starts after a gap,
             "size": characters in the whole output, "full": True if the output has reached its limit}
    """
    limit = max(1, min(int(limit), MAX_CHUNKS_PER_READ))
    rows = JobOutputModel.objects.filter(job=job)
    last = rows.order_by('-seq').values_list('seq', 'end').first()
    if not last:
        return {'chunks': [], 'next': -1, 'more': False, 'skipped': False, 'size': 0, 'full': False}
    skipped = False
    if tail > 0:
        after = max(after, last[0] - min(int(tail), limit))
        skipped = after >= 0
    found = list(rows.filter(seq__gt=after).order_by('seq').values_list('seq', 'stream', 'time', 'text')[:limit])
    return {'chunks': [[seq, stream, time.isoformat(), text] for seq, stream, time, text in found],
            'next': found[-1][0] if found else max(after, -1), 'more': bool(found) and found[-1][0] < last[0],
            'skipped': skipped, 'size': last[1], 'full': last[1] >= MAX_JOB_OUTPUT_CHARS}


def pt_job_output_text(job, stream=None):
    """The whole output as pieces of text, for a download. `stream` is stdout or stderr, None for both"""
    rows = JobOutputModel.objects.filter(job=job)
    if stream:
        rows = rows.filter(stream=stream)
    return rows.order_by('seq').values_list('text', flat=True).iterator(chunk_size=500)
