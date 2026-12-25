from django.db import migrations, models


class Migration(migrations.Migration):

    dependencies = [
        ('perftracker', '0069_job_output'),
    ]

    operations = [
        migrations.AddField(
            model_name='jobmodel',
            name='env_charts',
            field=models.JSONField(blank=True, editable=False, null=True,
                                   help_text='The charts of the load of the environment on the page of the job, in this '
                                             'order: cpu, ram, disk, net, api. Empty: cpu, ram, disk, net'),
        ),
    ]
