import re

from django.core.exceptions import SuspiciousOperation
from django.db import models
from django.utils import timezone

UID_RE = re.compile(r'[A-Za-z0-9_-]{1,40}')


def pt_parse_dashboards(uids):
    """`dashboards` of a job: ['my-product'], None if it has none. A dashboard can be uploaded later than its job"""
    if not uids:
        return None
    if not isinstance(uids, list) or len(uids) > 20 or not all(isinstance(u, str) and UID_RE.fullmatch(u) for u in uids):
        raise SuspiciousOperation("job json: 'dashboards' must be a list of up to 20 uids of dashboards: ['my-product']")
    return list(dict.fromkeys(uids))


class DashboardModel(models.Model):
    """A dashboard of Grafana that a test suite has uploaded, see perftracker/dashboards.py"""
    uid     = models.CharField(max_length=40, unique=True, editable=False, help_text="The uid in Grafana: /d/<uid>")
    title   = models.CharField(max_length=200, editable=False, help_text="The title, it is also the name of the links")
    content = models.TextField(editable=False, help_text="The JSON of the dashboard")
    hash    = models.CharField(max_length=64, editable=False, help_text="SHA-256 of the content")
    pushed  = models.CharField(max_length=64, blank=True, default='', editable=False,
                               help_text="The hash of the version that Grafana has, empty if it has none")
    error   = models.CharField(max_length=512, blank=True, default='', editable=False,
                               help_text="Why Grafana does not have the last version")
    updated = models.DateTimeField(default=timezone.now, editable=False, help_text="When the last version was uploaded")

    class Meta:
        verbose_name = "Dashboard"
        verbose_name_plural = "Dashboards"

    def __str__(self):
        return "%s (%s)" % (self.title, self.uid)
