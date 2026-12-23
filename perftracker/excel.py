"""The results as Excel files (xlsx). All texts are written as texts, so a title like '=1+1' never becomes a formula"""
import io
import math
from datetime import datetime, timezone

import xlsxwriter
from xlsxwriter.utility import xl_rowcol_to_cell

from perftracker.models.job import handle_job_duration
from perftracker.models.test import TestModel
from perftracker.results import pt_results

XLSX_TYPE = 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet'
MAX_TEXT = 32767  # the limits of Excel
LETTERS = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ'

JOB_FIELDS = (
    ('Title', lambda j: j.title, 40),
    ('Status', lambda j: j.pt_get_status()['name'].capitalize(), 12),
    ('Project', lambda j: j.project.name, 18),
    ('Product', lambda j: j.product_name, 18),
    ('Product version', lambda j: j.product_ver, 24),
    ('Suite', lambda j: j.suite_name, 18),
    ('Suite version', lambda j: j.suite_ver, 18),
    ('Environment', lambda j: ', '.join(n.display_name or n.name for n in j.env_nodes.all() if n.parent_id is None), 32),
    ('Parameters', lambda j: '; '.join(n.params for n in j.env_nodes.all() if n.params), 32),
    ('Tests', lambda j: j.tests_total, 9),
    ('Tests with errors', lambda j: j.tests_errors, 16),
    ('Begin, UTC', lambda j: j.begin, 19),
    ('End, UTC', lambda j: j.end, 19),
    ('Duration, sec', handle_job_duration, 13),
    ('Command line', lambda j: j.cmdline, 50),
    ('UUID', lambda j: str(j.uuid), 38),
)

TEST_COLUMNS = (
    ('#', 'seq_num', 7), ('Group', 'group', 20), ('Test', 'tag', 44), ('Category', 'category', 18), ('Score', 'avg_score', 13),
    ('Metric', 'metrics', 14), ('Better is', 'less_better', 10), ('Min', 'min_score', 13), ('Max', 'max_score', 13),
    ('Deviation', 'avg_dev', 12), ('Status', 'status', 11), ('Errors', 'errors', 9), ('Warnings', 'warnings', 10),
    ('Samples', 'samples', 10), ('Loops', 'loops', 10), ('Duration, sec', 'duration', 13), ('Begin, UTC', 'begin', 19),
    ('End, UTC', 'end', 19), ('Description', 'description', 40), ('Program', 'binary', 24), ('Command line', 'cmdline', 50),
    ('Raw scores', 'scores', 30), ('Attributes', 'attribs', 30), ('Links', 'links', 30), ('UUID', 'uuid', 38))


def _better(less_better):
    return 'lower' if less_better else 'higher'


class _Book:
    def __init__(self):
        self.file = io.BytesIO()
        self.book = xlsxwriter.Workbook(self.file, {'in_memory': True})
        self.head = self.book.add_format({'bold': True, 'bg_color': '#E6EFF7', 'text_wrap': True, 'valign': 'top', 'bottom': 1})
        self.bold = self.book.add_format({'bold': True, 'valign': 'top'})
        self.time = self.book.add_format({'num_format': 'yyyy-mm-dd hh:mm:ss', 'align': 'left'})
        self.percent = self.book.add_format({'num_format': '+0.0%;-0.0%;0.0%'})
        self.good = self.book.add_format({'font_color': '#17713A'})
        self.bad = self.book.add_format({'font_color': '#B8291E'})

    def put(self, sheet, row, col, value, fmt=None):
        if value is None or value == '':
            return
        if isinstance(value, datetime):
            sheet.write_datetime(row, col, value.astimezone(timezone.utc).replace(tzinfo=None), self.time)
        elif isinstance(value, (int, float)) and not isinstance(value, bool):
            if math.isfinite(value):
                sheet.write_number(row, col, value, fmt)
        else:
            sheet.write_string(row, col, str(value)[:MAX_TEXT], fmt)

    def table(self, name, columns, frozen=0):
        """columns: [(title, width)]"""
        sheet = self.book.add_worksheet(name)
        for col, (title, width) in enumerate(columns):
            sheet.set_column(col, col, width)
            self.put(sheet, 0, col, title, self.head)
        sheet.freeze_panes(1, frozen)
        return sheet

    def finish(self):
        self.book.close()
        return self.file.getvalue()


def _job_names(jobs, letters):
    return ['%s#%d %s' % (LETTERS[n] + ' ' if letters and n < len(LETTERS) else '', job.id, job.title) for n, job in enumerate(jobs)]


def _add_jobs(book, jobs, names, baseline=None):
    sheet = book.table('Jobs', [('Job', 9)] + [(title, width) for title, _, width in JOB_FIELDS] + [('Role', 10)], 1)
    for row, (job, name) in enumerate(zip(jobs, names), 1):
        book.put(sheet, row, 0, name[:-len(job.title) - 1])
        for col, (_, get, _) in enumerate(JOB_FIELDS, 1):
            book.put(sheet, row, col, get(job))
        if job.id == baseline:
            book.put(sheet, row, len(JOB_FIELDS) + 1, 'baseline')


def _add_results(book, jobs, names, baseline=None, best=False, threshold=5):
    """A row for every result, a column for every job"""
    count = len(jobs)
    base = next((n for n, job in enumerate(jobs) if job.id == baseline), None)
    others = [] if base is None else [n for n in range(count) if n != base]
    best = best and base is None and count > 1

    columns = [('Group', 20), ('Test', 44), ('Category', 18), ('X', 10), ('Metric', 14), ('Better is', 10)]
    first = len(columns)
    columns += [(name, 16) for name in names]
    changes = len(columns)
    columns += [('%s, change to the baseline' % names[n], 16) for n in others]
    if best:
        columns.append(('Best', 10))
    extra = len(columns)
    columns += [('%s, deviation %%' % name, 14) for name in names] + [('%s, errors' % name, 14) for name in names]

    sheet = book.table('Results', columns, 3)
    row = 0
    for group in pt_results(jobs)['groups']:
        for flavour in group['flavours']:
            for i, category in enumerate(group['x']):
                cells = [job_cells[i] for job_cells in flavour['cells']]
                if not any(cells):
                    continue
                row += 1
                number = group['numbers'][i] if group['numbers'] else None
                for col, value in enumerate((group['group'], flavour['tag'], category, number, group['metrics'],
                                             _better(group['less_better']))):
                    book.put(sheet, row, col, value)
                scores = [None if not cell or cell[4] else cell[1] for cell in cells]
                for n, cell in enumerate(cells):
                    if cell:
                        book.put(sheet, row, first + n, 'failed' if cell[4] else scores[n])
                        book.put(sheet, row, extra + n, cell[2])
                        book.put(sheet, row, extra + count + n, cell[3])
                for k, n in enumerate(others):
                    old, new = xl_rowcol_to_cell(row, first + base), xl_rowcol_to_cell(row, first + n)
                    known = scores[base] and scores[n] is not None
                    sheet.write_formula(row, changes + k, '=IF(AND(ISNUMBER(%s),ISNUMBER(%s),N(%s)<>0),(%s-%s)/ABS(%s),"")' % (
                        old, new, old, new, old, old), book.percent, (scores[n] - scores[base]) / abs(scores[base]) if known else '')
                known = [score for score in scores if score is not None]
                if best and len(known) > 1:
                    top = (min if group['less_better'] else max)(known)
                    book.put(sheet, row, changes, ', '.join(names[n].split(' ')[0] for n in range(count) if scores[n] == top))
    if row:
        sheet.autofilter(0, 0, row, len(columns) - 1)
        if others:
            cell, better = xl_rowcol_to_cell(1, changes), '(%s>0)=($F2="higher")' % xl_rowcol_to_cell(1, changes)
            for condition, fmt in ((better, book.good), ('NOT(%s)' % better, book.bad)):
                sheet.conditional_format(1, changes, row, changes + len(others) - 1, {
                    'type': 'formula', 'format': fmt,
                    'criteria': '=IF(ISNUMBER(%s),AND(ABS(%s)>=%s,%s),FALSE)' % (cell, cell, threshold / 100, condition)})


def pt_jobs_xlsx(jobs, baseline=None, best=True, threshold=5):
    """Jobs side by side. baseline: the id of the job to compare the others with"""
    book = _Book()
    names = _job_names(jobs, best)
    _add_results(book, jobs, names, baseline, best, threshold)
    _add_jobs(book, jobs, names, baseline)
    return book.finish()


def pt_job_xlsx(job, baseline=None, threshold=5):
    """All tests of a job. baseline: another job, it adds a sheet with the changes"""
    book = _Book()
    sheet = book.table('Tests', [(title, width) for title, _, width in TEST_COLUMNS], 3)
    fields = [field for _, field, _ in TEST_COLUMNS]
    row = 0
    for row, test in enumerate(TestModel.objects.filter(job=job).order_by('seq_num', 'id').values(*fields), 1):
        test['less_better'] = _better(test['less_better'])
        test['duration'] = test['duration'].total_seconds() if test['duration'] is not None else None
        for col, field in enumerate(fields):
            book.put(sheet, row, col, test[field])
    if row:
        sheet.autofilter(0, 0, row, len(fields) - 1)

    if baseline:
        jobs = [baseline, job]
        _add_results(book, jobs, _job_names(jobs, False), baseline.id, threshold=threshold)

    sheet = book.book.add_worksheet('Job')
    sheet.set_column(0, 0, 20)
    sheet.set_column(1, 1, 90)
    for row, (title, value) in enumerate([('Job', '#%d' % job.id)] + [(title, get(job)) for title, get, _ in JOB_FIELDS]):
        book.put(sheet, row, 0, title, book.bold)
        book.put(sheet, row, 1, value, None if isinstance(value, str) else book.book.add_format({'align': 'left'}))
    return book.finish()
