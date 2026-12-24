from django.db import models

from rest_framework import serializers

TEST_GROUP_TAG_LENGTH = 128


class TestGroupModel(models.Model):

    tag         = models.CharField(max_length=TEST_GROUP_TAG_LENGTH, help_text="Test group tag: pagetests", unique=True, default='')
    title       = models.CharField(max_length=128, help_text="Test group name: Web page tests", db_index=True)
    glyphicon   = models.CharField(max_length=128, help_text="Bootstrap 3 glyphicon to use: glyphicon glyphicon-hdd")
    icon        = models.URLField(max_length=256, help_text="URL of the icon to be used")

    @staticmethod
    def pt_get_by_tag(tag):
        return TestGroupModel.objects.get_or_create(tag=tag, defaults={'title': tag})[0]

    @staticmethod
    def pt_create_missing(tags):
        """All uploads create their groups in the same order, otherwise two of them could wait for each other forever"""
        tags = set(tags)
        known = set(TestGroupModel.objects.filter(tag__in=tags).values_list('tag', flat=True))
        for tag in sorted(tags - known):
            TestGroupModel.pt_get_by_tag(tag)

    def __str__(self):
        return self.tag

    class Meta:
        verbose_name = "Test group"
        verbose_name_plural = "Test groups"


class TestGroupSerializer(serializers.ModelSerializer):

    class Meta:
        model = TestGroupModel
        fields = [f.name for f in TestGroupModel._meta.get_fields(include_hidden=True)]
