-- depends: perftracker.0055_traindatamodel_modified_fields
--- up
ALTER TABLE "perftracker_traindatamodel" RENAME COLUMN "oscillation" TO "deviation";
--- down
ALTER TABLE "perftracker_traindatamodel" RENAME COLUMN "deviation" TO "oscillation";
