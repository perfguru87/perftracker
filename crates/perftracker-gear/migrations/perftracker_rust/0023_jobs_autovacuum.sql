-- depends: perftracker_rust.0022_order_of_checks
-- Every heartbeat of a running job leaves old versions of its row, and the count of the running jobs for the menu reads them until
-- a vacuum. By default autovacuum waits for 20% of the table, which is too late for a big one. Only PostgreSQL has this setting
--- up: postgres
ALTER TABLE "perftracker_jobmodel" SET (autovacuum_vacuum_scale_factor = 0, autovacuum_vacuum_threshold = 2000);
--- up: sqlite
--- down: postgres
ALTER TABLE "perftracker_jobmodel" RESET (autovacuum_vacuum_scale_factor, autovacuum_vacuum_threshold);
--- down: sqlite
