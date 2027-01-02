//! The report as a job of PerfTracker: what `POST /api/v1.0/{project}/job/` of a PerfTracker server takes
use pt_bench_sdk::models::{GroupReport, Report, Status};
use serde_json::{Value, json};
use uuid::Uuid;

/// What a job needs and a report does not have
#[derive(Debug, Clone, Default)]
pub struct JobMeta {
    /// The project of PerfTracker, it must exist there
    pub project: String,
    /// By default 'pt-bench of <host>'
    pub title: Option<String>,
    /// The jobs with one tag make a regression
    pub regression_tag: Option<String>,
    /// The command that has made the report
    pub cmdline: String,
}

fn plural(group: &GroupReport, workers: u32) -> String {
    if workers == 1 { format!("1 {}", group.worker_title) } else { format!("{workers} {}s", group.worker_title) }
}

/// The same text always gives the same uuid: PerfTracker finds the node of a host again
fn stable_uuid(text: &str) -> String {
    Uuid::new_v5(&Uuid::NAMESPACE_DNS, format!("pt-bench:{text}").as_bytes()).to_string()
}

#[must_use]
pub fn job(report: &Report, meta: &JobMeta) -> Value {
    let env = &report.environment;
    let mut tests = vec![];
    for group in &report.groups {
        for test in &group.tests {
            for result in &test.results {
                if result.status == Status::Skipped {
                    continue;
                }
                let mut entry = json!({
                    "uuid": Uuid::new_v4().to_string(),
                    "seq_num": tests.len() + 1,
                    "tag": format!("{}: {}", test.id, test.title),
                    "group": group.title,
                    "category": plural(group, result.workers),
                    "metrics": test.unit,
                    "less_better": false,
                    "status": if result.status == Status::Ok { "SUCCESS" } else { "FAILED" },
                    "begin": result.started_at,
                    "end": result.finished_at,
                    "duration_sec": result.duration_sec,
                });
                if result.status == Status::Ok {
                    entry["scores"] = json!(result.samples);
                }
                if let Some(message) = &result.message {
                    entry["errors"] = json!([message]);
                }
                if !test.params.is_empty() {
                    entry["attribs"] = json!(test.params);
                }
                tests.push(entry);
            }
        }
        for mean in &group.geomeans {
            if let Some(value) = mean.value {
                tests.push(json!({
                    "uuid": Uuid::new_v4().to_string(),
                    "seq_num": tests.len() + 1,
                    "tag": format!("{} score", group.title),
                    "group": "Scores",
                    "category": plural(group, mean.workers),
                    "metrics": "nominal = 1",
                    "description": "The weighted geometric mean of the scores of the group, each divided by its nominal score",
                    "less_better": false,
                    "status": "SUCCESS",
                    "scores": [value],
                    "begin": report.started_at,
                    "end": report.finished_at,
                }));
            }
        }
    }
    let node_type = match (&env.container, &env.virtualization) {
        (Some(container), _) => format!("{container} container"),
        (None, Some(hypervisor)) => format!("{hypervisor} VM"),
        (None, None) => "Host".into(),
    };
    let topology = env.cpus_physical.map(|cores| format!("{cores} cores, {} logical CPUs", env.cpus_logical));
    let mut job = json!({
        "uuid": Uuid::new_v4().to_string(),
        "project_name": meta.project,
        "job_title": meta.title.clone().unwrap_or_else(|| format!("pt-bench of {}", env.hostname)),
        "cmdline": meta.cmdline,
        "suite_name": report.version.name,
        "suite_ver": report.version.benchmark,
        "lib_ver": format!("{} {}", report.version.name, report.version.version),
        "product_name": env.os,
        "product_ver": env.kernel,
        "begin": report.started_at,
        "end": report.finished_at,
        "env_nodes": [{
            "uuid": stable_uuid(&env.hostname),
            "name": env.hostname,
            "hostname": env.hostname,
            "node_type": node_type,
            "version": env.os,
            "params": format!("{}, {}", env.cpu_model, env.arch),
            "cpus": env.cpus,
            "cpus_topology": topology,
            "ram_mb": env.memory_bytes >> 20,
        }],
        "tests": tests,
    });
    if let Some(tag) = &meta.regression_tag {
        job["regression_tag"] = json!(tag);
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_becomes_a_job() {
        let report = crate::render::text::tests::sample_report();
        let job = job(&report, &JobMeta { project: "Hardware".into(), cmdline: "pt-bench".into(), ..JobMeta::default() });
        assert_eq!(job["project_name"], "Hardware");
        assert_eq!(job["job_title"], "pt-bench of box");
        assert_eq!((&job["suite_name"], &job["suite_ver"]), (&json!("pt-bench"), &json!("1.0")));
        assert_eq!(job["env_nodes"][0]["node_type"], "KVM VM");
        assert_eq!(job["env_nodes"][0]["ram_mb"], 32768);
        assert_eq!(job["env_nodes"][0]["uuid"], stable_uuid("box"));
        let tests = job["tests"].as_array().unwrap();
        // The two skipped results are not there, the mean of one thread is
        assert_eq!(tests.len(), 4 + 1);
        assert_eq!(tests[0]["tag"], "gzip: gzip -9 of 16 MiB of text");
        assert_eq!((&tests[0]["category"], &tests[1]["category"]), (&json!("1 thread"), &json!("8 threads")));
        assert_eq!(tests[0]["scores"], json!([25.5]));
        assert_eq!((&tests[3]["status"], &tests[3]["errors"]), (&json!("FAILED"), &json!(["broken"])));
        assert!(tests[3].get("scores").is_none());
        assert_eq!((&tests[4]["tag"], &tests[4]["group"], &tests[4]["scores"]), (&json!("CPU score"), &json!("Scores"), &json!([1.275])));
        let numbers: Vec<u64> = tests.iter().map(|t| t["seq_num"].as_u64().unwrap()).collect();
        assert_eq!(numbers, [1, 2, 3, 4, 5]);
    }
}
