import django.db.models.deletion
from django.db import migrations, models


class Migration(migrations.Migration):

    dependencies = [
        ('perftracker', '0068_artifact_kind'),
    ]

    operations = [
        migrations.CreateModel(
            name='JobOutputModel',
            fields=[
                ('id', models.AutoField(auto_created=True, primary_key=True, serialize=False, verbose_name='ID')),
                ('seq', models.IntegerField(help_text='Number of the chunk in the job, from 0')),
                ('stream', models.CharField(help_text='stdout or stderr', max_length=6)),
                ('time', models.DateTimeField(help_text='The launcher printed it at this time')),
                ('text', models.TextField()),
                ('end', models.BigIntegerField(help_text='Characters in the output of the job until the end of this chunk')),
                ('job', models.ForeignKey(on_delete=django.db.models.deletion.CASCADE, related_name='output', to='perftracker.jobmodel')),
            ],
        ),
        migrations.AddConstraint(
            model_name='joboutputmodel',
            constraint=models.UniqueConstraint(fields=('job', 'seq'), name='perftracker_job_output_seq'),
        ),
    ]
