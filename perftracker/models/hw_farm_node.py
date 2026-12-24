from django.core.exceptions import SuspiciousOperation, ValidationError
from django.db import models, transaction
from rest_framework import serializers

from perftracker.models.project import ProjectModel


class HwFarmNodeModel(models.Model):
    name            = models.CharField(max_length=64, help_text="s1")
    hostname        = models.CharField(max_length=256, help_text="s1.perfteam.example.com")
    hw_uuid         = models.UUIDField(blank=True, null=True, unique=True, help_text="Set by test suites that register their host")
    purpose         = models.CharField(max_length=256, help_text="a test server", default=None, blank=True, null=True)
    ip              = models.CharField(blank=True, max_length=64, help_text="10.0.0.1")
    projects        = models.ManyToManyField(ProjectModel, related_name="hw_node_projects", help_text="Project")
    hidden          = models.BooleanField(help_text="Set to True to hide from the nodes list", default=False)
    order           = models.IntegerField(blank=True, default=10, help_text="Node order on the dashboard")

    ssh_user        = models.CharField(blank=True, max_length=64, help_text="user")
    ssh_passwd      = models.CharField(blank=True, max_length=64, help_text="passwd")
    ipmi_ip         = models.CharField(blank=True, max_length=64,  help_text="10.0.0.1")
    ipmi_user       = models.CharField(blank=True, max_length=64,  help_text="user")
    ipmi_passwd     = models.CharField(blank=True, max_length=64,  help_text="passwd")

    locked_by       = models.ForeignKey('HwFarmNodeLockModel', null=True, blank=True, help_text="Host is locked by given lock", on_delete=models.SET_NULL)

    icon_url        = models.CharField(blank=True, max_length=512, help_text="HW node icon URL")
    dashboard       = models.CharField(blank=True, max_length=512, help_text="Node dashboard link (e.g. Grafana)")
    details_url     = models.CharField(blank=True, max_length=512, help_text="Node details URL")
    notes           = models.CharField(blank=True, max_length=512, help_text="HW node notes")
    description     = models.TextField(blank=True, help_text="HW node description")

    inv_id          = models.CharField(blank=True, max_length=64,  help_text="Inventory ID")
    phys_location   = models.CharField(blank=True, max_length=128, help_text="4-2-1-15")
    vendor          = models.CharField(blank=True, max_length=64,  help_text="HP")
    model           = models.CharField(blank=True, max_length=128, help_text="Proliant DL380")
    os              = models.CharField(blank=True, max_length=128, help_text="ESXi")

    numa_nodes      = models.IntegerField(blank=True, null=True, help_text="2")

    cpus_count      = models.IntegerField(blank=True, null=True, help_text="16")
    ram_gb          = models.FloatField(blank=True, null=True, help_text="32")
    network_gbs     = models.FloatField(blank=True, null=True, help_text="10")
    storage_tb      = models.FloatField(blank=True, null=True, help_text="3.2")

    cpu_info        = models.CharField(blank=True, max_length=64,  help_text="16 (2Sx4Cx2T) @ 2.5GHz, Intel E5450 v2")
    ram_info        = models.CharField(blank=True, max_length=64,  help_text="32G (1333 GHz)")
    network_info    = models.CharField(blank=True, max_length=64,  help_text="10GBit X710-DA2")
    storage_info    = models.CharField(blank=True, max_length=64,  help_text="RAID0, 4x SATA 7200rpm")

    cpu_score_up    = models.FloatField(blank=True, null=True, help_text="1.01")
    ram_score_up    = models.FloatField(blank=True, null=True, help_text="1.85")
    disk_score_up   = models.FloatField(blank=True, null=True, help_text="0.92")
    network_score_up = models.FloatField(blank=True, null=True, help_text="1.21")
    storage_flush_per_sec_up = models.IntegerField(blank=True, null=True, help_text="20124")

    cpu_score_smp   = models.FloatField(blank=True, null=True, help_text="1.01")
    ram_score_smp   = models.FloatField(blank=True, null=True, help_text="1.85")
    disk_score_smp  = models.FloatField(blank=True, null=True, help_text="0.92")
    network_score_smp = models.FloatField(blank=True, null=True, help_text="1.21")
    storage_flush_per_sec_smp = models.IntegerField(blank=True, null=True, help_text="20124")


    def __str__(self):
        return "#%d, %s" % (self.id, self.name)

    class Meta:
        verbose_name = "Hw Node"
        verbose_name_plural = "Hw Nodes"

    @staticmethod
    def pt_get_by_hw_uuid(hw_uuid):
        try:
            return HwFarmNodeModel.objects.filter(hw_uuid=hw_uuid).first() if hw_uuid else None
        except ValidationError:  # not a uuid, old clients send anything here
            return None

    @staticmethod
    @transaction.atomic
    def pt_register(project, json):
        """ Create the host, or update its profile. Returns (node, created).

        It never changes what people edit: the name, the purpose, the notes, the lock and so on"""
        serializer = HwFarmNodeProfileSerializer(data=json)
        if not serializer.is_valid():
            raise SuspiciousOperation(str(serializer.errors))
        profile = serializer.validated_data
        name = profile.pop('name')

        node = HwFarmNodeModel.pt_get_by_hw_uuid(profile['hw_uuid'])
        if not node:
            # somebody could add this host by hand
            node = HwFarmNodeModel.objects.filter(hw_uuid=None, projects=project, hostname=profile['hostname']).first()
        created = node is None
        if created:
            node = HwFarmNodeModel(name=name)
        for field, value in profile.items():
            setattr(node, field, value)
        node.save()
        node.projects.add(project)
        return node, created


class HwFarmNodeBaseSerializer(serializers.ModelSerializer):
    pass


class HwFarmNodeProfileSerializer(serializers.ModelSerializer):
    """What a test suite can tell about its host"""
    # The model checks that it is unique, but here the host can exist already
    hw_uuid = serializers.UUIDField()

    class Meta:
        model = HwFarmNodeModel
        fields = ('hw_uuid', 'name', 'hostname', 'os', 'vendor', 'model', 'numa_nodes', 'cpus_count', 'cpu_info',
                  'ram_gb', 'ram_info', 'storage_tb', 'storage_info')


class HwFarmNodeSimpleSerializer(HwFarmNodeBaseSerializer):
    class Meta:
        model = HwFarmNodeModel
        fields = ('order', 'id', 'name', 'os', 'hostname', 'purpose', 'vendor', 'model',
                  'cpus_count', 'ram_gb', 'storage_tb', 'network_gbs', 'notes', 'locked_by')


class HwFarmNodeNestedSerializer(HwFarmNodeBaseSerializer):
    class Meta:
        model = HwFarmNodeModel
        fields = ('order', 'id', 'name', 'os', 'hostname', 'purpose', 'ip', 'vendor', 'model',
                  'cpus_count', 'ram_gb', 'storage_tb', 'network_gbs', 'notes', 'locked_by',
                  'cpu_info', 'ram_info', 'storage_info', 'network_info', 'dashboard', 'inv_id', 'phys_location', 'numa_nodes',
                  'cpu_score_up', 'ram_score_up', 'disk_score_up', 'network_score_up', 'storage_flush_per_sec_up',
                  'cpu_score_smp', 'ram_score_smp', 'disk_score_smp', 'network_score_smp', 'storage_flush_per_sec_smp')
