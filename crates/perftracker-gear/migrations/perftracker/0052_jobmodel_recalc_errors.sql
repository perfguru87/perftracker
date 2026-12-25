-- depends: perftracker.0051_jobmodel_add_testcases
--- up
UPDATE "perftracker_jobmodel" SET
    "tests_total" = (SELECT count(*) FROM "perftracker_testmodel" t WHERE t."job_id" = "perftracker_jobmodel"."id"),
    "tests_completed" = (SELECT count(*) FROM "perftracker_testmodel" t WHERE t."job_id" = "perftracker_jobmodel"."id" AND t."status" IN ('SUCCESS', 'FAILED')),
    "tests_failed" = (SELECT count(*) FROM "perftracker_testmodel" t WHERE t."job_id" = "perftracker_jobmodel"."id" AND t."status" = 'FAILED'),
    "tests_errors" = (SELECT count(*) FROM "perftracker_testmodel" t WHERE t."job_id" = "perftracker_jobmodel"."id" AND (t."status" = 'FAILED' OR t."errors" <> 0)),
    "tests_warnings" = (SELECT count(*) FROM "perftracker_testmodel" t WHERE t."job_id" = "perftracker_jobmodel"."id" AND t."warnings" <> 0),
    "testcases_total" = (SELECT count(DISTINCT CASE WHEN t."category" <> '' THEN t."tag" ELSE t."group" END) FROM "perftracker_testmodel" t WHERE t."job_id" = "perftracker_jobmodel"."id"),
    "testcases_errors" = (SELECT count(DISTINCT CASE WHEN t."category" <> '' THEN t."tag" ELSE t."group" END) FROM "perftracker_testmodel" t WHERE t."job_id" = "perftracker_jobmodel"."id" AND (t."status" = 'FAILED' OR t."errors" <> 0));
--- down: irreversible
