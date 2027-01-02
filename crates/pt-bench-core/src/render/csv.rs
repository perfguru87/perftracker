//! The results as a table: a line for every test with every number of workers, and a line for every mean
use std::fmt::Write;

use pt_bench_sdk::models::{Report, Status};

fn field(text: &str) -> String {
    if text.contains([',', '"', '\n']) { format!("\"{}\"", text.replace('"', "\"\"")) } else { text.to_owned() }
}

#[must_use]
pub fn report(report: &Report) -> String {
    let mut out = String::from("group,test,title,unit,workers,status,score,deviation_pct,seconds,message\n");
    for group in &report.groups {
        for test in &group.tests {
            for result in &test.results {
                let status = match result.status {
                    Status::Ok => "ok",
                    Status::Failed => "failed",
                    Status::Skipped => "skipped",
                };
                _ = writeln!(
                    out,
                    "{},{},{},{},{},{status},{},{},{:.3},{}",
                    field(&group.id),
                    field(&test.id),
                    field(&test.title),
                    field(&test.unit),
                    result.workers,
                    result.score.map_or_else(String::new, |s| s.to_string()),
                    result.deviation_pct.map_or_else(String::new, |d| format!("{d:.2}")),
                    result.duration_sec,
                    field(result.message.as_deref().unwrap_or(""))
                );
            }
        }
        for mean in &group.geomeans {
            if let Some(value) = mean.value {
                _ = writeln!(out, "{},geomean,weighted geometric mean,nominal = 1,{},ok,{value},,,", field(&group.id), mean.workers);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_result_is_a_line() {
        let text = report(&crate::render::text::tests::sample_report());
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 1 + 6 + 1);
        assert_eq!(lines[1], "cpu,gzip,gzip -9 of 16 MiB of text,MiB/s,1,ok,25.5,,5.000,");
        assert_eq!(lines[3], "cpu,vector,\"wide vectors, 512 bits\",M ops/s,1,skipped,,,5.000,only newer CPUs have these instructions");
        assert_eq!(lines[6], "cpu,json,parsing of a 64 KiB JSON document,MiB/s,8,failed,,,5.000,broken");
        assert_eq!(lines[7], "cpu,geomean,weighted geometric mean,nominal = 1,1,ok,1.275,,,");
    }
}
