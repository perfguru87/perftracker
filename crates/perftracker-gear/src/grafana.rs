//! Links from PerfTracker to Grafana, and the list of comparisons for the filters of its dashboards.
//!
//! A test suite that sends its metrics to Grafana gives each run a name, and adds links with `var-run=<name>`:
//!   - to the job, any link
//!   - to a test, the link `Grafana: this chart by data size`. It opens the chart of this test. Older clients call it
//!     `Grafana chart`
use crate::entity::{comparison, job};
use crate::py::{self, Dict, J};

/// The first name that a test has. The second one is of perftrackerlib before 0.8.0
const CHART_LINKS: [&str; 2] = ["Grafana: this chart by data size", "Grafana chart"];

/// Links of a job or a test: {name: url}
fn links(text: &str) -> Dict {
    match py::loads(if text.is_empty() { "{}" } else { text }.as_bytes()) {
        Ok(J::Dict(d)) => d,
        _ => Dict::default(),
    }
}

/// The parts of a URL: what is before the query, the query without empty values, what is after it
fn split(url: &str) -> (&str, Dict, Option<&str>) {
    let (url, fragment) = url.split_once('#').map_or((url, None), |(u, f)| (u, Some(f)));
    let (base, query) = url.split_once('?').unwrap_or((url, ""));
    let mut ret = Dict::default();
    for (k, v) in form_urlencoded::parse(query.as_bytes()).filter(|(_, v)| !v.is_empty()) {
        ret.set(&k, &*v);
    }
    (base, ret, fragment)
}

/// The run of a job, from its first link that has it
pub fn run(job: &job::Model) -> Option<String> {
    links(job.links.as_deref().unwrap_or("")).0.iter().find_map(|(_, url)| Some(split(&url.to_text()).1.get("var-run")?.to_text()))
}

/// The value of the filter `Comparison`, for example `comparison-2|5cc0b364|c0952dd4`.
///
/// It is a regular expression for the runs. The first part makes it unique: two comparisons can have the same jobs
pub fn comparison_filter(id: i32, jobs: &[job::Model]) -> String {
    let mut runs: Vec<String> = vec![format!("comparison-{id}")];
    for job in jobs {
        let run = run(job);
        if let Some(run) = run.filter(|r| !runs[1..].contains(r)) {
            runs.push(run);
        }
    }
    if runs.len() > 1 { runs.join("|") } else { String::new() }
}

/// The dashboard with the chart of the test, or an empty string
pub fn chart_url(test_links: &str, comparison: &str) -> String {
    if !CHART_LINKS.iter().any(|name| test_links.contains(name)) {
        return String::new(); // most of the tests have no links, and there can be thousands of them
    }
    let links = links(test_links);
    let url = CHART_LINKS.iter().find_map(|name| links.get(name).filter(|url| url.is_true())).map(J::to_text).unwrap_or_default();
    let is_http = url.split_once("://").is_some_and(|(s, _)| s.eq_ignore_ascii_case("http") || s.eq_ignore_ascii_case("https"));
    if !is_http {
        return String::new();
    }
    let (base, mut query, fragment) = split(&url);
    if !comparison.is_empty() {
        query.set("var-comparison", comparison);
    }
    let query = form_urlencoded::Serializer::new(String::new()).extend_pairs(query.0.iter().map(|(k, v)| (k, v.to_text()))).finish();
    // Python keeps '~' and quotes '*', the serializer does the opposite
    let query = query.replace("%7E", "~").replace('*', "%2A");
    let query = if query.is_empty() { query } else { format!("?{query}") };
    format!("{base}{query}{}", fragment.filter(|f| !f.is_empty()).map(|f| format!("#{f}")).unwrap_or_default())
}

/// A comparison in the text format of Prometheus
pub fn comparison_metric(cmp: &comparison::Model, jobs: &[job::Model]) -> String {
    let runs = comparison_filter(cmp.id, jobs);
    if runs.is_empty() {
        return runs;
    }
    // Grafana finds the title with a regular expression that ends at a quote
    let title = format!("#{} {}", cmp.id, cmp.title).replace('\\', "/").replace('"', "'");
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let runs = runs.replace(['\\', '"', '\n'], "");
    format!("perf_comparison{{id=\"{}\",title=\"{title}\",runs=\"{runs}\"}} 1\n", cmp.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chart() {
        let links = r#"{"Grafana chart": "http://g/d/x?orgId=1&empty=&var-run=a b~*#frag"}"#;
        assert_eq!(chart_url(links, ""), "http://g/d/x?orgId=1&var-run=a+b~%2A#frag");
        assert_eq!(chart_url(links, "comparison-1|a"), "http://g/d/x?orgId=1&var-run=a+b~%2A&var-comparison=comparison-1%7Ca#frag");
        assert_eq!(chart_url(r#"{"Grafana chart": "javascript:alert(1)"}"#, ""), "");
        assert_eq!(chart_url(r#"{"Grafana chart": "http://old", "Grafana: this chart by data size": "http://new"}"#, ""), "http://new");
        assert_eq!(chart_url("not json with Grafana chart", ""), "");
    }
}
