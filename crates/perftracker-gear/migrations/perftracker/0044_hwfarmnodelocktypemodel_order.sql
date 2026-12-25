-- depends: perftracker.0043_auto_20181005_1704
--- up: postgres
ALTER TABLE "perftracker_hwfarmnodelocktypemodel" ADD COLUMN "order" integer DEFAULT 1 NOT NULL;
ALTER TABLE "perftracker_hwfarmnodelocktypemodel" ALTER COLUMN "order" DROP DEFAULT;
--- up: sqlite
CREATE TABLE "new__perftracker_hwfarmnodelocktypemodel" ("id" integer NOT NULL PRIMARY KEY AUTOINCREMENT, "name" varchar(128) NOT NULL, "bg_color" varchar(7) NOT NULL, "fg_color" varchar(7) NOT NULL, "order" integer NOT NULL);
INSERT INTO "new__perftracker_hwfarmnodelocktypemodel" ("id", "name", "bg_color", "fg_color", "order") SELECT "id", "name", "bg_color", "fg_color", 1 FROM "perftracker_hwfarmnodelocktypemodel";
DROP TABLE "perftracker_hwfarmnodelocktypemodel";
ALTER TABLE "new__perftracker_hwfarmnodelocktypemodel" RENAME TO "perftracker_hwfarmnodelocktypemodel";
--- down: postgres
ALTER TABLE "perftracker_hwfarmnodelocktypemodel" DROP COLUMN "order" CASCADE;
--- down: sqlite
ALTER TABLE "perftracker_hwfarmnodelocktypemodel" DROP COLUMN "order";
