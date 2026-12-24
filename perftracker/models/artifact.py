import bz2
import http.client
import mimetypes
import os
import uuid
from datetime import timedelta

from django.conf import settings
from django.core.exceptions import SuspiciousOperation
from django.db import models, transaction
from django.http import StreamingHttpResponse
from django.utils import timezone
from django.utils.http import content_disposition_header
from rest_framework import serializers

from perftracker.helpers import PTJson, pt_is_valid_uuid
from perftracker.rest import pt_rest_err, pt_rest_bad_req, pt_rest_ok

# Artifact is a file (tgz, txt, log, html, etc) which can be linked (many to many) to some object (Test, Job, Regression, Host, etc)

CHUNK_SIZE = 256 << 10
MAX_UNPACKED_SIZE = 1 << 30  # the ARTIFACTS_MAX_UNPACKED_SIZE setting changes it


class _Chunks:
    """Reads a file by parts: a small compressed one can have gigabytes inside"""
    def __init__(self, f, max_size):
        self.f = f
        self.left = max_size
        self.first = f.read(CHUNK_SIZE)  # a broken file must fail before the response begins

    def __iter__(self):
        chunk = self.first
        while chunk:
            self.left -= len(chunk)
            if self.left < 0:
                # The status is already sent. The connection is closed, so the browser reports a failed download
                raise OSError("the artifact is too big, see ARTIFACTS_MAX_UNPACKED_SIZE")
            yield chunk
            chunk = self.f.read(CHUNK_SIZE)

    def close(self):
        self.f.close()


class ArtifactMetaModel(models.Model):
    uuid        = models.UUIDField(editable=False, help_text="Artifact file uuid", db_index=True)
    filename    = models.CharField(max_length=128, default="artifact", help_text="Artifact file name (for download)")
    description = models.CharField(max_length=256, help_text="Artifact description")
    mime        = models.CharField(max_length=255, default="", help_text="Artifact file mime type")
    deleted     = models.BooleanField(help_text="Artifact is deleted", db_index=True, default=False, blank=True)
    uploaded_dt = models.DateTimeField(help_text="Datetime when artifact was uploaded", default=timezone.now)
    ttl_days    = models.IntegerField(help_text="Artifact time to live (days)", default=180)
    deleted_dt  = models.DateTimeField(help_text="Datetime when artifact was deleted by garbage collector", blank=True, null=True, default=None)
    expires_dt  = models.DateTimeField(help_text="Datetime when artifact can be deleted by GC", db_index=True)
    size        = models.IntegerField(help_text="Artifact file size in bytes")
    inline      = models.BooleanField(help_text="View document in browser (do not download)", default=False)
    compression = models.BooleanField(help_text="Decompress on download/view", default=False)

    @staticmethod
    def pt_artifacts_enabled():
        return hasattr(settings, 'ARTIFACTS_STORAGE_DIR') and settings.ARTIFACTS_STORAGE_DIR

    def _pt_gen_data_dir_path(self):
        if not hasattr(settings, 'ARTIFACTS_STORAGE_DIR') or not settings.ARTIFACTS_STORAGE_DIR:
             raise SuspiciousOperation("Artifacts storage is not enabled")

        return settings.ARTIFACTS_STORAGE_DIR

    def _pt_gen_file_path(self):
        uuid = str(self.uuid)
        return os.path.join(self._pt_gen_data_dir_path(), uuid[0:2], uuid[2:4], uuid[4:6], uuid[6:8], uuid[9:], uuid)

    def _pt_save_file(self, bytes):
        p = self._pt_gen_file_path()
        exists = os.path.exists(p)

        if not exists:
            d = os.path.dirname(p)
            try:
                 os.makedirs(d, exist_ok=True)
            except OSError:
                 return pt_rest_err(http.client.INTERNAL_SERVER_ERROR, "Can't create directory %s" % d)

        # Readers see either the old file or the whole new one
        tmp = "%s.%s.tmp" % (p, uuid.uuid4().hex)
        try:
            with open(tmp, "wb") as f:
                f.write(bytes)
            os.replace(tmp, p)
        except IOError as e:
            if os.path.exists(tmp):
                os.unlink(tmp)
            return pt_rest_err(http.client.INTERNAL_SERVER_ERROR, "Can't store artifact to file %s, %s" % (p, str(e)))

        self.size = os.path.getsize(p)
        return None

    def pt_update(self, json_data, file_data=None):
        j = PTJson(json_data, obj_name="artifact json", exception_type=SuspiciousOperation)

        try:
            self.description = j.get_str('description', defval=self.description)
            self.ttl_days = j.get_int('ttl_days', defval=self.ttl_days)
            self.uploaded_dt = timezone.now()
            self.filename = j.get_str('filename', defval=self.filename, require=False if self.filename else True)
            self.mime = j.get_str('mime', defval=self.mime)
            self.expires_dt = timezone.now() + timedelta(days=self.ttl_days)
            self.inline = j.get_bool('inline', defval=self.inline)
            self.compression = j.get_bool('compression', defval=self.compression)
            linked_uuids = j.get_list('linked_uuids', [])
            unlinked_uuids = j.get_list('unlinked_uuids', [])
        except SuspiciousOperation as e:
            return pt_rest_bad_req(str(e))

        if not self.mime:
            self.mime = mimetypes.guess_type(self.filename)[0]
        if not self.mime:
            self.mime = 'application/octet-stream'

        for name in ('filename', 'description', 'mime'):
            max_length = self._meta.get_field(name).max_length
            if len(getattr(self, name)) > max_length:
                return pt_rest_bad_req("'%s' is too long, the limit is %d characters" % (name, max_length))

        data = file_data.get('file', None) if file_data else None
        if data is None and (file_data or not self.id):
            return pt_rest_bad_req("can't get file data")

        for u in linked_uuids:
            if not pt_is_valid_uuid(u):
                return pt_rest_bad_req("trying to link resource with invalid UUID format: %s" % u)

        for u in unlinked_uuids:
            if not pt_is_valid_uuid(u):
                return pt_rest_bad_req("trying to unlink resource with invalid UUID format: %s" % u)

        exists = self.id
        with transaction.atomic():
            if data is not None:
                data = data.read()
                self.size = len(data)
                self.deleted = False
                self.deleted_dt = None
            self.save()
            self._pt_update_links(linked_uuids, unlinked_uuids)
            # The last step: nothing can fail after it and leave a file without its record
            ret = self._pt_save_file(data) if data is not None else None
            if ret is not None:
                transaction.set_rollback(True)
                return ret

        return pt_rest_ok(message="Artifact has been %s, uuid: %s" % ("updated" if exists else "created", self.uuid), uuid=self.uuid)

    def _pt_update_links(self, linked_uuids, unlinked_uuids):
        for u in linked_uuids:
            try:
                al = ArtifactLinkModel.objects.get(artifact=self, linked_uuid=u)
                if al.deleted:
                   al.deleted = False
                   al.save()
                continue
            except ArtifactLinkModel.DoesNotExist as e:
                al = ArtifactLinkModel(artifact=self, linked_uuid=u)
                al.save()

        for u in unlinked_uuids:
            try:
                al = ArtifactLinkModel.objects.get(artifact=self, linked_uuid=u)
            except ArtifactLinkModel.DoesNotExist as e:
                continue
            al.deleted = True
            al.save()

    def pt_delete(self):
        p = self._pt_gen_file_path()
        if os.path.exists(p):
            os.unlink(p)

        self.deleted = True
        self.deleted_dt = timezone.now()
        self.save()

        return pt_rest_ok(message="Artifact has been deleted, uuid: %s" % self.uuid)

    def pt_open(self):
        """The file, decompressed while it is read"""
        p = self._pt_gen_file_path()
        return bz2.BZ2File(p, 'rb') if self.compression else open(p, 'rb')

    def pt_get_http_content(self):
        p = self._pt_gen_file_path()
        if not p or not os.path.exists(p):
            if self.deleted:
                return pt_rest_err(http.client.GONE, "Data with UUID %s was deleted @ %s" % (self.uuid, str(self.deleted_dt)))
            else:
                return pt_rest_err(http.client.NOT_FOUND, "Can't find artifact file for UUID %s" % self.uuid, uuid=self.uuid)

        f = None
        try:
            f = self.pt_open()
            size = None if self.compression else os.fstat(f.fileno()).st_size
            chunks = _Chunks(f, getattr(settings, 'ARTIFACTS_MAX_UNPACKED_SIZE', MAX_UNPACKED_SIZE) if self.compression else size)
        except (OSError, EOFError):
            if f:
                f.close()
            return pt_rest_err(http.client.INTERNAL_SERVER_ERROR, "Internal error, can't read artifact for UUID %s" % self.uuid)

        resp = StreamingHttpResponse(chunks, content_type=self.mime)
        if size is not None:
            resp['Content-Length'] = size
        resp['Content-Disposition'] = 'inline' if self.inline else content_disposition_header(True, self.filename)
        resp['X-Content-Type-Options'] = 'nosniff'
        if self.mime != 'application/pdf':  # browsers do not show PDF in a sandbox
            # Anyone can upload a page. Its scripts work, but they can't act as the user who opens it
            resp['Content-Security-Policy'] = 'sandbox allow-scripts allow-popups allow-downloads'
        return resp


class ArtifactLinkModel(models.Model):
    artifact    = models.ForeignKey(ArtifactMetaModel, help_text="Artifact", on_delete=models.CASCADE)
    linked_uuid = models.UUIDField(editable=False, help_text="any object uuid", db_index=True, blank=False)
    deleted     = models.BooleanField(help_text="Artifact link is deleted", db_index=True, default=False, blank=True)


class ArtifactLogErrorsModel(models.Model):
    """The times of the errors in a server log, so that a log is read only once. See server_log.py"""
    artifact    = models.OneToOneField(ArtifactMetaModel, primary_key=True, related_name='log_errors', on_delete=models.CASCADE)
    uploaded_dt = models.DateTimeField(help_text="The artifact was uploaded at this time, another time means another file")
    times       = models.BinaryField(help_text="Sorted times of the lines with errors, 64-bit numbers of milliseconds")


class ArtifactLinkSerializer(serializers.ModelSerializer):

    class Meta:
        model = ArtifactLinkModel
        fields = '__all__'


class ArtifactMetaSerializer(serializers.ModelSerializer):

    links = serializers.SerializerMethodField()

    def get_links(self, artifact):
        links = [a.linked_uuid for a in ArtifactLinkModel.objects.filter(deleted=False, artifact=artifact)]
        return links

    class Meta:
        model = ArtifactMetaModel
        fields = '__all__'
