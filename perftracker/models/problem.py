from urllib.parse import urlsplit

from django.core.exceptions import SuspiciousOperation
from django.db import models, transaction
from django.utils import timezone
from rest_framework import serializers

from perftracker.helpers import pt_storable
from perftracker.models.job import JobModel
from perftracker.models.project import ProjectModel
from perftracker.models.test_group import TEST_GROUP_TAG_LENGTH

PROBLEM_BUG = 'bug'            # must be fixed
PROBLEM_EXPECTED = 'expected'  # a known change, no action is needed
PROBLEM_RERUN = 'rerun'        # the result is not reliable, somebody must run the test again
PROBLEM_KINDS = ((PROBLEM_BUG, 'Bug'), (PROBLEM_EXPECTED, 'Expected'), (PROBLEM_RERUN, 'Rerun'))

PROBLEM_OPEN = 'open'
PROBLEM_CLOSED = 'closed'
PROBLEM_STATUSES = ((PROBLEM_OPEN, 'Open'), (PROBLEM_CLOSED, 'Closed'))

LINKS_MAX = 20
DESCRIPTION_MAX = 65536


class ProblemModel(models.Model):
    """What people have decided about the results of some tests"""
    project     = models.ForeignKey(ProjectModel, help_text="Problem project", on_delete=models.CASCADE)
    kind        = models.CharField(max_length=16, help_text="Type of the problem", choices=PROBLEM_KINDS, default=PROBLEM_BUG)
    status      = models.CharField(max_length=16, help_text="Problem status", choices=PROBLEM_STATUSES, default=PROBLEM_OPEN, db_index=True)
    title       = models.CharField(max_length=512, help_text="Problem title")
    description = models.TextField(help_text="Problem description, markdown", blank=True, default='')
    links       = models.JSONField(help_text="Issues in GitHub, GitLab, Jira, YouTrack: ['https://...', ...]", blank=True, default=list)
    author      = models.CharField(max_length=150, help_text="Who has reported the problem", blank=True, default='')
    created     = models.DateTimeField(help_text="Problem created datetime", default=timezone.now)
    updated     = models.DateTimeField(help_text="Problem updated datetime", auto_now=True)

    @staticmethod
    def _pt_get_choice(json_data, key, choices):
        if json_data[key] not in dict(choices):
            raise SuspiciousOperation("'%s' must be one of: %s" % (key, ", ".join(dict(choices))))
        return json_data[key]

    @staticmethod
    def _pt_get_text(json_data, key, max_length):
        text = json_data[key]
        if not isinstance(text, str) or '\0' in text:
            raise SuspiciousOperation("'%s' must be a string" % key)
        if len(text) > max_length:
            raise SuspiciousOperation("'%s' is longer than %d characters" % (key, max_length))
        return text.strip()

    @staticmethod
    def _pt_get_links(links):
        if not isinstance(links, list) or not all(isinstance(link, str) for link in links):
            raise SuspiciousOperation("'links' must be a list of strings")
        links = [link.strip() for link in links if link.strip()]
        if len(links) > LINKS_MAX:
            raise SuspiciousOperation("a problem can have up to %d links" % LINKS_MAX)
        for link in links:
            if link != pt_storable(link):
                raise SuspiciousOperation("a link has characters that can't be stored")
            try:
                url = urlsplit(link)
                valid = url.scheme in ('http', 'https') and url.netloc
            except ValueError:
                valid = False
            if not valid:
                raise SuspiciousOperation("a link must begin with http:// or https://, got: %s" % link[:200])
        return list(dict.fromkeys(links))

    def _pt_get_tests(self, tests):
        if not isinstance(tests, list) or not all(
                isinstance(t, dict) and type(t.get('job')) is int and isinstance(t.get('tag'), str) and t['tag']
                and isinstance(t.get('group', ''), str) for t in tests):
            raise SuspiciousOperation("'tests' must be a list like [{'job': 1, 'group': '...', 'tag': '...'}, ...]")
        keys = {(t['job'], t.get('group', ''), t['tag']) for t in tests}
        if any('\0' in group + tag for _, group, tag in keys):
            raise SuspiciousOperation("the tag or the group of a test can't have NUL characters")
        if any(len(tag) > 512 or len(group) > TEST_GROUP_TAG_LENGTH for _, group, tag in keys):
            raise SuspiciousOperation("the tag or the group of a test is too long")
        return keys

    def _pt_get_new_tests(self, tests):
        """The jobs can be of any projects, like the jobs of a comparison"""
        keys = self._pt_get_tests(tests)
        ids = {job for job, _, _ in keys}
        if JobModel.objects.filter(id__in=ids).count() != len(ids):
            raise SuspiciousOperation("some of the jobs don't exist")
        return keys

    def pt_update(self, json_data):
        """
        Changes only the given fields. 'tests' replaces the list of the tests, 'add_tests' adds new ones to it,
        so that two users can attach different tests at the same time. 'remove_tests' detaches only the given ones
        """
        if not isinstance(json_data, dict):
            raise SuspiciousOperation("a json object is expected")
        with transaction.atomic():
            if self.pk:  # save() writes all fields, so it must not have old values of the others
                self.refresh_from_db(from_queryset=ProblemModel.objects.select_for_update())
            self._pt_update_fields(json_data)

    def _pt_update_fields(self, json_data):
        if 'kind' in json_data:
            self.kind = self._pt_get_choice(json_data, 'kind', PROBLEM_KINDS)
        if 'status' in json_data:
            self.status = self._pt_get_choice(json_data, 'status', PROBLEM_STATUSES)
        if 'title' in json_data:
            self.title = self._pt_get_text(json_data, 'title', 512)
        if not self.title:
            raise SuspiciousOperation("'title' is empty")
        if 'description' in json_data:
            self.description = self._pt_get_text(json_data, 'description', DESCRIPTION_MAX)
        if 'links' in json_data:
            self.links = self._pt_get_links(json_data['links'])
        replace = self._pt_get_new_tests(json_data['tests']) if 'tests' in json_data else None
        add = self._pt_get_new_tests(json_data['add_tests']) if 'add_tests' in json_data else set()
        remove = self._pt_get_tests(json_data['remove_tests']) if 'remove_tests' in json_data else set()

        self.save()
        if replace is not None:
            for test in self.tests.all():
                key = (test.job_id, test.group, test.tag)
                if key in replace:
                    replace.remove(key)
                else:
                    test.delete()
        for job, group, tag in remove:
            self.tests.filter(job_id=job, group=group, tag=tag).delete()
        for job, group, tag in (replace or set()) | add:
            ProblemTestModel.objects.get_or_create(problem=self, job_id=job, group=group, tag=tag)

    def __str__(self):
        return "#%d, %s" % (self.id or 0, self.title)

    class Meta:
        verbose_name = "Problem"
        verbose_name_plural = "Problems"


class ProblemTestModel(models.Model):
    """A test in a job that has the problem. It has no link to the TestModel: an upload can replace the tests of a job"""
    problem = models.ForeignKey(ProblemModel, related_name='tests', on_delete=models.CASCADE)
    job     = models.ForeignKey(JobModel, related_name='+', on_delete=models.CASCADE)
    group   = models.CharField(max_length=TEST_GROUP_TAG_LENGTH, help_text="Test group tag", blank=True, default='')
    tag     = models.CharField(max_length=512, help_text="Test tag")

    def __str__(self):
        return "#%d %s" % (self.job_id, self.tag)

    class Meta:
        verbose_name = "Test with a problem"
        verbose_name_plural = "Tests with problems"
        constraints = [models.UniqueConstraint(fields=['problem', 'job', 'group', 'tag'], name='unique_problem_test')]


class ProblemSerializer(serializers.ModelSerializer):
    tests = serializers.SerializerMethodField()

    def get_tests(self, problem):
        tests = sorted(problem.tests.all(), key=lambda t: (-t.job_id, t.id))
        return [{'job': t.job_id, 'group': t.group, 'tag': t.tag} for t in tests]

    class Meta:
        model = ProblemModel
        fields = ('id', 'project', 'kind', 'status', 'title', 'description', 'links', 'author', 'created', 'updated', 'tests')
