-- depends: perftracker.0060_problems
--- up: postgres
SELECT setval(pg_get_serial_sequence('"perftracker_projectmodel"','id'), coalesce(max("id"), 1), max("id") IS NOT null) FROM "perftracker_projectmodel";
--- up: sqlite
UPDATE "sqlite_sequence" SET "seq" = (SELECT max("id") FROM "perftracker_projectmodel") WHERE "name" = 'perftracker_projectmodel' AND EXISTS (SELECT 1 FROM "perftracker_projectmodel");
--- down
