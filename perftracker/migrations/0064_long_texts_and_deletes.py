import django.db.models.deletion
from django.db import migrations, models


class Migration(migrations.Migration):

    dependencies = [
        ('perftracker', '0063_unique_test_groups'),
    ]

    operations = [
        migrations.AlterField(
            model_name='testmodel',
            name='cmdline',
            field=models.TextField(help_text='Test cmdline: -f /root/file/ -O 100M -s 1'),
        ),
        migrations.AlterField(
            model_name='testmodel',
            name='description',
            field=models.TextField(help_text='Test description: disk sequential read test by 1M blocks'),
        ),
        migrations.AlterField(
            model_name='testmodel',
            name='scores',
            field=models.TextField(help_text='Raw test scores: [12.21, 14.23, 12.94]'),
        ),
        migrations.AlterField(
            model_name='testmodel',
            name='deviations',
            field=models.TextField(help_text='Test deviations: [0.02, 0.03, 0.01]'),
        ),
        migrations.AlterField(
            model_name='testmodel',
            name='links',
            field=models.TextField(help_text="Test links json: {'test logs': 'http://logs.localdomain/231241.log'}"),
        ),
        migrations.AlterField(
            model_name='testmodel',
            name='attribs',
            field=models.TextField(help_text="Custom test attributes json: {'version': '12.3'}"),
        ),
        migrations.AlterField(
            model_name='artifactmetamodel',
            name='mime',
            field=models.CharField(default='', help_text='Artifact file mime type', max_length=255),
        ),
        migrations.AlterField(
            model_name='hwfarmnodemodel',
            name='locked_by',
            field=models.ForeignKey(blank=True, help_text='Host is locked by given lock', null=True, on_delete=django.db.models.deletion.SET_NULL, to='perftracker.hwfarmnodelockmodel'),
        ),
        migrations.AlterField(
            model_name='regressionmodel',
            name='first_job',
            field=models.ForeignKey(blank=True, help_text='First job', null=True, on_delete=django.db.models.deletion.SET_NULL, related_name='regr_first_job', to='perftracker.jobmodel'),
        ),
        migrations.AlterField(
            model_name='regressionmodel',
            name='last_job',
            field=models.ForeignKey(blank=True, help_text='Last job', null=True, on_delete=django.db.models.deletion.SET_NULL, related_name='regr_last_job', to='perftracker.jobmodel'),
        ),
    ]
