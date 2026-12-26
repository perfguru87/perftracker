-- depends: perftracker_rust.0002_dashboard_tenants
-- The Python server does not have this field, so it is not a migration of `perftracker`
--- up: postgres
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "env_profile" jsonb NULL;
--- up: sqlite
ALTER TABLE "perftracker_jobmodel" ADD COLUMN "env_profile" text NULL CHECK ((JSON_VALID("env_profile") OR "env_profile" IS NULL));
--- down: postgres
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "env_profile" CASCADE;
--- down: sqlite
ALTER TABLE "perftracker_jobmodel" DROP COLUMN "env_profile";
