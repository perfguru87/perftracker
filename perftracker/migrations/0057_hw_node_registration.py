import django.db.models.deletion
from django.db import migrations, models


class Migration(migrations.Migration):

    dependencies = [
        ('perftracker', '0056_traindatamodel_rename_field'),
    ]

    operations = [
        migrations.AddField(
            model_name='hwfarmnodemodel',
            name='hw_uuid',
            field=models.UUIDField(blank=True, help_text='Set by test suites that register their host', null=True, unique=True),
        ),
        migrations.AddField(
            model_name='envnodemodel',
            name='hw_node',
            field=models.ForeignKey(blank=True, default=None, help_text='The registered host', null=True,
                                    on_delete=django.db.models.deletion.SET_NULL, related_name='env_nodes',
                                    to='perftracker.hwfarmnodemodel'),
        ),
    ]
