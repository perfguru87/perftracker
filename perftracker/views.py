# -*- coding: utf-8 -*-
from __future__ import unicode_literals

import base64
import http.client
import json
import logging
import re

from django.contrib import messages
from django.contrib.auth import authenticate, login, logout
from django.core.exceptions import SuspiciousOperation, ValidationError
from django.db import DataError, transaction
from django.db.models import Count
from django.db.models import Case, OuterRef, Prefetch, Q, Subquery, Value, When
from django.http import HttpResponse, HttpResponseRedirect, HttpResponseBadRequest, HttpResponseNotFound, StreamingHttpResponse
from django.http import JsonResponse, Http404
from django.shortcuts import get_object_or_404
from django.template import RequestContext
from django.template.response import TemplateResponse
from django.views.decorators.csrf import csrf_exempt
from django_datatables_view.base_datatable_view import BaseDatatableView

from perftracker import __pt_version__, dashboards, grafana, usage
from perftracker.excel import XLSX_TYPE, pt_job_xlsx, pt_jobs_xlsx
from perftracker.forms import PTCmpDialogForm, PTHwFarmNodeLockForm, PTJobUploadForm
from perftracker.helpers import pt_dur2str, pt_is_valid_uuid
from perftracker.home import PTHomeView
from perftracker.models.artifact import ArtifactLinkModel, ArtifactMetaModel, ArtifactMetaSerializer
from perftracker.models.comparison import ComparisonModel, ComparisonSimpleSerializer, ComparisonNestedSerializer, \
    PTComparisonServSideView
from perftracker.models.comparison import PTCmpTableType, PTCmpChartType
from perftracker.models.dashboard import DashboardModel
from perftracker.models.hw_farm_node import HwFarmNodeModel, HwFarmNodeSimpleSerializer, HwFarmNodeNestedSerializer
from perftracker.models.env_node import EnvNodeModel
from perftracker.models.hw_farm_node_lock import HwFarmNodeLockModel, HwFarmNodeLockTypeModel
from perftracker.models.hw_farm_node_lock import HwFarmNodeLockSimpleSerializer, HwFarmNodeLockNestedSerializer, \
    HwFarmNodesLocksTimeline, pt_locks_timeline
from perftracker.models.job import JobModel, JobSimpleSerializer, JobNestedSerializer, JobDetailedSerializer, \
    JobStatusSerializer, JOB_COMPLETED, pt_lock_job_uuid
from perftracker.models.job_output import STREAMS, pt_job_output_append, pt_job_output_read, pt_job_output_text
from perftracker.models.problem import ProblemModel, ProblemSerializer, PROBLEM_KINDS, PROBLEM_STATUSES
from perftracker.models.project import ProjectModel
from perftracker.models.regression import RegressionModel, RegressionSimpleSerializer, RegressionNestedSerializer, \
    PTRegressionServSideView
from perftracker.models.test import TestModel, TestSimpleSerializer, TestDetailedSerializer
from perftracker.models.test_group import TestGroupModel, TestGroupSerializer
from perftracker.models.train_data import TrainDataModel, CHART_FUNCTION_TYPE, \
    CHART_OUTLIERS, CHART_DEVIATION, CHART_ANOMALY, CHART_IS_OK
from perftracker.rest import pt_rest_ok, pt_rest_err, pt_rest_not_found, pt_rest_method_not_allowed, pt_rest_bad_req, \
    pt_rest_login_required
from perftracker.results import pt_get_jobs, pt_history, pt_results, pt_test_log
from perftracker.server_log import pt_add_log_errors, pt_parse_server_log
from perftracker.skin import SKINS, SKIN_NEW, pt_get_skin, pt_save_skin
from perftracker_django.settings import DEV_MODE

logger = logging.getLogger(__name__)

API_VER = '1.0'


def pt_handle_500(request):
    context = RequestContext(request)
    return HttpResponseBadRequest(context)


def pt_redirect(request):
    redirect = request.session.pop('redirect', None)
    if redirect:
        return HttpResponseRedirect(redirect)
    return HttpResponse()


@csrf_exempt
def pt_auth(request, api_ver):
    if request.method == 'GET':
        data = {"is_authenticated": request.user.is_authenticated,
                "username": str(request.user)}
        return JsonResponse(data, safe=False)

    elif request.method == 'POST':
        try:
            data = json.loads(request.body.decode("utf-8"))
            action = data['action']
            if action == 'login':
                username = base64.b64decode(data['encoded_email']).decode("utf-8")
                password = base64.b64decode(data['encoded_password']).decode("utf-8")
        except (ValueError, KeyError, TypeError):
            return HttpResponseBadRequest("Wrong json")

        user_is_authenticated = False

        if action == 'login':
            user = authenticate(request, username=username, password=password)
            if user is not None:
                login(request, user)
                user_is_authenticated = True
            else:
                return HttpResponse('Authentication failed', status=401)

        elif action == 'logout':
            logout(request)

        data = {"is_authenticated": user_is_authenticated,
                "username": str(request.user)}
        return JsonResponse(data, safe=False)

    return HttpResponse('Not implemented', status=501)


# HTML views ###

def pt_base_html(request, project_id, template, params=None, obj=None, skin=None):
    if request.method == 'POST':
        raise Http404

    params = params if params else {}

    dentries = request.path.split("/")
    verb = dentries[2] if len(dentries) > 3 else "home"

    skin = skin or pt_get_skin(request)
    # The names are the same as in urls.py, the menu highlights the current one
    screens = [('Home', '/%d/home/' % project_id),
               ('Jobs', '/%d/job/' % project_id),
               ('Comparisons', '/%d/comparison/' % project_id),
               ('Regressions', '/%d/regression/' % project_id),
               ('Test Infrastructure', '/%d/hw_farm/' % project_id)]
    if skin == SKIN_NEW:
        screens.insert(4, ('Problems', '/%d/problem/' % project_id))

    default_params = {'projects': ProjectModel().pt_get_all(),
                      'request': request,
                      'verb': verb,
                      'obj': obj,
                      'pt_version': __pt_version__,
                      'project': ProjectModel.pt_get_by_id(project_id),
                      'api_ver': API_VER,
                      'skin': skin,
                      'skins': SKINS,
                      'screens': screens}
    params.update(default_params)
    return pt_save_skin(request, TemplateResponse(request, template, params))


def _pt_xlsx_response(name, data):
    resp = HttpResponse(data, content_type=XLSX_TYPE)
    resp['Content-Disposition'] = 'attachment; filename=%s.xlsx' % re.sub(r'[^a-zA-Z0-9_-]', '_', name)
    return resp


def _pt_get_threshold(request):
    return min(max((_pt_get_ids(request, 'threshold', 1) or [5])[0], 0), 1000)


def pt_new_skin_html(request, project_id, page, obj=None):
    """A page of the new skin. It loads the data itself, see static/js/pt_new.js"""
    if ProjectModel.pt_get_by_id(project_id) is None:
        raise Http404
    boot = {'page': page, 'project': int(project_id), 'api': '/api/v%s/%d' % (API_VER, project_id),
            'user': request.user.is_authenticated, 'id': obj.id if obj else 0,
            'title': getattr(obj, 'title', '') or getattr(obj, 'name', ''), 'deleted': getattr(obj, 'deleted', False)}
    return pt_base_html(request, project_id, 'new_skin.html', params={'boot': boot}, obj=obj, skin=SKIN_NEW)


def pt_home_html(request, project_id):
    problems = ProblemModel.objects.filter(status='open').order_by('-id')
    if project_id:
        problems = problems.filter(project_id=project_id)
    return pt_base_html(request, project_id, 'home.html', params={'home': PTHomeView(project_id), 'problems': problems[:8]})


def pt_problem_all_html(request, project_id):
    return pt_new_skin_html(request, project_id, 'problems')


def pt_comparison_all_html(request, project_id):
    if pt_get_skin(request) == SKIN_NEW:
        return pt_new_skin_html(request, project_id, 'comparisons')
    return pt_base_html(request, project_id, 'comparison_all.html')


def pt_comparison_tables_info_json(request, api_ver, project_id, cmp_id, group_id=None, section_id=None):
    try:
        obj = ComparisonModel.objects.get(pk=cmp_id)
    except ComparisonModel.DoesNotExist:
        raise Http404

    section_ids = [] if section_id is None else [int(section_id)]
    obj.tables_type = PTCmpTableType.SHOW   # override optional table hiding
    return _pt_tables_info_json(PTComparisonServSideView(obj, section_ids), section_ids)


def pt_job_tables_info_json(request, api_ver, project_id, job_id, group_id=None, section_id=None):
    try:
        job = JobModel.objects.get(pk=job_id)
    except JobModel.DoesNotExist:
        raise Http404

    section_ids = [] if section_id is None else [int(section_id)]
    cmp_view = PTComparisonServSideView.pt_from_job(job, section_ids, tables_type=PTCmpTableType.SHOW)
    return _pt_tables_info_json(cmp_view, section_ids)


def _pt_tables_info_json(cmp_view, section_ids):
    ret = {}
    for group in cmp_view.groups.values():
        for section in group.sections.values():
            if not section_ids or section.id in section_ids:
                d = {
                    'table_data': section.table_data,
                    'table_type': section.table_type,
                    'pageable': int(section.pageable),
                    'add_title': int(section.same_tag),
                }
                if section.same_tag:
                    d['title'] = list(section.tests_tags)[0]
                ret[str(section.id)] = d

    return JsonResponse(ret, safe=False)


@csrf_exempt
def pt_comparison_section_properties(request, api_ver, project_id, cmp_id, group_id, section_id):
    if request.method in ('PUT',) and not request.user.is_authenticated:
        return pt_rest_login_required()

    try:
        job_id = ComparisonModel.objects.get(pk=cmp_id).pt_get_jobs()[0].id
    except (ComparisonModel.DoesNotExist, IndexError):  # all jobs of a comparison can be gone
        return HttpResponseBadRequest()

    if request.method == 'GET':
        try:
            records = TrainDataModel.objects.filter(job_id=job_id)
        except TrainDataModel.DoesNotExist:
            records = None

        data = {}
        if records is not None:
            for record in records:
                data[str(record.section_id)] = {
                    'function_type': record.function_type,
                    'outliers': record.outliers,
                    'deviation': record.deviation,
                    'anomaly': record.anomaly,
                    'chart_is_ok': record.chart_is_ok,
                }
        return JsonResponse(data, safe=False)

    elif request.method == 'PUT':
        try:
            data = json.loads(request.body)
        except ValueError:
            return HttpResponseBadRequest("Wrong json")

        data = data.get(str(section_id)) if isinstance(data, dict) else None
        if not isinstance(data, dict):
            return HttpResponseBadRequest("There is no data of the section %s" % section_id)
        TrainDataModel.pt_validate_json(data)
        try:
            formatted_data, fails, less_better = TrainDataModel.pt_format_data(data)
        except (ValueError, TypeError, LookupError):
            return HttpResponseBadRequest("Wrong data of the section %s" % section_id)

        def get_type_or_none(types, json_data, type_name):
            return ComparisonModel._pt_get_type(types, json_data, type_name, not_found_rv=None)

        record = TrainDataModel(
            data=formatted_data,
            section_id=section_id,
            job_id=job_id,
            fails=fails,
            less_better=less_better,
            function_type=get_type_or_none(CHART_FUNCTION_TYPE, data, 'function_type'),
            outliers=get_type_or_none(CHART_OUTLIERS, data, 'outliers'),
            deviation=get_type_or_none(CHART_DEVIATION, data, 'deviation'),
            anomaly=get_type_or_none(CHART_ANOMALY, data, 'anomaly'),
            chart_is_ok=get_type_or_none(CHART_IS_OK, data, 'chart_is_ok'),
        )
        with transaction.atomic():
            TrainDataModel.objects.filter(job_id=job_id, section_id=section_id).delete()
            record.save()
        return JsonResponse({}, safe=False)


@csrf_exempt
def pt_comparison_analyze_json(request, api_ver, project_id, cmp_id):
    from perftracker.series_analysis import pt_comparison_series_analyze
    try:
        data = json.loads(request.body)
    except ValueError:
        return HttpResponseBadRequest("Wrong json")

    if not isinstance(data, dict) or not data or not all(isinstance(serie, list) and serie for serie in data.values()):
        return HttpResponseBadRequest("Series are expected: {'<id>': [[x, y], ...]}")
    try:
        return JsonResponse(pt_comparison_series_analyze(data), safe=False)
    except (ValueError, TypeError, LookupError, RuntimeError) as e:
        # Wrong points, or it is not possible to fit a curve to them, e.g. to a single one
        return HttpResponseBadRequest("can't analyze the series: %s" % e)


def pt_comparison_metrics(request):
    """The latest comparisons, for the filters in Grafana"""
    comparisons = ComparisonModel.objects.filter(deleted=False).prefetch_related("_jobs").order_by("-id")[:500]
    return HttpResponse(grafana.comparisons_metrics(comparisons), content_type="text/plain; version=0.0.4")


def pt_comparison_id_html(request, project_id, cmp_id):
    try:
        obj = ComparisonModel.objects.get(pk=cmp_id)
    except ComparisonModel.DoesNotExist:
        raise Http404

    if request.GET.get('as_xlsx', False):
        # The new skin can show other jobs or another baseline before the user saves them
        jobs = pt_get_jobs(0, _pt_get_ids(request, 'jobs', 50)) if 'jobs' in request.GET else obj.pt_get_jobs()
        baseline = (_pt_get_ids(request, 'baseline', 1) or [0])[0] if 'baseline' in request.GET else obj.baseline_id
        return _pt_xlsx_response('comparison-%d-%s' % (obj.id, obj.title),
                                 pt_jobs_xlsx(jobs, baseline, threshold=_pt_get_threshold(request)))

    if pt_get_skin(request) == SKIN_NEW:
        return pt_new_skin_html(request, project_id, 'comparison', obj)

    # register 'range' template tag
    cmp_view = PTComparisonServSideView(obj)
    return pt_base_html(request, project_id, 'comparison_id.html',
                      params={'jobs': cmp_view.job_objs,
                              'api_obj': 'comparison',
                              'cmp_view': cmp_view,
                              'PTCmpChartType': PTCmpChartType,
                              'PTCmpTableType': PTCmpTableType,
                              'CHART_FUNCTION_TYPE': CHART_FUNCTION_TYPE,
                              'CHART_OUTLIERS': CHART_OUTLIERS,
                              'CHART_DEVIATION': CHART_DEVIATION,
                              'CHART_ANOMALY': CHART_ANOMALY,
                              'CHART_IS_OK': CHART_IS_OK,
                              'DEV_MODE': DEV_MODE,
                              },
                      obj=obj)


def pt_regression_all_html(request, project_id):
    return pt_base_html(request, project_id, 'regression_all.html')


def pt_regression_id_html(request, project_id, regression_id):
    try:
        obj = RegressionModel.objects.get(pk=regression_id)
    except RegressionModel.DoesNotExist:
        raise Http404

    if request.GET.get('as_xlsx', False):
        return _pt_xlsx_response('regression-%d-%s' % (obj.id, obj.title), pt_jobs_xlsx(obj.pt_get_linked_jobs(), best=False))

    # a regression has no first/last job until the first job is linked to it
    duration = pt_dur2str(obj.last_job.end - obj.first_job.end) if obj.first_job and obj.last_job else None

    # register 'range' template tag

    return pt_base_html(request, project_id, 'regression_id.html',
                      params={'jobs': obj.pt_get_linked_jobs(),
                              'first_job': obj.first_job,
                              'last_job': obj.last_job,
                              'duration': duration,
                              'regr_view': PTRegressionServSideView(obj),
                              'PTCmpChartType': PTCmpChartType,
                              'PTCmpTableType': PTCmpTableType,
                              },
                      obj=obj)


def _pt_update_job(job, data):
    try:
        job.pt_update(data)
    except (ValueError, TypeError, OverflowError) as e:
        # pt_update() explains the usual mistakes, this is something else in the json, or a bug. The traceback tells which one
        logger.warning("can't save job %s", job.uuid, exc_info=True)
        raise SuspiciousOperation("wrong value in the job json: %s" % e)


def _pt_upload_job_json(data, job_title=None, project_name=None):
    try:
        j = json.loads(data)
    except ValueError as e:
        return HttpResponse("can't load json: %s" % str(e), status = http.client.UNSUPPORTED_MEDIA_TYPE)
    if not isinstance(j, dict):
        return HttpResponse("a json object is expected", status=http.client.BAD_REQUEST)

    if job_title:
        j['job_title'] = job_title
    if project_name:
        j['project_name'] = project_name

    uuid = j.get('uuid', None)
    append = j.get('append', False)

    if not uuid:
        return HttpResponse("job 'uuid' is no set", status=http.client.BAD_REQUEST)

    uuid = str(uuid).lower()
    if not pt_is_valid_uuid(uuid):
        return HttpResponse("job 'uuid' value '%s' is not valid" % uuid, status=http.client.BAD_REQUEST)

    new = False
    try:
        # A failed upload must not leave a part of its changes
        with transaction.atomic():
            # A heartbeat can create the same job at the same time
            pt_lock_job_uuid(uuid)
            job = JobModel.objects.filter(uuid=uuid).first()
            if not job:
                new = True
                job = JobModel(uuid=uuid)
            _pt_update_job(job, j)
    except (SuspiciousOperation, ValidationError, DataError) as e:
        return HttpResponse(str(e), status = http.client.BAD_REQUEST)

    return HttpResponse("OK, job %d has been %s" % (job.id, "created" if new else ("appended" if append else "updated")))


# @login_required
@csrf_exempt
def pt_job_all_html(request, project_id):
    if request.method == 'POST':
        f = PTJobUploadForm(request.POST, request.FILES)
        if f.is_valid():
            try:
                project = ProjectModel.objects.get(id=project_id)
            except ProjectModel.DoesNotExist:
                raise Http404

            data = request.FILES['job_file'].read()
            ret = _pt_upload_job_json(data, job_title=f.cleaned_data['job_title'].strip(), project_name=project.name)
            msg = ret.content.decode('utf-8')
            messages.success(request, msg) if ret.status_code == http.client.OK else messages.error(request, msg)
        else:
            messages.error(request, 'Upload failed: ' + f.errors.as_text())
        return HttpResponseRedirect(request.get_full_path())

    if pt_get_skin(request) == SKIN_NEW:
        return pt_new_skin_html(request, project_id, 'jobs')

    params = {
               'cmp_form': PTCmpDialogForm(),
               'hw_lock_form': PTHwFarmNodeLockForm(),
               'hw_lock_types': HwFarmNodeLockTypeModel.pt_get_all(),
               'hw_lock_timeline': HwFarmNodesLocksTimeline(project_id).gen_html()
             }
    return pt_base_html(request, project_id, 'job_all.html', params=params)


# @login_required
def pt_job_id_html(request, project_id, job_id):
    try:
        job = JobModel.objects.get(pk=job_id)
    except JobModel.DoesNotExist:
        raise Http404

    if request.GET.get('as_json', False):
        resp = JsonResponse(JobDetailedSerializer(job, allow_null=False).data, safe=False, json_dumps_params={'indent': 2})
        resp['Content-Disposition'] = 'attachment; filename=%s.json' % job.pt_gen_filename()
        return resp

    if request.GET.get('as_xlsx', False):
        baseline = next(iter(pt_get_jobs(0, _pt_get_ids(request, 'baseline', 1))), None)
        return _pt_xlsx_response(job.pt_gen_filename(), pt_job_xlsx(job, baseline, _pt_get_threshold(request)))

    if pt_get_skin(request) == SKIN_NEW:
        return pt_new_skin_html(request, project_id, 'job', job)

    cmp_view = PTComparisonServSideView.pt_from_job(job)
    return pt_base_html(request, project_id, 'job_id.html',
                        params={'jobs': cmp_view.job_objs,
                                'api_obj': 'job',
                                'cmp_view': cmp_view,
                                'PTCmpChartType': PTCmpChartType,
                                'PTCmpTableType': PTCmpTableType,
                                },
                        obj=job)


# @login_required
def pt_hwfarm_all_html(request, project_id):
    if pt_get_skin(request) == SKIN_NEW:
        return pt_new_skin_html(request, project_id, 'hosts')

    params = {
               'hw_lock_form': PTHwFarmNodeLockForm(),
               'hw_lock_types': HwFarmNodeLockTypeModel.pt_get_all(),
               'hw_lock_timeline': HwFarmNodesLocksTimeline(project_id).gen_html()
             }

    return pt_base_html(request, project_id, 'hw_farm_node_all.html', params=params)


# @login_required
def pt_hwfarm_id_html(request, project_id, hw_id):
    try:
        node = HwFarmNodeModel.objects.get(pk=hw_id)
    except HwFarmNodeModel.DoesNotExist:
        raise Http404

    if pt_get_skin(request) == SKIN_NEW:
        return pt_new_skin_html(request, project_id, 'host', node)

    jobs = JobModel.objects.filter(env_nodes__hw_node=node, deleted=False).distinct().order_by('-id')
    if project_id:
        jobs = jobs.filter(project_id=project_id)
    return pt_base_html(request, project_id, 'hw_farm_node_id.html', params={'jobs': jobs[:100]}, obj=node)


# Json views ###


@csrf_exempt
def pt_project_json(request, api_ver, project_id):
    ret = []
    projects = ProjectModel.objects.all()
    for p in ProjectModel.objects.all():
        ret.append({"id": p.id, "name": p.name})
    return JsonResponse(ret, safe=False)


def pt_home_json(request, api_ver, project_id):
    return JsonResponse([], safe=False)


@csrf_exempt
def pt_job_all_json(request, api_ver, project_id):

    class JobJson(BaseDatatableView):
        # The model we're going to show
        model = JobModel

        # define the columns that will be returned
        columns = ['', 'id', 'status', 'end', 'project', 'env_node', 'product_name', 'product_ver', 'title',
                   'suite_ver', 'duration', 'tests_total', 'tests_completed', 'tests_errors',
                   'testcases_total', 'testcases_errors']

        # define column names that will be used in sorting
        # order is important and should be same as order of columns
        # displayed by datatables. For non sortable columns use empty
        # value like ''
        order_columns = ['', 'id', ['shown_status', 'heartbeat'], 'end', 'project', 'env_name', 'product_name', 'product_ver', 'title',
                         'suite_ver', 'duration', 'tests_total', 'tests_completed', 'tests_errors',
                         'testcases_total', 'testcases_errors']

        # set max limit of records returned, this is used to protect our site if someone tries to attack our site
        # and make it return huge amount of data
        max_display_length = 5000

        def filter_queryset(self, qs):
            # use parameters passed in GET request to filter queryset

            # simple example:
            search = self.request.GET.get(u'search[value]', None)
            if search:
                qs = qs.filter(Q(title__icontains=search) | Q(suite_ver__icontains=search))

            # The search of the new skin: all words must be in the job
            for word in self.request.GET.get('q', '').replace('\0', '').split()[:10]:
                nodes = EnvNodeModel.objects.filter(Q(name__icontains=word) | Q(params__icontains=word), parent=None)
                condition = Q(title__icontains=word) | Q(suite_name__icontains=word) | Q(suite_ver__icontains=word) \
                    | Q(product_name__icontains=word) | Q(product_ver__icontains=word) | Q(id__in=nodes.values('job'))
                number = word.lstrip('#')
                if number.isdecimal() and len(number) < 10:
                    condition |= Q(id=int(number))
                qs = qs.filter(condition)

            # The selectors of jobs and the page of a host of the new skin
            if 'host' in self.request.GET:
                nodes = EnvNodeModel.objects.filter(hw_node__in=_pt_get_ids(self.request, 'host', 1))
                qs = qs.filter(id__in=nodes.values('job'))
            if 'ids' in self.request.GET:
                qs = qs.filter(id__in=_pt_get_ids(self.request, 'ids', 50))
            if 'suite' in self.request.GET:
                qs = qs.filter(suite_name=self.request.GET['suite'].replace('\0', ''))
            if self.request.GET.get('with_tests'):
                qs = qs.filter(tests_total__gt=0)

            if int(project_id) != 0:
                qs = qs.filter(Q(project_id=project_id))

            qs = qs.filter(Q(deleted=False))

            # A job without a reported status is shown as completed, sort it so
            qs = qs.annotate(shown_status=Case(When(status='', then=Value(JOB_COMPLETED)), default='status'))
            hosts = EnvNodeModel.objects.filter(job=OuterRef('pk'), parent=None).order_by('id')
            qs = qs.annotate(env_name=Subquery(hosts.values('name')[:1]))

            # more advanced example using extra parameters
            # filter_title = self.request.GET.get(u'title', None)
            #
            # if filter_title:
            #    title_parts = filter_title.split(' ')
            #    qs_params = None
            #    for part in title_parts:
            #        q = Q(title__istartswith=part)|Q(title__istartswith=part)
            #        qs_params = qs_params | q if qs_params else q
            #    qs = qs.filter(qs_params)
            return qs

        def prepare_results(self, qs):
            # Without it every job makes its own queries
            jobs = list(qs.select_related('project').prefetch_related(
                Prefetch('env_nodes', EnvNodeModel.objects.filter(parent=None).order_by('id'))))
            rows = JobSimpleSerializer(jobs, many=True).data
            return pt_add_log_errors(jobs, rows) if self.request.GET.get('with_logs') else rows

    if request.method == 'POST':
        return _pt_upload_job_json(request.body)

    return JobJson.as_view()(request)


@csrf_exempt
def pt_job_heartbeat_json(request, api_ver, project_id, job_uuid):
    if request.method != 'POST':
        return pt_rest_method_not_allowed(request)
    # Like the upload of a job, it needs no login
    try:
        data = json.loads(request.body)
        if not isinstance(data, dict):
            raise ValueError("a json object is expected")
        job_uuid = job_uuid.lower()
        if not pt_is_valid_uuid(job_uuid):
            raise ValueError("job uuid '%s' is not valid" % job_uuid)
        job_id = JobModel.pt_on_heartbeat(ProjectModel.objects.get(pk=project_id), job_uuid, data)
    except ProjectModel.DoesNotExist:
        return pt_rest_not_found("project %s doesn't exist" % project_id)
    except (ValueError, SuspiciousOperation) as e:
        return pt_rest_bad_req(str(e))
    return pt_rest_ok(id=job_id)


@csrf_exempt
def pt_job_tests_patch_json(request, api_ver, project_id, job_uuid):
    """Adds or updates some tests of a job: {"tests": [...]}, see JobModel.pt_patch_tests()"""
    if request.method != 'PATCH':
        return pt_rest_method_not_allowed(request)
    # Like the upload of a job, it needs no login
    try:
        data = json.loads(request.body)
        if not isinstance(data, dict):
            raise ValueError("a json object is expected")
        job_uuid = job_uuid.lower()
        if not pt_is_valid_uuid(job_uuid):
            raise ValueError("job uuid '%s' is not valid" % job_uuid)
        job_id = JobModel.pt_patch_tests(project_id, job_uuid, data)
    except ValidationError as e:
        return pt_rest_bad_req("; ".join(e.messages))
    except (ValueError, TypeError, OverflowError, SuspiciousOperation, DataError) as e:
        return pt_rest_bad_req(str(e))
    if job_id is None:
        return pt_rest_not_found("job %s doesn't exist in project %s" % (job_uuid, project_id))
    return pt_rest_ok(id=job_id)


@csrf_exempt
def pt_job_output_append_json(request, api_ver, project_id, job_uuid):
    """A running client adds what its launcher has printed, see pt_job_output_append()"""
    if request.method != 'POST':
        return pt_rest_method_not_allowed(request)
    # Like the upload of a job, it needs no login
    try:
        data = json.loads(request.body)
        if not isinstance(data, dict):
            raise ValueError("a json object is expected")
        job_uuid = job_uuid.lower()
        if not pt_is_valid_uuid(job_uuid):
            raise ValueError("job uuid '%s' is not valid" % job_uuid)
        if not JobModel.objects.filter(uuid=job_uuid, project_id=project_id).exists():
            return pt_rest_not_found("job %s doesn't exist in project %s" % (job_uuid, project_id))
        result = pt_job_output_append(job_uuid, data)
    except (ValueError, SuspiciousOperation, DataError) as e:
        return pt_rest_bad_req(str(e))
    if result is None:
        return pt_rest_not_found("job %s doesn't exist in project %s" % (job_uuid, project_id))
    return pt_rest_ok(**result)


def pt_job_output_json(request, api_ver, project_id, job_id):
    """
    The output of the launcher of a job: ?after=<number of a chunk> gives the chunks after it, ?tail=<count> the last
    ones, see pt_job_output_read(). ?download=1 gives the whole output as a text file, &stream=stdout|stderr one stream
    """
    jobs = pt_get_jobs(project_id, [int(job_id)])
    if not jobs:
        return pt_rest_not_found("job %s doesn't exist" % job_id)
    stream = request.GET.get('stream') or None
    if stream not in (None,) + STREAMS:
        return pt_rest_bad_req("'stream' must be one of: %s" % ', '.join(STREAMS))
    if request.GET.get('download'):
        response = StreamingHttpResponse(pt_job_output_text(jobs[0], stream), content_type='text/plain; charset=utf-8')
        response['Content-Disposition'] = 'attachment; filename="job-%s-%s.txt"' % (job_id, stream or 'output')
        return response
    try:
        after, tail = int(request.GET.get('after', -1)), int(request.GET.get('tail', 0))
    except ValueError:
        return pt_rest_bad_req("'after' and 'tail' must be numbers")
    return pt_rest_ok(pt_job_output_read(jobs[0], after, tail))


def pt_job_usage_json(request, api_ver, project_id, job_id):
    """The load of the nodes of the environment while the job ran, for the card Environment: see usage.job_usage()"""
    jobs = pt_get_jobs(project_id, [int(job_id)])
    if not jobs:
        return pt_rest_not_found("job %s doesn't exist" % job_id)
    return pt_rest_ok(usage.job_usage(jobs[0]))


def pt_job_status_json(request, api_ver, project_id):
    """The status of the jobs ?ids=1,2,3 and the id of the newest job, for the pages that refresh themselves"""
    try:
        ids = [int(i) for i in request.GET.get('ids', '').split(',') if i][:1000]
    except ValueError:
        return pt_rest_bad_req("'ids' must be a list of numbers")
    jobs = JobModel.objects.filter(deleted=False)
    if int(project_id):
        jobs = jobs.filter(project_id=project_id)
    newest = jobs.order_by('-id').values_list('id', flat=True).first()
    jobs = list(JobModel.objects.filter(deleted=False, id__in=ids))  # a comparison can have jobs of several projects
    return pt_rest_ok(newest=newest or 0, jobs=pt_add_log_errors(jobs, JobStatusSerializer(jobs, many=True).data))


def _pt_job_patch(request, job_id):
    """Changes some fields of a job, see JobModel.pt_patch()"""
    job = JobModel.objects.filter(pk=job_id).first()
    if job is None:
        return pt_rest_not_found("job %s doesn't exist" % job_id)
    try:
        job.pt_patch(_pt_json_object(request))
    except (ValueError, SuspiciousOperation) as e:
        return pt_rest_bad_req(str(e))
    return pt_rest_ok(id=job.id)


@csrf_exempt
def pt_job_id_json(request, api_ver, project_id, job_id):
    if request.method in ('PATCH', 'PUT', 'DELETE') and not request.user.is_authenticated:
        return pt_rest_login_required()

    if request.method == 'PATCH':
        try:
            data = json.loads(request.body)
        except ValueError:
            return HttpResponseBadRequest("Wrong json")

        if isinstance(data, dict) and 'job_id' not in data and 'link' not in data:
            return _pt_job_patch(request, job_id)

        try:
            job_id = data['job_id']
            link = data['link']
        except (KeyError, TypeError):
            return HttpResponseBadRequest("Wrong data in json")
        if type(job_id) is not int:
            return HttpResponseBadRequest("'job_id' must be a number")

        try:
            JobModel.pt_change_regression_link(job_id, link)
        except JobModel.DoesNotExist:
            return HttpResponseBadRequest("There is no such job")
        except KeyError:
            return HttpResponseBadRequest("Job has already been in this status")

        return HttpResponse("OK")

    elif request.method in ['PUT', 'GET', 'DELETE']:
        try:
            job = JobModel.objects.get(pk=job_id)
        except JobModel.DoesNotExist:
            return JsonResponse([], safe=False, status=http.client.NOT_FOUND)

        if request.method == 'PUT':
            if request.content_type != "application/json":
                return HttpResponseBadRequest("content_type must be 'application/json'")

            try:
                body = _pt_json_object(request)
            except ValueError as ve:
                return HttpResponseBadRequest("unable to parse JSON data. Error : {0}".format(ve))

            try:
                with transaction.atomic():
                    pt_lock_job_uuid(job.uuid)
                    job.refresh_from_db()
                    _pt_update_job(job, body)
            except (SuspiciousOperation, ValidationError, DataError) as e:
                return HttpResponseBadRequest(str(e))
            messages.success(request, "job #%s was successfully updated" % str(job_id))
            return HttpResponse("OK")

        elif request.method == 'GET':
            data, = pt_add_log_errors([job], [JobNestedSerializer(job).data])
            return JsonResponse({**data, 'dashboards': dashboards.job_links(job)}, safe=False)

        elif request.method == 'DELETE':
            job.deleted = True
            job.save()
            messages.success(request, "job #%s was deleted" % str(job_id))
            return JsonResponse([], safe=False)

    return JsonResponse([], safe=False, status=http.client.NOT_IMPLEMENTED)


def _pt_json_object(request):
    # Other sites can't send this type without a permission, so they can't use the browser of a user to change the data
    if request.content_type != 'application/json':
        raise ValueError("content_type must be 'application/json'")
    data = json.loads(request.body)
    if not isinstance(data, dict):
        raise ValueError("a json object is expected")
    return data


def _pt_get_ids(request, key, max_count):
    try:
        return [int(i) for i in request.GET.get(key, '').split(',') if i][:max_count]
    except ValueError:
        raise SuspiciousOperation("'%s' must be a list of numbers" % key)


def pt_results_json(request, api_ver, project_id):
    """All results of the jobs ?jobs=1,2,3 side by side. ?comparison=1 is for the links to Grafana"""
    jobs = pt_get_jobs(0, _pt_get_ids(request, 'jobs', 50))  # a comparison can have jobs of several projects
    cmp = ComparisonModel.objects.filter(pk__in=_pt_get_ids(request, 'comparison', 1)).first()
    # Grafana knows only the saved jobs, see pt_comparison_metrics(). The user can look at other ones before saving
    saved = cmp and [job.id for job in cmp.pt_get_jobs()] == [job.id for job in jobs]
    ret = pt_results(jobs, cmp.id if saved else 0, with_logs=True)
    if cmp:
        ret['dashboards'] = dashboards.comparison_links(jobs, grafana.comparison_filter(cmp.id, jobs) if saved else '')
    return pt_rest_ok(ret)


def pt_job_test_log_json(request, api_ver, project_id, job_id):
    """The executed tests of a job, the newest first"""
    jobs = pt_get_jobs(project_id, [int(job_id)])
    if not jobs:
        return pt_rest_not_found("job %s doesn't exist" % job_id)
    return pt_rest_ok(tests=pt_test_log(jobs[0]))


def pt_history_json(request, api_ver, project_id):
    """The scores of the same tests as ?tests=1,2,3 in the latest jobs, and in ?jobs=1,2"""
    return pt_rest_ok(pt_history(project_id, _pt_get_ids(request, 'tests', 50), _pt_get_ids(request, 'jobs', 50)))


@csrf_exempt
def pt_dashboard_all_json(request, api_ver, project_id):
    """
    GET: the dashboards of Grafana that the suites have uploaded. They belong to all projects
    POST: {"dashboard": <the JSON of a dashboard>}, a suite uploads it at every start, see perftracker/dashboards.py
    """
    if request.method == 'GET':
        return pt_rest_ok(dashboards=[dashboards.dashboard_json(d) for d in DashboardModel.objects.order_by('title', 'id')])
    if request.method != 'POST':
        return pt_rest_method_not_allowed(request)
    # Like the upload of a job, it needs no login
    try:
        dashboard, changed = dashboards.save(_pt_json_object(request).get('dashboard'))
    except (ValueError, SuspiciousOperation, DataError) as e:
        return pt_rest_bad_req(str(e))
    dashboards.push(dashboard)
    return pt_rest_ok(changed=changed, **dashboards.dashboard_json(dashboard))


@csrf_exempt
def pt_dashboard_uid_json(request, api_ver, project_id, uid):
    """GET: one dashboard with its content. DELETE: removes it from here and from Grafana"""
    if request.method == 'DELETE' and not request.user.is_authenticated:
        return pt_rest_login_required()
    dashboard = DashboardModel.objects.filter(uid=uid).first()
    if dashboard is None:
        return pt_rest_not_found("dashboard '%s' doesn't exist" % uid)
    if request.method == 'GET':
        return pt_rest_ok(dashboard=json.loads(dashboard.content), **dashboards.dashboard_json(dashboard))
    if request.method == 'DELETE':
        dashboard.delete()
        return pt_rest_ok(uid=uid)
    return pt_rest_method_not_allowed(request)


@csrf_exempt
def pt_problem_all_json(request, api_ver, project_id):
    """
    GET: a page of the problems, the newest first: ?status=open|closed|all &kind= &search= &jobs=1,2 &page= &per_page=
    POST: creates a problem, see ProblemModel.pt_update()
    """
    project_id = int(project_id)
    if request.method == 'POST':
        try:
            project = ProjectModel.objects.get(pk=project_id)
        except ProjectModel.DoesNotExist:
            return pt_rest_not_found("project %d doesn't exist" % project_id)
        problem = ProblemModel(project=project, author=request.user.get_username())
        return _pt_problem_update(request, problem)
    if request.method != 'GET':
        return pt_rest_method_not_allowed(request)

    problems = ProblemModel.objects.all()
    if 'jobs' in request.GET:  # a problem of any project can have their tests
        problems = problems.filter(tests__job__in=_pt_get_ids(request, 'jobs', 50)).distinct()
    elif project_id:
        problems = problems.filter(project_id=project_id)
    kind = request.GET.get('kind', '')
    if kind in dict(PROBLEM_KINDS):
        problems = problems.filter(kind=kind)
    search = request.GET.get('search', '').replace('\0', '').strip()
    if search:
        condition = Q(title__icontains=search) | Q(description__icontains=search) | Q(links__icontains=search) \
            | Q(author__icontains=search) | Q(tests__tag__icontains=search)
        number = search.lstrip('#')
        if number.isdecimal() and len(number) < 10:
            condition |= Q(id=int(number))
        problems = problems.filter(condition).distinct()

    counts = {name: problems.filter(status=name).count() for name in dict(PROBLEM_STATUSES)}
    counts['all'] = sum(counts.values())
    status = request.GET.get('status', 'all')
    if status in dict(PROBLEM_STATUSES):
        problems = problems.filter(status=status)
    else:
        status = 'all'

    per_page = min(max((_pt_get_ids(request, 'per_page', 1) or [25])[0], 1), 200)
    pages = max(1, -(-counts[status] // per_page))
    page = min(max((_pt_get_ids(request, 'page', 1) or [1])[0], 1), pages)
    problems = problems.order_by('-id').prefetch_related('tests')[(page - 1) * per_page:page * per_page]
    return pt_rest_ok(counts=counts, page=page, pages=pages, per_page=per_page, problems=ProblemSerializer(problems, many=True).data)


def _pt_problem_update(request, problem):
    try:
        problem.pt_update(_pt_json_object(request))
    except (ValueError, SuspiciousOperation) as e:
        return pt_rest_bad_req(str(e))
    problem = ProblemModel.objects.get(pk=problem.id)
    return pt_rest_ok(ProblemSerializer(problem).data)


@csrf_exempt
def pt_problem_id_json(request, api_ver, project_id, problem_id):
    if request.method in ('PATCH',) and not request.user.is_authenticated:
        return pt_rest_login_required()

    problems = ProblemModel.objects.filter(pk=problem_id)
    if int(project_id):
        problems = problems.filter(project_id=project_id)
    problem = problems.first()
    if problem is None:
        return pt_rest_not_found("problem %s doesn't exist" % problem_id)
    if request.method == 'GET':
        return pt_rest_ok(ProblemSerializer(problem).data)
    if request.method == 'PATCH':
        return _pt_problem_update(request, problem)
    return pt_rest_method_not_allowed(request)


def pt_job_test_all_json(request, api_ver, project_id, job_id, group_id):
    class TestView(BaseDatatableView):
        model = TestModel
        columns = ['', 'id', 'seq_num', 'group', 'tag', 'category', 'duration', 'avg_score', 'avg_plusmin', 'errors', 'status']
        order_columns = ['', 'id', 'seq_num', 'group', 'tag', 'category', 'duration', 'avg_score', 'avg_plusmin', 'errors', 'status']
        max_display_length = 5000

        def filter_queryset(self, qs):
            # use parameters passed in GET request to filter queryset

            qs = qs.filter(job=job_id)

            gid = int(group_id)
            if gid:
                try:
                    group = TestGroupModel.objects.get(pk=gid)
                    qs = qs.filter(group=group.tag)
                except TestGroupModel.DoesNotExist:
                    qs = TestModel.objects.none()

            search = self.request.GET.get(u'search[value]', None)
            if search:
                qs = qs.filter(Q(tag__icontains=search) | Q(category__icontains=search))
            return qs

        def ordering(self, qs):
            # we need this trick to implement composite ordering by both errors and status == FAILED
            # todo: currently it works only if tests status is either SUCCESS or FAILED
            sort_by = self.request.GET.get(u'order[0][column]', None)
            sort_dir = self.request.GET.get(u'order[0][dir]', None)
            if sort_by == str(self.columns.index('errors')):
                dir = "-" if sort_dir == "desc" else ""
                sdir = "" if sort_dir == "desc" else "-"
                return qs.order_by(dir + 'errors', sdir + "status")
            return BaseDatatableView.ordering(self, qs)

        def prepare_results(self, qs):
            return TestSimpleSerializer(qs, many=True).data

    return TestView.as_view()(request)


@csrf_exempt
def pt_job_group_all_json(request, api_ver, project_id, job_id):
    try:
        job = JobModel.objects.get(pk=job_id)
    except JobModel.DoesNotExist:
        raise Http404

    groups = TestModel.objects.filter(job=job).values('group').annotate(Count('id'))

    ret = []
    for g in groups:
        ret.append(TestGroupModel.pt_get_by_tag(g['group']))
    return JsonResponse(TestGroupSerializer(ret, many=True).data, safe=False)


def pt_job_test_id_json(request, api_ver, project_id, job_id, group_id, test_id):
    try:
        return JsonResponse(TestDetailedSerializer(TestModel.objects.get(id=test_id)).data, safe=False)
    except TestModel.DoesNotExist:
        return JsonResponse([], safe=False)


@csrf_exempt
def pt_comparison_all_json(request, api_ver, project_id):
    class ComparisonJson(BaseDatatableView):
        # The model we're going to show
        model = ComparisonModel

        # define the columns that will be returned
        columns = ['', 'id', 'updated', 'project', 'env_node', 'suite_ver', 'title', 'jobs',
                   'tests_total', 'tests_completed', 'tests_failed']

        # define column names that will be used in sorting
        # order is important and should be same as order of columns
        # displayed by datatables. For non sortable columns use empty
        # value like ''
        order_columns = ['', 'id', 'updated', 'project', 'env_node', 'suite_ver', 'title', 'jobs',
                         'tests_total', 'tests_completed', 'tests_failed']

        # set max limit of records returned, this is used to protect our site if someone tries to attack our site
        # and make it return huge amount of data
        max_display_length = 5000

        def filter_queryset(self, qs):
            # filter by project & deleted only, search filtering is performed in-mem in prepare_results
            if int(project_id) != 0:
                qs = qs.filter(Q(project_id=project_id))

            qs = qs.filter(Q(deleted=False)).select_related("project").prefetch_related(
                Prefetch("_jobs", JobModel.objects.defer("planned_tests", "cmdline", "links")),
                Prefetch("_jobs__env_nodes", EnvNodeModel.objects.filter(parent=None).order_by("id")))

            job_id = self.request.GET.get('job', '')
            if job_id.isdecimal():
                qs = qs.filter(_jobs=int(job_id))
            return qs

        def paging(self, qs):
            # The default paging returns 10 rows. The pages sort and search all of them on their own, so they need them all
            return super().paging(qs) if 'length' in self.request.GET else qs

        def prepare_results(self, qs):
            return ComparisonSimpleSerializer(qs, many=True).data

    if request.method == "POST":
        try:
            body = json.loads(request.body)
        except ValueError as ve:
            return HttpResponseBadRequest("unable to parse JSON data. Error : {0}".format(ve))

        try:
            ComparisonModel.pt_validate_json(body)
        except SuspiciousOperation as e:
            return HttpResponseBadRequest(e)

        cmp = ComparisonModel(project=ProjectModel.pt_get_by_id(project_id))
        try:
            cmp.pt_update(body)
        except SuspiciousOperation as e:
            return HttpResponseBadRequest(e)

        return JsonResponse({'id': cmp.id}, safe=False)

    return ComparisonJson.as_view()(request)

@csrf_exempt
def pt_comparison_id_json(request, api_ver, project_id, cmp_id):
    if request.method in ('PATCH', 'PUT', 'DELETE') and not request.user.is_authenticated:
        return pt_rest_login_required()

    if request.method in ['PUT', 'PATCH', 'GET', 'DELETE']:
        try:
            comparison = ComparisonModel.objects.get(pk=cmp_id)
        except ComparisonModel.DoesNotExist:
            return JsonResponse([], safe=False, status=http.client.NOT_FOUND)

    if request.method == 'DELETE':
        comparison.deleted = True
        comparison.save()
        messages.success(request, "comparison #%s was deleted" % str(cmp_id))
        return JsonResponse([], safe=False)

    elif request.method == 'PUT':
        if request.content_type != "application/json":
            return HttpResponseBadRequest("content_type must be 'application/json'")

        try:
            body = json.loads(request.body)
        except ValueError as ve:
            return HttpResponseBadRequest("unable to parse JSON data. Error : {0}".format(ve))

        try:
            ComparisonModel.pt_validate_json(body)
        except SuspiciousOperation as e:
            return HttpResponseBadRequest(e)

        comparison.pt_update(body)
        messages.success(request, "comparison #%s was successfully updated" % str(cmp_id))
        return HttpResponse("OK")

    elif request.method == 'PATCH':
        try:
            comparison.pt_patch(_pt_json_object(request))
        except (ValueError, SuspiciousOperation) as e:
            return pt_rest_bad_req(str(e))
        return pt_rest_ok(id=comparison.id)

    elif request.method == 'GET':
        try:
            return JsonResponse(ComparisonNestedSerializer(ComparisonModel.objects.get(pk=cmp_id)).data, safe=False)
        except ComparisonModel.DoesNotExist:
            return JsonResponse([], safe=False)

    return JsonResponse([], safe=False, status=http.client.NOT_IMPLEMENTED)


def pt_comparison_test_all_json(request, api_ver, project_id, cmp_id, group_id):
    cmp = get_object_or_404(ComparisonModel, pk=cmp_id)
    jobs = cmp.pt_get_jobs()
    ret = []
    for job in jobs:
        ret.append(pt_job_test_all_json(request, api_ver, project_id, job.id, group_id).content.decode("utf-8"))
    return HttpResponse("[" + ",".join(ret) + "]", content_type="application/json")


@csrf_exempt
def pt_comparison_group_all_json(request, api_ver, project_id, cmp_id):
    try:
        cmp = ComparisonModel.objects.get(pk=cmp_id)
    except ComparisonModel.DoesNotExist:
        raise Http404

    jobs = cmp.pt_get_jobs()

    found = set()
    ret = []
    for job in jobs:
        groups = TestModel.objects.filter(job=job).values('group').annotate(Count('id'))
        for g in groups:
            group = g['group']
            if group in found:
                continue
            found.add(group)
            ret.append(TestGroupModel.pt_get_by_tag(group))
    return JsonResponse(TestGroupSerializer(ret, many=True).data, safe=False)


def pt_comparison_test_id_json(request, api_ver, project_id, cmp_id, group_id, test_id):
    cmp = get_object_or_404(ComparisonModel, pk=cmp_id)

    try:
        orig_test = TestModel.objects.get(id=test_id)
    except TestModel.DoesNotExist:
        return JsonResponse([], safe=False)

    jobs = cmp.pt_get_jobs()
    ret = []
    for job in jobs:
        try:
            test = TestModel.objects.get(job=job.id, tag=orig_test.tag, group=orig_test.group, category=orig_test.category)
            ret.append(TestDetailedSerializer(test).data)
        except TestModel.DoesNotExist:
            ret.append({})
        except TestModel.MultipleObjectsReturned:
            # w/a for bug in versions < 0.3 where it was possible to upload tests with identical tag and category
            tests = TestModel.objects.filter(job=job.id, tag=orig_test.tag, group=orig_test.group, category=orig_test.category)
            for t in tests:
                ret.append(TestDetailedSerializer(t).data)
    return JsonResponse(ret, safe=False)


@csrf_exempt
def pt_regression_all_json(request, api_ver, project_id):
    class RegressionJson(BaseDatatableView):
        # The model we're going to show
        model = RegressionModel

        # define the columns that will be returned
        columns = ['', 'id', 'project', 'title', 'tag', 'jobs', 'first_job', 'last_job']

        # define column names that will be used in sorting
        # order is important and should be same as order of columns
        # displayed by datatables. For non sortable columns use empty
        # value like ''
        order_columns = ['', 'id', 'project', 'title', 'tag', 'jobs', 'first_job', 'last_job']

        # set max limit of records returned, this is used to protect our site if someone tries to attack our site
        # and make it return huge amount of data
        max_display_length = 5000

        def filter_queryset(self, qs):
            # use parameters passed in GET request to filter queryset

            # simple example:
            search = self.request.GET.get(u'search[value]', None)
            if search:
                qs = qs.filter(Q(title__icontains=search))

            if int(project_id) != 0:
                qs = qs.filter(Q(project_id=project_id))

            qs = qs.filter(Q(deleted=False))

            return qs

        def prepare_results(self, qs):
            return RegressionSimpleSerializer(qs, many=True).data

    return RegressionJson.as_view()(request)


def pt_regression_id_json(request, api_ver, project_id, regression_id):
    try:
        return JsonResponse(RegressionNestedSerializer(RegressionModel.objects.get(pk=regression_id)).data, safe=False)
    except RegressionModel.DoesNotExist:
        return JsonResponse([], safe=False)


def pt_regression_test_all_json(request, api_ver, project_id, regression_id, group_id):
    regr = RegressionModel.objects.get(pk=regression_id)
    jobs = regr.jobs.all()
    ret = []
    for job in jobs:
        ret.append(pt_job_test_all_json(request, api_ver, project_id, job.id, group_id).content.decode("utf-8"))
    return HttpResponse("[" + ",".join(ret) + "]", content_type="application/json")


@csrf_exempt
def pt_regression_group_all_json(request, api_ver, project_id, regression_id):
    try:
        regr = RegressionModel.objects.get(pk=regression_id)
    except RegressionModel.DoesNotExist:
        raise Http404

    jobs = regr.jobs.all()

    found = set()
    ret = []
    for job in jobs:
        groups = TestModel.objects.filter(job=job).values('group').annotate(Count('id'))
        for g in groups:
            group = g['group']
            if group in found:
                continue
            found.add(group)
            ret.append(TestGroupModel.ptGetByTag(group))
    return JsonResponse(TestGroupSerializer(ret, many=True).data, safe=False)


def pt_regression_test_id_json(request, api_ver, project_id, regression_id, group_id, test_id):
    regr = RegressionModel.objects.get(pk=regression_id)
    try:
        orig_test = TestModel.objects.get(id=test_id)
    except TestModel.DoesNotExist:
        return JsonResponse([], safe=False)

    jobs = regr.jobs.all()
    ret = []
    for job in jobs:
        try:
            test = TestModel.objects.get(job=job.id, tag=orig_test.tag, category=orig_test.category)
            ret.append(TestDetailedSerializer(test).data)
        except TestModel.DoesNotExist:
            ret.append({})
    return JsonResponse(ret, safe=False)


@csrf_exempt
def pt_hwfarm_node_all_json(request, api_ver, project_id):
    project_id = int(project_id)

    if request.method == 'POST':
        # Like the upload of a job, it needs no login
        try:
            node, created = HwFarmNodeModel.pt_register(ProjectModel.objects.get(pk=project_id), json.loads(request.body))
        except ProjectModel.DoesNotExist:
            return pt_rest_not_found("project %d doesn't exist" % project_id)
        except (ValueError, SuspiciousOperation) as e:
            return pt_rest_bad_req(str(e))
        logger.info("host %s has been %s", node, "registered" if created else "updated")
        return pt_rest_ok(id=node.id, created=created)

    class HwFarmNodeJson(BaseDatatableView):
        # The model we're going to show
        model = HwFarmNodeModel

        # define the columns that will be returned
        columns = ['', 'order', 'id', 'name', 'os', 'hostname', 'purpose', 'vendor', 'model',
                   'cpus_count', 'ram_gb', 'storage_tb', 'network_gbs', 'locked_by']
        order_columns = ['', 'order', 'id', 'name', 'os', 'hostname', 'purpose',
                   'vendor', 'model', 'cpus_count', 'ram_gb', 'storage_tb', 'network_gbs', 'locked_by']

        # set max limit of records returned, this is used to protect our site if someone tries to attack our site
        # and make it return huge amount of data
        max_display_length = 5000

        def render_column(self, row, column):
            # We want to render user as a custom column
            if column == 'model':
                return '{0} {1}'.format(row.vendor, row.model)
            else:
                return super(HwFarmNodeJson, self).render_column(row, column)

        def filter_queryset(self, qs):
            # use parameters passed in GET request to filter queryset

            # simple example:
            search = self.request.GET.get(u'search[value]', None)
            if search:
                qs = qs.filter(Q(name__icontains=search) | Q(os__icontains=search) |
                               Q(hostname__icontains=search) | Q(purpose__icontains=search) |
                               Q(model__icontains=search))

            if int(project_id) != 0:
                qs = qs.filter(Q(projects=project_id))

            f = 0
            while True:
                _filter = self.request.GET.get(u'filter[%d][column]' % f, None)
                if not _filter:
                    break
                # Not any field: a filter by a hidden one, e.g. a password, tells its value
                if _filter not in HwFarmNodeSimpleSerializer.Meta.fields:
                    raise SuspiciousOperation("unknown filter: '%s'" % _filter)
                value = self.request.GET.get(u'filter[%d][value]' % f, None)
                if not value:
                    value = None
                qs = qs.filter(Q(**{_filter: value}))
                f += 1

            qs = qs.filter(Q(hidden=False))
            return qs

        def prepare_results(self, qs):
            return HwFarmNodeSimpleSerializer(qs, many=True).data

    try:
        return HwFarmNodeJson.as_view()(request)
    except ValueError:
        return HttpResponseBadRequest('bad request')

def pt_hwfarm_node_id_json(request, api_ver, project_id, hw_id):
    try:
        return JsonResponse(HwFarmNodeNestedSerializer(HwFarmNodeModel.objects.get(pk=hw_id)).data, safe=False)
    except HwFarmNodeModel.DoesNotExist:
        return JsonResponse([], safe=False)


@csrf_exempt
def pt_hwfarm_node_lock_all_json(request, api_ver, project_id):

    if request.method == 'POST':
        if not request.user.is_authenticated:
            return HttpResponse(status=401)

        try:
            body = json.loads(request.body)
        except ValueError as ve:
            return HttpResponseBadRequest("unable to parse JSON data. Error : {0}".format(ve))

        obj = HwFarmNodeLockModel()

        try:
            obj.pt_validate_json(body)
        except SuspiciousOperation as e:
            return HttpResponseBadRequest(e)

        obj.pt_update(body)
        logger.info(str(request.user) + " has set a lock " + str(obj.id))
        return HttpResponse("OK")

    if request.method == 'GET':

        class LockView(BaseDatatableView):
            model = HwFarmNodeLockModel
            columns = ['', 'id', 'title', 'owner', 'begin', 'end', 'manual', 'planned_dur_hrs']
            order_columns = ['', 'id', 'title', 'owner', 'begin', 'end', 'manual', 'planned_dur_hrs']
            max_display_length = 5000

            def filter_queryset(self, qs):
                search = self.request.GET.get(u'search[value]', None)
                if search:
                    qs = qs.filter(Q(title__icontains=search) | Q(owner__icontains=search))
                return qs

            def prepare_results(self, qs):
                return HwFarmNodeLockSimpleSerializer(qs, many=True).data

        return LockView.as_view()(request)

    return HttpResponseBadRequest("")


def pt_hwfarm_locks_timeline_json(request, api_ver, project_id):
    return pt_rest_ok(pt_locks_timeline(int(project_id)))


@csrf_exempt
def pt_hwfarm_node_lock_id_json(request, api_ver, project_id, id):

    try:
        obj = HwFarmNodeLockModel.objects.get(pk=id)
    except HwFarmNodeLockModel.DoesNotExist:
        return HttpResponseNotFound()

    if request.method == 'DELETE':
        if not request.user.is_authenticated:
            return HttpResponse(status=401)

        obj.pt_unlock()
        logger.info(str(request.user) + " has deleted a lock " + str(id))
        return HttpResponse("OK")

    if request.method == 'PUT':
        if not request.user.is_authenticated:
            return HttpResponse(status=401)

        if request.content_type != "application/json":
            return HttpResponseBadRequest("content_type must be 'application/json'")

        try:
            body = json.loads(request.body)
        except ValueError as ve:
            return HttpResponseBadRequest("unable to parse JSON data. Error : {0}".format(ve))

        try:
            HwFarmNodeLockModel.pt_validate_json(body)
        except SuspiciousOperation as e:
            return HttpResponseBadRequest(e)

        obj.pt_update(body)
        logger.info(str(request.user) + " has updated a lock " + str(id))
        return HttpResponse("OK")

    try:
        return JsonResponse(HwFarmNodeLockNestedSerializer(HwFarmNodeLockModel.objects.get(pk=id)).data, safe=False)
    except HwFarmNodeLockModel.DoesNotExist:
        return JsonResponse([], safe=False)


@csrf_exempt
def pt_artifact_meta_all_json(request, api_ver, project_id):
    project_id = int(project_id)

    if not ArtifactMetaModel.pt_artifacts_enabled():
        return pt_rest_err(http.client.NOT_IMPLEMENTED, "Artifacts management is not configured, set the ARTIFACTS_STORAGE_DIR setting")

    if request.method == "GET":
        if project_id:
            # An artifact has no project, but it is linked to the jobs and the tests of a project
            links = ArtifactLinkModel.objects.filter(deleted=False).filter(
                Q(linked_uuid__in=JobModel.objects.filter(project=project_id).values('uuid')) |
                Q(linked_uuid__in=TestModel.objects.filter(job__project=project_id).values('uuid')))
            qs = ArtifactMetaModel.objects.filter(id__in=links.values('artifact'), deleted=False)
        else:
            qs = ArtifactMetaModel.objects.filter(deleted=False)
        try:
            start = int(request.GET.get('start', 0))
            length = int(request.GET.get('length', 10))
        except ValueError:
            raise SuspiciousOperation("start and length must be integer")
        if start < 0 or length < 0:
            raise SuspiciousOperation("start and length must not be negative")

        qs = qs.order_by('-uploaded_dt')[start:(start+length)]
        return pt_rest_ok(ArtifactMetaSerializer(qs, many=True).data)

    return pt_rest_method_not_allowed(request)


@csrf_exempt
def pt_artifact_meta_id_json(request, api_ver, project_id, uuid):
    if request.method in ('PATCH', 'DELETE') and not request.user.is_authenticated:
        return pt_rest_login_required()

    project_id = int(project_id)

    uuid = uuid.lower()
    if not pt_is_valid_uuid(uuid):
        return pt_rest_bad_req("Invalid artifact UUID %s" % uuid)

    if not ArtifactMetaModel.pt_artifacts_enabled():
        return pt_rest_err(http.client.NOT_IMPLEMENTED, "Artifacts management is not configured, set the ARTIFACTS_STORAGE_DIR setting")

    try:
        artifact = ArtifactMetaModel.objects.get(uuid=uuid)
    except ArtifactMetaModel.DoesNotExist:
        artifact = None

    if request.method == "POST":
        if artifact is None:
            artifact = ArtifactMetaModel(uuid=uuid)
        response = artifact.pt_update(request.POST, request.FILES)
        if response.status_code == http.client.OK:
            if artifact.kind:
                ArtifactMetaModel.pt_gc_logs()
            else:
                pt_parse_server_log(artifact)
        return response

    if artifact is None:
        return pt_rest_not_found("Artifact with UUID %s is not found" % uuid)

    if request.method == "PATCH":
        try:
            data = _pt_json_object(request)
        except ValueError as e:
            return pt_rest_bad_req(str(e))
        return artifact.pt_update(data)
    elif request.method == "DELETE":
        return artifact.pt_delete()
    elif request.method == "GET":
        return pt_rest_ok(ArtifactMetaSerializer(artifact).data)

    return pt_rest_method_not_allowed(request)


@csrf_exempt
def pt_artifact_content_id(request, project_id, uuid):
    if not ArtifactMetaModel.pt_artifacts_enabled():
        return pt_rest_err(http.client.NOT_IMPLEMENTED, "Artifacts management is not configured, set the ARTIFACTS_STORAGE_DIR setting")

    uuid = str(uuid).lower()
    if not pt_is_valid_uuid(uuid):
        return pt_rest_bad_req("Invalid artifact content UUID %s" % uuid)

    try:
        artifact = ArtifactMetaModel.objects.get(uuid=uuid)
    except ArtifactMetaModel.DoesNotExist:
        return pt_rest_not_found("Artifact with UUID %s is not found" % uuid)

    return artifact.pt_get_http_content()
