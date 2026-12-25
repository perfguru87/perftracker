import json
import math
import re
import uuid
from datetime import timedelta

from django.core.exceptions import SuspiciousOperation
from django.db import connection, models, transaction
from django.utils import timezone
from django.utils.functional import cached_property
from rest_framework import serializers

from perftracker.helpers import PTDurationField, PTJson, pt_storable
from perftracker.models.artifact import ArtifactLinkModel, ArtifactMetaSerializer, ArtifactMetaModel
from perftracker.models.dashboard import pt_parse_dashboards
from perftracker.models.env_node import EnvNodeModel, EnvNodeUploadSerializer, EnvNodeSimpleSerializer, \
    EnvNodeNestedSerializer
from perftracker.models.project import ProjectModel, ProjectSerializer
from perftracker.models.test_group import TestGroupModel


# A running client reports every 5 seconds. A job without reports for this time is stale: killed, frozen or disconnected
JOB_STALE_SEC = 15

# What a client reports
JOB_RUNNING = 'RUNNING'
JOB_COMPLETED = 'COMPLETED'  # the suite has done its work, some of the tests can be failed
JOB_ABORTED = 'ABORTED'      # the suite has crashed
JOB_CANCELLED = 'CANCELLED'  # the suite has been stopped: Ctrl+C, SIGTERM, ...
JOB_REPORTED_STATUSES = (JOB_RUNNING, JOB_COMPLETED, JOB_ABORTED, JOB_CANCELLED)

# What the server derives and never stores
JOB_STALE = 'STALE'          # must be running, but does not report

# The fields of the test that is running now, and their longest values
CURRENT_TEST_FIELDS = (('tag', 512), ('group', 128), ('category', 128), ('cmdline', 4096), ('description', 4096))

# The charts of the load of the environment that a suite can select for the page of its job, see JobModel.env_charts
ENV_CHARTS = ('cpu', 'ram', 'disk', 'net', 'api')

# Only heartbeats write these fields, see JobModel.save()
JOB_STATUS_FIELDS = ('status', 'status_msg', 'heartbeat', 'heartbeat_session', 'progress_done', 'progress_total', 'eta',
                     'current_test')


def pt_lock_job_uuid(job_uuid, wait=True):
    """
    Lets only one transaction at a time create the job with this uuid. The lock is released in the end of the
    transaction. Returns False if wait is False, and another transaction has the lock
    """
    if connection.vendor == 'sqlite':
        # Locks the whole database. Without it a transaction that begins with a read fails if another one has written
        with connection.cursor() as cursor:
            cursor.execute("UPDATE %s SET deleted = deleted WHERE 1 = 0" % JobModel._meta.db_table)
        return True
    if connection.vendor != 'postgresql':
        return True
    key = uuid.UUID(str(job_uuid)).int % 2 ** 63
    with connection.cursor() as cursor:
        if wait:
            cursor.execute("SELECT pg_advisory_xact_lock(%s)", [key])
            return True
        cursor.execute("SELECT pg_try_advisory_xact_lock(%s)", [key])
        return cursor.fetchone()[0]


class JobModel(models.Model):
    title           = models.CharField(max_length=512, help_text="Job title")
    cmdline         = models.CharField(max_length=1024, help_text="Job cmdline", null=True, blank=True)

    uuid            = models.UUIDField(default=uuid.uuid1, editable=False, help_text="job uuid", db_index=True)

    suite_name      = models.CharField(max_length=128, help_text="Test suite name", blank=True)
    suite_ver       = models.CharField(max_length=128, help_text="Test suite version")
    author          = models.CharField(max_length=128, help_text="Job author: user@mycompany.localdomain", null=True, blank=True)
    product_name    = models.CharField(max_length=128, help_text="Tested product name", null=True, blank=True)
    product_ver     = models.CharField(max_length=128, help_text="Tested product version", null=True, blank=True)

    begin           = models.DateTimeField(help_text="Job begin datetime", null=True, blank=True)
    end             = models.DateTimeField(help_text="Job end datetime", null=True, blank=True)
    duration        = models.DurationField(help_text="total execution time (sec)")
    upload          = models.DateTimeField(help_text="Job upload datetime", default=timezone.now)

    links           = models.CharField(max_length=1024, help_text="{'link name': 'link url', 'link2': 'url2'}", null=True, blank=True)

    tests_total     = models.IntegerField(help_text="Total number of tests in the job", null=False)
    tests_completed = models.IntegerField(help_text="Number of tests completed", null=False)
    tests_failed    = models.IntegerField(default=0, help_text="Number of failed tests", null=False)
    tests_errors    = models.IntegerField(default=0, help_text="Number of tests with errors (includes failed)", null=False)
    tests_warnings  = models.IntegerField(default=0, help_text="Number of tests with warnings", null=False)

    testcases_total = models.IntegerField(help_text="Total number of test cases in the job", null=False)
    testcases_errors= models.IntegerField(help_text="Number of test cases with test errors/failures", null=False)

    project         = models.ForeignKey(ProjectModel, help_text="Job project", on_delete=models.CASCADE)

    regression_original = models.ForeignKey('perftracker.RegressionModel', help_text="Original regression of this job",
                                            related_name="regr_original", null=True, blank=True, on_delete=models.SET_NULL)
    regression_linked   = models.ForeignKey('perftracker.RegressionModel', help_text="Regression this job linked to",
                                            related_name="regr_linked", null=True, blank=True, on_delete=models.SET_NULL)

    deleted         = models.BooleanField(help_text="True means the Job was deleted", db_index=True, default=False)

    status          = models.CharField(max_length=16, help_text="Last reported status: %s, or empty if the client doesn't report" %
                                       ", ".join(JOB_REPORTED_STATUSES), blank=True, default='', editable=False)
    status_msg      = models.CharField(max_length=256, help_text="Why the job was aborted or cancelled", blank=True,
                                       default='', editable=False)
    heartbeat       = models.DateTimeField(help_text="Time of the last report, by the server clock", null=True, blank=True,
                                           editable=False)
    heartbeat_session = models.UUIDField(help_text="The run of the client that has sent the last report", null=True,
                                         blank=True, editable=False)
    progress_done   = models.FloatField(help_text="Completed amount of work", null=True, blank=True, editable=False)
    progress_total  = models.FloatField(help_text="Total amount of work", null=True, blank=True, editable=False)
    eta             = models.FloatField(help_text="Remaining time (sec), estimated by the client", null=True, blank=True,
                                        editable=False)
    current_test    = models.JSONField(help_text="The test that the client runs now", null=True, blank=True, editable=False)

    env_charts      = models.JSONField(help_text="The charts of the load of the environment on the page of the job, in "
                                       "this order: %s. Empty: cpu, ram, disk, net" % ', '.join(ENV_CHARTS),
                                       null=True, blank=True, editable=False)
    dashboards      = models.JSONField(help_text="The uids of the dashboards of Grafana with the metrics of the job, "
                                       "see DashboardModel", null=True, blank=True, editable=False)
    planned_tests   = models.JSONField(help_text="What the job is going to test, for the X axis of its charts while it is running: "
                                       "[{'tag': 'Reads', 'group': 'Disk', 'categories': ['1 thread', '2 threads']}]",
                                       blank=True, default=list, editable=False)

    def __str__(self):
        s = "#%d, %s" % (self.id, self.title)
        if self.product_name or self.product_ver:
            s += " [" + self.product_name + " " + self.product_ver + "]"
        return s

    def pt_patch(self, json_data):
        """Changes only the given fields: title, product_name, product_ver, suite_ver, links, deleted. The results are not touched"""
        fields = []
        for name in ('title', 'product_name', 'product_ver', 'suite_ver'):
            if name not in json_data:
                continue
            value, max_length = json_data[name], self._meta.get_field(name).max_length
            if not isinstance(value, str) or '\0' in value or len(value.strip()) > max_length:
                raise SuspiciousOperation("'%s' must be a string, up to %d characters" % (name, max_length))
            setattr(self, name, value.strip())
            fields.append(name)
        if not self.title:
            raise SuspiciousOperation("'title' must not be empty")

        if 'links' in json_data:
            links = json_data['links']
            if not isinstance(links, dict) or not all(isinstance(url, str) for url in links.values()):
                raise SuspiciousOperation("'links' must be an object: {'link name': 'link url'}")
            try:
                known = json.loads(self.links or '{}')
            except ValueError:
                known = {}
            for name, url in links.items():
                # A suite can upload anything, it must not prevent the user from editing the rest
                if not name.strip() or not (re.match(r'https?://\S+$', url, re.IGNORECASE) or
                                            (isinstance(known, dict) and known.get(name) == url)):
                    raise SuspiciousOperation("A link must have a name and an address that begins with http:// or https://")
            value, max_length = json.dumps(links), self._meta.get_field('links').max_length
            if len(value) > max_length or '\\u0000' in value:
                raise SuspiciousOperation("'links' are too long, the limit is %d characters in total" % max_length)
            self.links = value
            fields.append('links')

        if 'deleted' in json_data:
            if not isinstance(json_data['deleted'], bool):
                raise SuspiciousOperation("'deleted' must be true or false")
            self.deleted = json_data['deleted']
            fields.append('deleted')
        if not fields:
            raise SuspiciousOperation("nothing to change")
        self.save(update_fields=fields)

    def pt_update(self, json_data):
        from perftracker.models.test import TestModel

        j = PTJson(json_data, obj_name="job json", exception_type=SuspiciousOperation)

        project_name = j.get_str('project_name', require=True)
        self.uuid = j.get_uuid('uuid', defval=uuid.uuid1())

        self.title = j.get_str('job_title')
        if not self.title:
            self.title = j.get_str('title', require=True)
        self.cmdline = j.get_str('cmdline')
        self.project = ProjectModel.pt_get_by_name(j.get_str('project_name'))

        # append = False if self.deleted else j.get_bool('append')
        append = j.get_bool('append')
        is_edited = j.get_bool('is_edited')

        now = timezone.now()

        if 'planned_tests' in json_data or not append:
            self.planned_tests = self._pt_parse_planned_tests(json_data.get('planned_tests'))
        if 'env_charts' in json_data or not (append or is_edited):
            self.env_charts = self._pt_parse_env_charts(json_data.get('env_charts'))
        if 'dashboards' in json_data or not (append or is_edited):
            self.dashboards = pt_parse_dashboards(json_data.get('dashboards'))

        env_nodes_json = j.get_objects('env_nodes')
        tests_json = j.get_objects('tests')

        key2test = {}
        tests_to_delete = {}
        tests_to_commit = {}
        test_seq_num = 0

        TestGroupModel.pt_create_missing(PTJson(t).get_str('group') for t in tests_json if t)

        # process existing tests
        if self.id:
            for t in TestModel.objects.filter(job=self):
                test_seq_num = max(t.seq_num, test_seq_num)
                u = str(t.uuid)
                if append:
                    t.pt_validate_uniqueness(key2test)
                    tests_to_commit[u] = t
                else:
                    tests_to_delete[u] = t

        for t in tests_json:
            if not len(t.keys()):
                continue
            u = TestModel.pt_get_uuid(t)
            if u in tests_to_delete:
                tests_to_commit[u] = tests_to_delete[u]
                del tests_to_delete[u]
            elif u not in tests_to_commit:
                if TestModel.objects.filter(uuid=u).exists():
                    raise SuspiciousOperation("test %s belongs to another job" % u)
                test_seq_num += 1
                tests_to_commit[u] = TestModel(uuid=u, seq_num=test_seq_num)
            tests_to_commit[u].pt_update(t)
            tests_to_commit[u].pt_validate_uniqueness(key2test)

        self.suite_name = j.get_str('suite_name')
        self.suite_ver  = j.get_str('suite_ver')
        if 'author' in json_data or not is_edited:  # the edit dialog does not know the author
            self.author = j.get_str('author')
        self.product_name = j.get_str('product_name')
        self.product_ver  = j.get_str('product_ver')

        links = json_data.get('links', None)
        if links == None or links == "":
            self.links = json.dumps({})
        elif isinstance(links, dict):
            self.links = json.dumps(links)
        elif not isinstance(links, str):
            raise SuspiciousOperation("job json: 'links' must be an object: {'link name': 'link url'}")
        elif not links.startswith("{"):
            self.links = json.dumps({links: links})
        else:
            self.links = json.dumps(j.get_dict('links'))

        self.upload = now

        begin = j.get_datetime_tz('begin', now)
        end = j.get_datetime_tz('end', now)
        if begin is None or end is None:
            raise SuspiciousOperation("job json: 'begin' and 'end' must be datetimes like 2024-04-30T10:00:00+00:00")

        for name, count in self._pt_count_tests([]).items():
            setattr(self, name, count)

        if not append or is_edited:  # new results of a running job do not restore it
            self.deleted = False

        if not append or is_edited or not self.duration or not self.begin:
            self.duration = end - begin
            self.begin = begin
            self.end = end
        else:
            # job is being appended, do correct duration math
            if self.end < begin:  # 1st upload
                self.duration += end - begin
            else:  # subsequent upload
                self.duration += end - self.end
            self.end = end



        if self._state.adding:
            self.save()  # the tests need its id
        # An existing job is saved only in the end: its locked row would block the heartbeats until then

        # process env_nodes, try not to delete and re-create all the nodes each time because normally this is static information
        env_nodes_to_update = EnvNodeModel.pt_find_env_nodes_for_update(self, env_nodes_json)
        if env_nodes_to_update:
            EnvNodeModel.objects.filter(job=self).delete()
            for env_node_json in env_nodes_to_update:
                serializer = EnvNodeUploadSerializer(job=self, data=env_node_json)
                if serializer.is_valid():
                    serializer.save()
                else:
                    raise SuspiciousOperation(str(serializer.errors) + ", original json: " + str(env_node_json))

        for t in tests_to_commit.values():
            t.job = self
            t.pt_save()

        for name, count in self._pt_count_tests(tests_to_commit.values()).items():
            setattr(self, name, count)

        if tests_to_delete:
            TestModel.pt_delete_tests(tests_to_delete.keys())

        old_regression = self.regression_original
        # Without a tag, new results and an edited title do not move the job to another regression
        keep_regression = (append or is_edited) and old_regression and old_regression.project_id == self.project.id
        if 'regression_tag' in json_data or not keep_regression:
            default_tag = old_regression.tag if (append or is_edited) and old_regression else ''
            regression_tag = json_data.get('regression_tag', default_tag)
            if regression_tag is not None:
                from perftracker.models.regression import RegressionModel
                r = RegressionModel.pt_on_job_save(self, regression_tag)
                self.regression_original = r
                self.regression_linked   = r

        self.save()
        if old_regression and old_regression != self.regression_original:
            old_regression.pt_set_first_last_job()

    @staticmethod
    def _pt_parse_env_charts(charts):
        """['CPU', 'ram', 'api'] -> ['cpu', 'ram', 'api'], None if the suite has not selected the charts"""
        if not charts:
            return None
        if not isinstance(charts, list) or not all(isinstance(c, str) for c in charts):
            raise SuspiciousOperation("job json: 'env_charts' must be a list like ['cpu', 'ram', 'disk', 'api']")
        charts = list(dict.fromkeys(c.strip().lower() for c in charts))
        unknown = [c for c in charts if c not in ENV_CHARTS]
        if unknown:
            raise SuspiciousOperation("job json: unknown 'env_charts': %s. The server has: %s" %
                                      (', '.join(unknown), ', '.join(ENV_CHARTS)))
        return charts

    @staticmethod
    def _pt_parse_planned_tests(planned):
        def _is_valid(p):
            return isinstance(p, dict) and p.get('tag') and isinstance(p['tag'], str) \
                and isinstance(p.get('group') or '', str) and isinstance(p.get('categories'), list) \
                and all(isinstance(c, str) for c in p['categories'])

        planned = planned or []
        if not isinstance(planned, list) or not all(_is_valid(p) for p in planned):
            raise SuspiciousOperation("job json: 'planned_tests' must be a list like "
                                      "[{'tag': '...', 'group': '...', 'categories': ['...', ...]}, ...]")
        return [{'tag': p['tag'], 'group': p.get('group') or '', 'categories': p['categories']} for p in planned]

    def pt_get_planned_categories(self, group, tag, tested):
        """
        Returns the categories of all the tests that a chart of this job is going to have, [] if they are unknown.

        If the client has not sent the plan, it is the same as in the last completed run of the same command
        tested - the categories that the chart already has. If the previous run had no such ones, it was a different run
        """
        if self.pt_get_status()['name'] not in (JOB_RUNNING, JOB_STALE):
            return []  # it will not run the rest of its plan
        for p in self.planned_tests:
            if (p['group'], p['tag']) == (group, tag):
                return p['categories']
        categories = self._pt_previous_categories.get((group, tag), [])
        return categories if set(tested) <= set(categories) else []

    @cached_property
    def _pt_previous_categories(self):
        from perftracker.models.test import TestModel

        if not self.cmdline:
            return {}
        previous = JobModel.objects.filter(
            project=self.project_id, suite_name=self.suite_name, cmdline=self.cmdline, deleted=False,
            status__in=('', JOB_COMPLETED), tests_total__gt=0).exclude(id=self.id).order_by('-id').first()
        categories = {}
        if previous:
            for group, tag, category in TestModel.objects.filter(job=previous).exclude(category='').order_by(
                    'seq_num').values_list('group', 'tag', 'category'):
                categories.setdefault((group, tag), []).append(category)
        return categories

    @staticmethod
    def _pt_count_tests(tests):
        """Returns the values of the counters of a job with these tests"""
        counters = dict.fromkeys(('tests_total', 'tests_completed', 'tests_failed', 'tests_errors', 'tests_warnings'), 0)

        testcases = {}
        #  Test Case (aka Section in comparison) is defined by 2 possible scenarios:
        #    - tests with the same tag and different categories
        #    - tests with no categories, and same group

        for t in tests:
            test_ok = not t.pt_status_is_failed() and not t.errors
            counters['tests_total'] += 1
            counters['tests_completed'] += int(t.pt_status_is_completed())
            counters['tests_failed'] += int(t.pt_status_is_failed())
            counters['tests_errors'] += int(not test_ok)
            counters['tests_warnings'] += int(bool(t.warnings))
            testcase = t.tag if t.category else t.group
            testcases[testcase] = testcases.get(testcase, True) and test_ok

        counters['testcases_total'] = len(testcases)
        counters['testcases_errors'] = len([1 for ok in testcases.values() if not ok])
        return counters

    @staticmethod
    def pt_patch_tests(project_id, job_uuid, json_data):
        """
        Adds new tests to the job, and updates the ones that it has, by their uuids. All other tests stay.

        A running client sends its results so, before the upload of the whole job. Only that upload sets everything
        else: the attributes, the end and the regression of the job. Returns the job id, or None if there is no such job
        """
        from perftracker.models.test import TestModel

        tests_json = json_data.get('tests')
        if not isinstance(tests_json, list) or not all(isinstance(t, dict) and t.get('uuid') for t in tests_json):
            raise SuspiciousOperation("'tests' must be a list of objects with uuids")

        with transaction.atomic():
            pt_lock_job_uuid(job_uuid)
            job = JobModel.objects.filter(uuid=job_uuid, project_id=project_id).first()
            if job is None:
                return None

            TestGroupModel.pt_create_missing(PTJson(t).get_str('group') for t in tests_json)

            # The long fields are not needed for the counters
            tests = {str(t.uuid): t for t in TestModel.objects.filter(job=job).defer(
                'scores', 'deviations', 'links', 'attribs', 'cmdline', 'description')}
            changed = {}
            for t in tests_json:
                u = TestModel.pt_get_uuid(t)
                if u not in tests:
                    if TestModel.objects.filter(uuid=u).exists():
                        raise SuspiciousOperation("test %s belongs to another job" % u)
                    seq_num = max((t.seq_num for t in tests.values()), default=0) + 1
                    tests[u] = TestModel(uuid=u, seq_num=seq_num, job=job)
                tests[u].pt_update(t)
                changed[u] = tests[u]

            key2test = {}
            for t in tests.values():
                t.pt_validate_uniqueness(key2test)
            for t in changed.values():
                t.save()

            now = timezone.now()
            jobs = JobModel.objects.filter(id=job.id)
            # Not save(): it would overwrite the changes that an upload or a user makes now
            jobs.update(upload=now, **JobModel._pt_count_tests(tests.values()))
            jobs.filter(duration=timedelta(0), begin__lte=now).update(end=now)
            return job.id

    @staticmethod
    def _pt_get_current_test(data):
        """The test that the client runs now: only the known fields, or None"""
        if data is None:
            return None
        if not isinstance(data, dict):
            raise SuspiciousOperation("heartbeat json: 'current_test' must be an object")
        ret = {}
        for key, max_length in CURRENT_TEST_FIELDS:
            value = data.get(key)
            ret[key] = pt_storable(str(value))[:max_length] if value is not None else ''
        if not ret['tag']:
            raise SuspiciousOperation("heartbeat json: 'current_test' has no 'tag'")
        begin = PTJson(data, obj_name="current_test json", exception_type=SuspiciousOperation).get_datetime('begin')
        if begin is not None and begin.tzinfo is None:
            raise SuspiciousOperation("'begin' datetime object must include timezone: %s" % str(begin))
        ret['begin'] = (begin or timezone.now()).isoformat()
        return ret

    @staticmethod
    def pt_on_heartbeat(project, job_uuid, json_data):
        """
        Saves the status that a client reports. The first heartbeat creates the job, so it is visible before the upload
        of its first results. Returns the job id, or None if the first upload of this job is in progress
        """
        j = PTJson(json_data, obj_name="heartbeat json", exception_type=SuspiciousOperation)

        def _get_number(key):
            val = j.get_float(key, None)
            if val is not None and not (math.isfinite(val) and val >= 0):
                raise SuspiciousOperation("heartbeat json: '%s' must be a non-negative number, got: %s" % (key, val))
            return val

        def _get_text(key):
            text = pt_storable(j.get_str(key))
            return text[:JobModel._meta.get_field(key).max_length]

        status = j.get_str('status', JOB_RUNNING)
        if status not in JOB_REPORTED_STATUSES:
            raise SuspiciousOperation("invalid 'status' value '%s', must be one of: %s" % (status, str(JOB_REPORTED_STATUSES)))

        now = timezone.now()
        session = j.get_uuid('session', require=True)
        report = {
            'status': status,
            'status_msg': _get_text('status_msg'),
            'heartbeat': now,
            'heartbeat_session': session,
            'progress_done': _get_number('progress_done'),
            'progress_total': _get_number('progress_total'),
            'eta': _get_number('eta'),
            'current_test': JobModel._pt_get_current_test(json_data.get('current_test')) if status == JOB_RUNNING else None,
        }

        job_id = JobModel.objects.filter(uuid=job_uuid).values_list('id', flat=True).first()
        if job_id is None:
            begin = j.get_datetime('begin') or now
            if begin.tzinfo is None:
                raise SuspiciousOperation("'begin' datetime object must include timezone: %s" % str(begin))
            texts = {key: _get_text(key) for key in
                     ('title', 'cmdline', 'suite_name', 'suite_ver', 'product_name', 'product_ver')}
            if not texts['title']:
                raise SuspiciousOperation("heartbeat json: key 'title' is not found")
            with transaction.atomic():
                if not pt_lock_job_uuid(job_uuid, wait=False):
                    return None
                job_id = JobModel.objects.filter(uuid=job_uuid).values_list('id', flat=True).first()
                if job_id is None:
                    return JobModel.objects.create(
                        uuid=job_uuid, project=project, begin=begin, end=max(begin, now), duration=timedelta(0),
                        tests_total=0, tests_completed=0, testcases_total=0, testcases_errors=0, **texts, **report).id

        jobs = JobModel.objects.filter(id=job_id)
        # Requests can come in a wrong order: nothing follows the final report of a run
        if status == JOB_RUNNING:
            updated = jobs.exclude(heartbeat_session=session, status__in=(JOB_COMPLETED, JOB_ABORTED, JOB_CANCELLED)).update(**report)
        else:
            updated = jobs.update(**report)
        if updated:
            # The job is not uploaded yet, so nothing else sets the end
            jobs.filter(duration=timedelta(0), begin__lte=now).update(end=now)
        return job_id

    def pt_get_status(self):
        """The status to show"""
        age = None
        if self.heartbeat:
            age = max(0, int((timezone.now() - self.heartbeat).total_seconds()))

        # A client without heartbeats, e.g. an old one or a manual upload, uploads the results of a job that has ended
        status = self.status or JOB_COMPLETED
        if status == JOB_RUNNING and (age is None or age >= JOB_STALE_SEC):
            status = JOB_STALE

        percent = None
        if self.progress_total and self.progress_done is not None:
            percent = min(100, int(100 * self.progress_done / self.progress_total))

        return {
            'name': status,
            'message': self.status_msg,
            'heartbeat_age': age,
            'percent': percent,
            'done': self.progress_done,
            'total': self.progress_total,
            'eta': self.eta if status == JOB_RUNNING else None,
            'current_test': self.current_test if status == JOB_RUNNING else None,
        }

    def pt_gen_filename(self):
        name = self.title
        if self.id:
            name = "job-%d-%s" % (self.id, name)
        return re.sub(r'[^a-zA-Z0-9_-]', '_', name)

    @staticmethod
    def pt_change_regression_link(job_id, new_link_status):
        job = JobModel.objects.get(pk=job_id)

        curr_link_status = job.regression_linked is not None
        if curr_link_status == new_link_status:
            raise KeyError

        job.regression_linked = None if job.regression_linked is not None else job.regression_original
        job.save()

    def save(self, *args, **kwargs):
        # An upload can take longer than the interval of heartbeats, so it must not overwrite them with the old values
        if not self._state.adding and not args and 'update_fields' not in kwargs:
            kwargs['update_fields'] = [f.name for f in self._meta.concrete_fields
                                       if not f.primary_key and f.name not in JOB_STATUS_FIELDS]
        super(JobModel, self).save(*args, **kwargs)

        if self.regression_original is not None:
            self.regression_original.pt_set_first_last_job()

    class Meta:
        verbose_name = "Job"
        verbose_name_plural = "Jobs"


def handle_job_duration(job):
    if not job.duration:
        # It has only heartbeats, and maybe the first results, but it is not uploaded yet
        if job.heartbeat and job.begin and job.end:
            return max(0, int(round((job.end - job.begin).total_seconds())))
        return 0
    dur = int(round(job.duration.total_seconds()))
    if not job.begin or not job.end:
        return dur
    maxdur = int(round((job.end - job.begin).total_seconds()))
    return min(dur, maxdur)


class JobBaseSerializer(serializers.ModelSerializer):
    env_node = serializers.SerializerMethodField()
    is_linked = serializers.SerializerMethodField()
    artifacts = serializers.SerializerMethodField()
    project = serializers.SerializerMethodField()
    duration = serializers.SerializerMethodField()
    status = serializers.SerializerMethodField()

    def get_status(self, job):
        return job.pt_get_status()

    def get_is_linked(self, job):
        return job.regression_linked_id is not None

    def get_project(self, job):
        return ProjectSerializer(job.project).data

    def get_env_node(self, job):
        # this function is required to skip the children because they will be populated by the EnvNodeNestedSerializer.
        # Not filter(): it would ignore the nodes that the lists of jobs load with one query
        objs = [node for node in job.env_nodes.all() if node.parent_id is None]
        if isinstance(self, JobSimpleSerializer):
            return EnvNodeSimpleSerializer(objs, many=True).data
        else:
            return EnvNodeNestedSerializer(objs, many=True).data

    def get_artifacts(self, job):
        objs = ArtifactLinkModel.objects.filter(linked_uuid=job.uuid, deleted=False).all()
        artifacts = []
        for obj in objs:
            try:
                artifacts.append(obj.artifact)
            except ArtifactMetaModel.DoesNotExist:
                continue
        return ArtifactMetaSerializer(artifacts, many=True).data

    def get_duration(self, job):
        return handle_job_duration(job)


class JobSimpleSerializer(JobBaseSerializer):
    class Meta:
        model = JobModel
        fields = ('id', 'status', 'title', 'suite_name', 'suite_ver', 'env_node', 'end', 'duration', 'upload',
                  'tests_total', 'tests_completed', 'tests_failed', 'tests_errors', 'tests_warnings',
                  'project', 'product_name', 'product_ver', 'is_linked', 'testcases_total', 'testcases_errors')


class JobStatusSerializer(JobBaseSerializer):
    """What changes while a job is running"""
    class Meta:
        model = JobModel
        fields = ('id', 'status', 'end', 'duration', 'upload', 'tests_total', 'tests_completed', 'tests_errors',
                  'testcases_total', 'testcases_errors')


class JobNestedSerializer(JobBaseSerializer):
    class Meta:
        model = JobModel
        fields = ('id', 'status', 'title', 'cmdline', 'uuid', 'suite_name', 'suite_ver', 'product_name', 'product_ver',
                  'links', 'env_node', 'env_charts', 'begin', 'end', 'duration', 'upload',
                  'tests_total', 'tests_completed', 'tests_failed', 'tests_errors', 'tests_warnings',
                  'project', 'product_name', 'product_ver', 'artifacts', 'testcases_total', 'testcases_errors')


class JobDetailedSerializer(serializers.ModelSerializer):
    duration = serializers.SerializerMethodField()

    def get_duration(self, job):
        return handle_job_duration(job)

    class Meta:
        model = JobModel
        depth = 1
        fields = [f.name for f in JobModel._meta.get_fields()] + ['tests']
