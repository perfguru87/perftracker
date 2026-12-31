-- depends: perftracker_rust.0018_test_background_load
-- Every query has the tenant in its condition, and without these indexes it reads the rows of all tenants. `heartbeat` must not
-- be in an index: it changes all the time, and an update that changes no indexed column is much cheaper for PostgreSQL
--- up
CREATE INDEX "perftracker_jobmodel_tenant_status_idx" ON "perftracker_jobmodel" ("tenant_id", "status");
CREATE INDEX "perftracker_jobmodel_tenant_deleted_id_idx" ON "perftracker_jobmodel" ("tenant_id", "deleted", "id");
CREATE INDEX "perftracker_jobmodel_tenant_end_idx" ON "perftracker_jobmodel" ("tenant_id", "end", "id");
CREATE INDEX "perftracker_jobmodel_tenant_suite_idx" ON "perftracker_jobmodel" ("tenant_id", "deleted", "project_id", "suite_name", "end", "id");
CREATE INDEX "perftracker_jobmodel_tenant_linked_idx" ON "perftracker_jobmodel" ("tenant_id", "regression_linked_id", "deleted", "end", "id");
CREATE INDEX "perftracker_envnodemodel_tenant_name_idx" ON "perftracker_envnodemodel" ("tenant_id", "parent_id", "name", "job_id");
CREATE INDEX "perftracker_comparisonmodel_tenant_deleted_id_idx" ON "perftracker_comparisonmodel" ("tenant_id", "deleted", "id");
CREATE INDEX "perftracker_problemmodel_tenant_status_id_idx" ON "perftracker_problemmodel" ("tenant_id", "status", "id");
CREATE INDEX "perftracker_regressionmodel_tenant_idx" ON "perftracker_regressionmodel" ("tenant_id");
CREATE INDEX "perftracker_projectmodel_tenant_idx" ON "perftracker_projectmodel" ("tenant_id");
CREATE INDEX "perftracker_hwfarmnodemodel_tenant_idx" ON "perftracker_hwfarmnodemodel" ("tenant_id");
CREATE INDEX "perftracker_envnodetypemodel_tenant_name_idx" ON "perftracker_envnodetypemodel" ("tenant_id", "name");
--- down
DROP INDEX IF EXISTS "perftracker_jobmodel_tenant_status_idx";
DROP INDEX IF EXISTS "perftracker_jobmodel_tenant_deleted_id_idx";
DROP INDEX IF EXISTS "perftracker_jobmodel_tenant_end_idx";
DROP INDEX IF EXISTS "perftracker_jobmodel_tenant_suite_idx";
DROP INDEX IF EXISTS "perftracker_jobmodel_tenant_linked_idx";
DROP INDEX IF EXISTS "perftracker_envnodemodel_tenant_name_idx";
DROP INDEX IF EXISTS "perftracker_comparisonmodel_tenant_deleted_id_idx";
DROP INDEX IF EXISTS "perftracker_problemmodel_tenant_status_id_idx";
DROP INDEX IF EXISTS "perftracker_regressionmodel_tenant_idx";
DROP INDEX IF EXISTS "perftracker_projectmodel_tenant_idx";
DROP INDEX IF EXISTS "perftracker_hwfarmnodemodel_tenant_idx";
DROP INDEX IF EXISTS "perftracker_envnodetypemodel_tenant_name_idx";
