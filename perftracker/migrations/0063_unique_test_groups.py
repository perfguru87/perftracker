from django.db import migrations, models
from django.db.models import Count


def merge_duplicates(apps, schema_editor):
    """Two uploads could create the same group at the same time. Nothing refers to the ids of the groups"""
    TestGroupModel = apps.get_model('perftracker', 'TestGroupModel')
    duplicates = TestGroupModel.objects.values('tag').annotate(count=Count('id')).filter(count__gt=1)
    for tag in [d['tag'] for d in duplicates]:
        groups = list(TestGroupModel.objects.filter(tag=tag).order_by('id'))
        # Keep the one that somebody has edited in the admin panel, if any
        groups.sort(key=lambda g: g.title == g.tag and not g.glyphicon and not g.icon)
        TestGroupModel.objects.filter(id__in=[g.id for g in groups[1:]]).delete()


class Migration(migrations.Migration):

    dependencies = [
        ('perftracker', '0062_job_current_test'),
    ]

    operations = [
        migrations.RunPython(merge_duplicates, migrations.RunPython.noop),
        migrations.AlterField(
            model_name='testgroupmodel',
            name='tag',
            field=models.CharField(default='', help_text='Test group tag: pagetests', max_length=128, unique=True),
        ),
    ]
