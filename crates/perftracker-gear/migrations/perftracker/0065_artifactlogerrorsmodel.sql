-- depends: perftracker.0064_long_texts_and_deletes
--- up: postgres
CREATE TABLE "perftracker_artifactlogerrorsmodel" ("artifact_id" integer NOT NULL PRIMARY KEY, "uploaded_dt" timestamp with time zone NOT NULL, "times" bytea NOT NULL);
ALTER TABLE "perftracker_artifactlogerrorsmodel" ADD CONSTRAINT "perftracker_artifact_artifact_id_23c6327b_fk_perftrack" FOREIGN KEY ("artifact_id") REFERENCES "perftracker_artifactmetamodel" ("id") DEFERRABLE INITIALLY DEFERRED;
--- up: sqlite
CREATE TABLE "perftracker_artifactlogerrorsmodel" ("artifact_id" integer NOT NULL PRIMARY KEY REFERENCES "perftracker_artifactmetamodel" ("id") DEFERRABLE INITIALLY DEFERRED, "uploaded_dt" datetime NOT NULL, "times" BLOB NOT NULL);
--- down: postgres
DROP TABLE "perftracker_artifactlogerrorsmodel" CASCADE;
--- down: sqlite
DROP TABLE "perftracker_artifactlogerrorsmodel";
