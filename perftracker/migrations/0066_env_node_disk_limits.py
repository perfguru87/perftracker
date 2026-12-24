from django.db import migrations, models


class Migration(migrations.Migration):

    dependencies = [
        ('perftracker', '0065_artifactlogerrorsmodel'),
    ]

    operations = [
        migrations.AddField(
            model_name='envnodemodel',
            name='disk_iops',
            field=models.IntegerField(blank=True, help_text='Limit of disk operations per second, empty: no limit', null=True),
        ),
        migrations.AddField(
            model_name='envnodemodel',
            name='disk_mbps',
            field=models.IntegerField(blank=True, help_text='Limit of disk throughput in MB/sec, empty: no limit', null=True),
        ),
    ]
