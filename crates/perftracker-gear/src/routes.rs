//! The addresses. They are the same as the Python server (0.5) had, and are checked by the same rules
use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use std::panic::AssertUnwindSafe;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use axum::Router;
use axum::body::Body;
use axum::extract::{ConnectInfo, Request};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use futures_util::FutureExt;
use http::{Method, StatusCode, header};
use toolkit::api::OpenApiRegistry;
use toolkit::api::operation_builder::OperationBuilder;
use toolkit_canonical_errors::ForeignPassthrough;

use crate::app::App;
use crate::error::{Error, Res};
use crate::metrics::Record;
use crate::web::{Cx, Flashes, Req, Resp};
use crate::{admin, dashboards, django, identity, limits, mcp, pages, py, security, views};

/// The parts of the address of a request
#[derive(Debug, Default, Clone)]
pub struct Args {
    /// 0 means all projects
    pub project: i64,
    ids: Vec<String>,
}

impl Args {
    pub fn text(&self, n: usize) -> &str {
        self.ids.get(n).map_or("", String::as_str)
    }
    /// A number that is too big can't be an id of anything
    pub fn id(&self, n: usize) -> i64 {
        self.text(n).parse().unwrap_or(i64::MAX)
    }
}

type Answer = Pin<Box<dyn Future<Output = Res<Resp>> + Send>>;

struct Route {
    /// {v} is a version of the API, {p} a project, {n} a number, {u} a uuid, {a} something like a uuid,
    /// {d} a uid of a dashboard, {t} an identifier of the Global Type System
    path: &'static str,
    /// The operations of the API: (method, summary). A view answers to the other methods on its own
    methods: &'static [(&'static str, &'static str)],
    /// The name of the view in Python, for the metrics
    name: &'static str,
    view: fn(Arc<Cx>, Args) -> Answer,
}

macro_rules! routes {
    ($($path:literal $view:path as $name:literal [$($method:ident $summary:literal),*])*) => {
        &[$(Route {
            path: $path, methods: &[$((stringify!($method), $summary)),*], name: concat!("perftracker.views.", $name),
            view: |cx, args| Box::pin($view(cx, args)),
        }),*]
    };
}

static ROUTES: &[Route] = routes! {
    "/metrics" views::metrics as "metrics" [GET "Metrics of the server for Prometheus"]
    "/metrics/comparisons" views::comparison_metrics as "pt_comparison_metrics" [GET "The latest comparisons, for the filters in Grafana"]
    "/mcp" mcp::mcp as "pt_mcp" [POST "The Model Context Protocol, for AI assistants"]
    "/mcp/server-card" mcp::card as "pt_mcp_card" [GET "The card of the MCP server, for the programs that look for one"]
    "/.well-known/ai-catalog.json" mcp::catalog as "pt_ai_catalog" [GET "The MCP servers of this site"]
    "/favicon.ico" views::favicon as "favicon" [GET "The icon of the site"]

    "/api/v{v}/auth" views::auth as "pt_auth" [GET "Who is signed in", POST "Sign in or sign out"]
    "/api/v{v}/schema/{t}" views::gts_type as "pt_schema_id_json"
        [GET "A type of the uploads or a value of a fixed list. ?bundle=1: with all types that it needs, for any validator of JSON Schema"]
    "/api/v{v}/schema/" views::gts_types as "pt_schema_all_json" [GET "The types of the Global Type System: the uploads, the verdicts, the checks"]
    "/api/v{v}/{p}/project/" views::projects as "pt_project_json" [GET "Projects"]
    "/api/v{v}/{p}/home/" views::home as "pt_home_json" [GET "Nothing, for the old clients"]
    "/api/v{v}/{p}/home/summary/" views::home_summary as "pt_home_summary_json" [GET "What the home page shows"]
    "/api/v{v}/{p}/verdicts/" views::verdicts as "pt_verdicts_json" [GET "What some jobs say about the product, in short"]
    "/api/v{v}/{p}/verdicts/{n}/summary/" views::job_summary as "pt_job_summary_json" [GET "The tests of a job with their answers to each check, and all expectations with what was measured. The number is of the job"]
    "/api/v{v}/{p}/suite/{n}" views::suite as "pt_suite_id_json" [GET "What the runs of a suite say. The number is of any of its jobs"]
    "/api/v{v}/{p}/suite/" views::suites as "pt_suite_all_json" [GET "The suites with the verdicts of their latest main runs"]
    "/api/v{v}/{p}/regression/{n}" views::regression as "pt_regression_id_json" [GET "A regression with its jobs"]
    "/api/v{v}/{p}/regression/" views::regressions as "pt_regression_all_json" [GET "A table of regressions"]
    "/api/v{v}/{p}/comparison/{n}/group/{n}/test/{n}" views::comparison_test as "pt_comparison_test_id_json" [GET "The same test in all jobs of a comparison"]
    "/api/v{v}/{p}/comparison/{n}/group/{n}/test/" views::comparison_tests as "pt_comparison_test_all_json" [GET "Tables of the tests of all jobs of a comparison"]
    "/api/v{v}/{p}/comparison/{n}/group/{n}/section/{n}" views::comparison_tables as "pt_comparison_tables_info_json" [GET "The table of a section of a comparison"]
    "/api/v{v}/{p}/comparison/{n}/tables" views::comparison_tables as "pt_comparison_tables_info_json" [GET "The tables of a comparison"]
    "/api/v{v}/{p}/comparison/{n}/analyze" views::comparison_analyze as "pt_comparison_analyze_json" [POST "Fits curves to series"]
    "/api/v{v}/{p}/comparison/{n}/group/{n}/section/{n}/properties" views::section_properties as "pt_comparison_section_properties"
        [GET "The properties of the charts of a comparison", PUT "Saves the properties of a chart"]
    "/api/v{v}/{p}/comparison/{n}/group/" views::comparison_groups as "pt_comparison_group_all_json" [GET "The groups of the tests of a comparison"]
    "/api/v{v}/{p}/comparison/{n}" views::comparison as "pt_comparison_id_json"
        [GET "A comparison with its jobs", PUT "Replaces a comparison", PATCH "Changes some fields of a comparison", DELETE "Deletes a comparison"]
    "/api/v{v}/{p}/comparison/" views::comparisons as "pt_comparison_all_json" [GET "A table of comparisons", POST "Creates a comparison"]
    "/api/v{v}/{p}/job/{n}/group/{n}/test/{n}" views::job_test as "pt_job_test_id_json" [GET "A test"]
    "/api/v{v}/{p}/job/{n}/group/{n}/test/" views::job_tests as "pt_job_test_all_json" [GET "A table of the tests of a job"]
    "/api/v{v}/{p}/job/{n}/group/{n}/section/{n}" views::job_tables as "pt_job_tables_info_json" [GET "The table of a section of a job"]
    "/api/v{v}/{p}/job/{n}/tables" views::job_tables as "pt_job_tables_info_json" [GET "The tables of a job"]
    "/api/v{v}/{p}/job/{n}/group/" views::job_groups as "pt_job_group_all_json" [GET "The groups of the tests of a job"]
    "/api/v{v}/{p}/job/{n}" views::job as "pt_job_id_json"
        [GET "A job", PUT "Replaces the results of a job", PATCH "Changes some fields of a job, or adds results to the job with this uuid", DELETE "Deletes a job"]
    "/api/v{v}/{p}/job/{n}/log/" views::job_log as "pt_job_test_log_json" [GET "The executed tests of a job, the newest first"]
    "/api/v{v}/{p}/job/{u}/heartbeat" views::job_heartbeat as "pt_job_heartbeat_json" [POST "The status of a running job"]
    "/api/v{v}/{p}/job/{u}/lock" views::job_lock as "pt_job_lock_json"
        [POST "Takes the lock of a host or of a suite for a job, or tells who has it", DELETE "Releases the locks of a job"]
    "/api/v{v}/{p}/job/{n}/stop" views::job_stop as "pt_job_stop_json" [POST "Asks the client of a running job to end it"]
    "/api/v{v}/{p}/job/{n}/pause" views::job_pause as "pt_job_pause_json" [POST "Pauses a running job before its next test"]
    "/api/v{v}/{p}/job/{n}/resume" views::job_resume as "pt_job_resume_json" [POST "Resumes a paused job"]
    "/api/v{v}/{p}/job/{u}/output" views::job_output_append as "pt_job_output_append_json" [POST "Adds to the output of a running job"]
    "/api/v{v}/{p}/job/{n}/output/" views::job_output as "pt_job_output_json" [GET "The output of a job"]
    "/api/v{v}/{p}/job/{n}/configs/" views::job_configs as "pt_job_configs_json" [GET "The configurations of the components of a job, with all their settings"]
    "/api/v{v}/{p}/profiles/" views::profiles as "pt_profiles_json" [GET "?jobs=1,2: what differs between the jobs in the environment, the deployment and the configuration"]
    "/api/v{v}/{p}/job/{n}/usage/" views::job_usage as "pt_job_usage_json" [GET "The load of the environment of a job, from the metrics. ?tests=1,2,3: during these tests, a value for each"]
    "/api/v{v}/{p}/job/{n}/export/" views::job_export as "pt_job_export_json"
        [GET "The sizes of the parts of a job for an export", POST "Begins an export of a job with its logs and metrics"]
    "/api/v{v}/{p}/import/" views::import_job as "pt_import_json" [POST "Begins an import of a job from a file"]
    "/api/v{v}/{p}/transfer/{u}" views::transfer as "pt_transfer_json"
        [GET "The progress of an export or an import", PUT "The next part of the file of an import", POST "Replaces the job that the server has already", DELETE "Cancels an export or an import"]
    "/api/v{v}/{p}/transfer/{u}/file" views::transfer_file as "pt_transfer_file" [GET "The file of an export"]
    "/api/v{v}/{p}/job/{u}" views::job_patch_tests as "pt_job_tests_patch_json" []
    "/api/v{v}/{p}/job/status/" views::job_status as "pt_job_status_json" [GET "What changes while jobs are running"]
    "/api/v{v}/{p}/event/token/" views::event_token as "pt_event_token" [POST "A short-lived token for a page: with it, a browser reads the events about the jobs from the event broker"]
    "/api/v{v}/{p}/job/" views::jobs as "pt_job_all_json" [GET "A table of jobs", POST "Uploads the results of a job"]
    "/api/v{v}/{p}/hw_farm/{n}" views::host as "pt_hwfarm_node_id_json" [GET "A host"]
    "/api/v{v}/{p}/hw_farm/" views::hosts as "pt_hwfarm_node_all_json" [GET "A table of hosts", POST "Registers a host"]
    "/api/v{v}/{p}/hw_lock/{n}" views::lock as "pt_hwfarm_node_lock_id_json" [GET "A lock", PUT "Changes a lock", DELETE "Unlocks the hosts"]
    "/api/v{v}/{p}/hw_lock/timeline/" views::locks_timeline as "pt_hwfarm_locks_timeline_json" [GET "The hosts and their locks of the last days"]
    "/api/v{v}/{p}/hw_lock/" views::locks as "pt_hwfarm_node_lock_all_json" [GET "A table of locks", POST "Locks hosts"]
    "/api/v{v}/{p}/artifact/" views::artifacts as "pt_artifact_meta_all_json" [GET "A list of artifacts"]
    "/api/v{v}/{p}/artifact/{a}" views::artifact as "pt_artifact_meta_id_json"
        [GET "The description of an artifact", POST "Uploads an artifact", PATCH "Changes the description of an artifact", DELETE "Deletes an artifact"]
    "/api/v{v}/{p}/artifact_content/{a}" views::artifact_content as "pt_artifact_content_id" [GET "The file of an artifact"]
    "/api/v{v}/{p}/results/" views::results as "pt_results_json" [GET "All results of some jobs side by side"]
    "/api/v{v}/{p}/dashboard/" views::dashboards as "pt_dashboard_all_json"
        [GET "The dashboards of the test suites in Grafana", POST "Uploads a dashboard"]
    "/api/v{v}/{p}/dashboard/{d}" views::dashboard as "pt_dashboard_uid_json" [GET "A dashboard", DELETE "Deletes a dashboard"]
    "/api/v{v}/{p}/history/" views::history as "pt_history_json" [GET "The scores of some tests in the latest jobs"]
    "/api/v{v}/{p}/chart_settings/" views::chart_settings as "pt_chart_settings_json"
        [GET "How the pages draw the charts, for the user, for a job and for everybody", PATCH "Changes some of these settings"]
    "/api/v{v}/{p}/note/" views::notes as "pt_note_all_json" [GET "A page of notes about suites, jobs and tests", POST "Leaves a note about a suite, a job or a test"]
    "/api/v{v}/{p}/note/{n}" views::note as "pt_note_id_json" [GET "A note", PATCH "Changes the text of a note", DELETE "Deletes a note"]
    "/api/v{v}/{p}/problem/" views::problems as "pt_problem_all_json" [GET "A page of problems", POST "Creates a problem"]
    "/api/v{v}/{p}/problem/{n}" views::problem as "pt_problem_id_json" [GET "A problem", PATCH "Changes some fields of a problem", DELETE "Takes a problem away from the list. Its verdicts are ignored from now on"]

    "/{p}/problem/" pages::problems as "pt_problem_all_html" [GET "The page of problems"]
    "/{p}/home/" pages::home as "pt_home_html" [GET "The home page"]
    "/{p}/suite/{n}" pages::suite as "pt_suite_id_html" [GET "The page of a suite"]
    "/{p}/suite/" pages::suites as "pt_suite_all_html" [GET "The page of suites"]
    "/{p}/job/{n}" pages::job as "pt_job_id_html" [GET "The page of a job, its JSON or its Excel file"]
    "/{p}/job/" pages::jobs as "pt_job_all_html" [GET "The page of jobs", POST "Uploads a file with the results of a job"]
    "/{p}/comparison/{n}" pages::comparison as "pt_comparison_id_html" [GET "The page of a comparison, or its Excel file"]
    "/{p}/comparison/" pages::comparisons as "pt_comparison_all_html" [GET "The page of comparisons"]
    "/{p}/regression/{n}" pages::regression as "pt_regression_id_html" [GET "The page of a regression, or its Excel file"]
    "/{p}/regression/" pages::regressions as "pt_regression_all_html" [GET "The page of regressions"]
    "/{p}/hw_farm/{n}" pages::host as "pt_hwfarm_id_html" [GET "The page of a host"]
    "/{p}/guide/" pages::guide as "pt_guide_html" [GET "How PerfTracker and perftracker-lib work, for newcomers"]
    "/{p}/hw_farm/" pages::hosts as "pt_hwfarm_all_html" [GET "The page of hosts"]

    "/test_endpoint/" pages::endpoint_home as "pt_test_endpoint_home" [GET "A page to test: the simplest one"]
    "/test_endpoint/news/" pages::endpoint_news as "pt_test_endpoint_news" [GET "A page to test: loads the processor"]
    "/test_endpoint/blog/" pages::endpoint_blog as "pt_test_endpoint_blog" [GET "A page to test: has a big answer"]
    "/test_endpoint/contact/" pages::endpoint_contact as "pt_test_endpoint_contact" [GET "A page to test: only one request at a time"]
    "/test_endpoint/about/" pages::endpoint_about as "pt_test_endpoint_about" [GET "A page to test: is slow"]
    "/test_endpoint/empty/" pages::endpoint_empty as "pt_test_endpoint_empty" [GET "A page to test: is empty"]

    "/{p}/artifact_content/{a}" views::artifact_content as "pt_artifact_content_id" [GET "The file of an artifact"]
    "/" views::root as "root" [GET "The home page of the default project"]
    "/redirect/" views::redirect as "pt_redirect" [GET "Goes to the page that the session has"]
};

macro_rules! admin {
    ($($path:literal $view:path as $name:literal)*) => {
        &[$(Route { path: $path, methods: &[], name: concat!("admin:", $name), view: |cx, args| Box::pin($view(cx, args)) }),*]
    };
}

/// The admin site. It is not a part of the API, so it is not in the list of its operations. `{s}` is a name of an app or
/// of a model, `%` in the name of a view is `<app>_<model>`
static ADMIN: &[Route] = admin! {
    "/admin/" admin::index as "index"
    "/admin/login/" admin::login as "login"
    "/admin/logout/" admin::logout as "logout"
    "/admin/password_change/" admin::password_change as "password_change"
    "/admin/password_change/done/" admin::password_change_done as "password_change_done"
    "/admin/auth/user/{n}/password/" admin::user_password as "auth_user_password_change"
    "/admin/{s}/" admin::app_index as "app_list"
    "/admin/{s}/{s}/" admin::change_list as "%_changelist"
    "/admin/{s}/{s}/add/" admin::add as "%_add"
    "/admin/{s}/{s}/{n}/" admin::to_change as "%_change"
    "/admin/{s}/{s}/{n}/change/" admin::change as "%_change"
    "/admin/{s}/{s}/{n}/delete/" admin::delete as "%_delete"
    "/admin/{s}/{s}/{n}/history/" admin::history as "%_history"
};

fn all_routes() -> impl Iterator<Item = &'static Route> {
    ROUTES.iter().chain(ADMIN)
}

/// The name of the view for the metrics. A wrong name of a model must not make a new metric
fn view_name(route: &Route, args: &Args) -> String {
    // The pages have names in urls.py
    let name = match route.name.trim_start_matches("perftracker.views.") {
        "metrics" => "prometheus-django-metrics",
        "favicon" => "favicon",
        "root" => "django.views.generic.base.RedirectView",
        "pt_problem_all_html" => "Problems",
        "pt_home_html" | "pt_test_endpoint_home" => "Home",
        "pt_suite_id_html" | "pt_suite_all_html" => "Suites",
        "pt_job_id_html" | "pt_job_all_html" => "Jobs",
        "pt_comparison_id_html" | "pt_comparison_all_html" => "Comparisons",
        "pt_regression_id_html" | "pt_regression_all_html" => "Regressions",
        "pt_hwfarm_id_html" | "pt_hwfarm_all_html" => "Test Infrastructure",
        "pt_guide_html" => "Guide",
        "pt_test_endpoint_news" => "News",
        "pt_test_endpoint_blog" => "Blog",
        "pt_test_endpoint_contact" => "Contact",
        "pt_test_endpoint_about" => "About",
        "pt_test_endpoint_empty" => "Empty",
        _ => "",
    };
    if !name.is_empty() {
        return name.into();
    }
    match route.name.split_once('%') {
        Some((before, after)) if admin::exists(args.text(0), args.text(1)) => format!("{before}{}_{}{after}", args.text(0), args.text(1)),
        Some(_) => String::new(),
        None => route.name.into(),
    }
}

fn is_name(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

fn is_uuid_like(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

fn is_gts(text: &str) -> bool {
    text.starts_with("gts.") && text.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._~".contains(&b))
}

/// The same as `v\d+.\d+`
fn is_version(text: &str) -> bool {
    let rest = text.trim_start_matches(|c: char| c.is_ascii_digit());
    if rest.is_empty() {
        return text.len() > 2; // any character can be between the numbers
    }
    rest.len() < text.len() && is_number(rest.get(rest.chars().next().map_or(0, char::len_utf8)..).unwrap_or(""))
}

fn find(path: &str) -> Option<(&'static Route, Args)> {
    all_routes().find_map(|route| {
        let mut args = Args::default();
        let (mut pattern, mut parts) = (route.path.split('/'), path.split('/'));
        loop {
            match (pattern.next(), parts.next()) {
                (None, None) => return Some((route, args)),
                (Some("v{v}"), Some(part)) if part.strip_prefix('v').is_some_and(is_version) => {}
                (Some("{p}"), Some(part)) if is_number(part) => args.project = part.parse().unwrap_or(i64::MAX),
                (Some("{n}"), Some(part)) if is_number(part) => args.ids.push(part.into()),
                (Some("{s}"), Some(part)) if is_name(part) => args.ids.push(part.into()),
                (Some("{u}"), Some(part)) if part.len() == 36 && is_uuid_like(part) => args.ids.push(part.into()),
                (Some("{a}"), Some(part)) if is_uuid_like(part) => args.ids.push(part.into()),
                (Some("{t}"), Some(part)) if is_gts(part) => args.ids.push(part.into()),
                (Some("{d}"), Some(part)) if dashboards::is_uid(part) => args.ids.push(part.into()),
                (Some(a), Some(b)) if a == b && !a.contains('{') => {}
                _ => return None,
            }
        }
    })
}

/// The path for axum: the names of the parameters depend only on their places, so the routes have no conflicts
fn axum_path(path: &str) -> String {
    let mut before = "";
    let parts = path.split('/').map(|part| {
        let ret = match part {
            "{s}" => if before == "{s}" { "{model_name}" } else { "{app_label}" }.into(),
            "{n}" if before == "{s}" => "{object_id}".into(),
            "v{v}" => "{api_ver}".into(),
            "{p}" => "{project_id}".into(),
            _ if part.starts_with('{') => format!("{{{before}_id}}"),
            _ => part.to_owned(),
        };
        before = part;
        ret
    });
    parts.collect::<Vec<_>>().join("/")
}

/// All operations of the REST API: the method, the address and what it does
pub fn api_operations() -> impl Iterator<Item = (&'static str, String, &'static str)> {
    let is_api = |route: &&Route| route.path.starts_with("/api/");
    ROUTES.iter().filter(is_api).flat_map(|route| {
        let path = axum_path(route.path).replace("{api_ver}", "v1.0");
        route.methods.iter().map(move |(method, summary)| (*method, path.clone(), *summary))
    })
}

/// The methods that this address of the REST API knows, nothing if there is no such address
pub fn api_methods(path: &str) -> Vec<&'static str> {
    let Some((route, _)) = find(path).filter(|(route, _)| route.path.starts_with("/api/")) else { return vec![] };
    // Two routes can have the same address in the list, one is for a number and the other one for a uuid
    let same = axum_path(route.path);
    ROUTES.iter().filter(|r| axum_path(r.path) == same).flat_map(|r| r.methods.iter().map(|m| m.0)).collect()
}

/// The addresses of the login and of the users, which a server without users does not have
fn is_for_users(path: &str) -> bool {
    path.starts_with("/api/") && path.ends_with("/auth")
        || ["/admin/login/", "/admin/logout/", "/admin/password_change/", "/admin/auth/"].iter().any(|p| path.starts_with(p))
}

/// These work without a user when the anonymous access is off
fn is_open(path: &str) -> bool {
    ["/metrics", "/admin/", "/mcp/server-card", "/.well-known/"].iter().any(|p| path.starts_with(p))
}

pub fn register(mut router: Router, openapi: &dyn OpenApiRegistry, app: Arc<App>) -> Router {
    let mut paths: BTreeMap<String, Vec<(&str, &str, &str)>> = BTreeMap::new();
    for route in all_routes() {
        let path = axum_path(route.path);
        let methods = paths.entry(path.clone()).or_default();
        if is_for_users(route.path) && !app.has_users() {
            continue; // the page 404, and nothing in the list of the operations
        }
        methods.extend(route.methods.iter().map(|(m, s)| (*m, *s, route.name)));
        if let Some(short) = path.strip_suffix('/').filter(|p| !p.is_empty()) {
            paths.entry(short.to_owned()).or_default(); // a redirect to the path with the slash
        }
    }
    for (path, operations) in paths {
        let app = app.clone();
        let handler = move |request: Request| handle(app.clone(), request);
        for (n, (method, summary, name)) in operations.iter().enumerate() {
            let builder = match *method {
                "GET" => OperationBuilder::get(&path),
                "POST" => OperationBuilder::post(&path),
                "PUT" => OperationBuilder::put(&path),
                "PATCH" => OperationBuilder::patch(&path),
                _ => OperationBuilder::delete(&path),
            };
            let tag = path.split('/').filter(|p| !p.starts_with('{')).nth(if path.starts_with("/api") { 2 } else { 1 }).unwrap_or("");
            let mut builder = builder
                .operation_id(format!("perftracker.{}.{}.{n}", name.rsplit('.').next().unwrap_or(""), method.to_lowercase()))
                .summary(*summary)
                .tag(format!("PerfTracker {}{tag}", if path.starts_with("/api") { "API: " } else { "pages: " }))
                // This gear checks the user on its own, see identity.rs: a browser has a session of Django, not a token
                .anonymous()
                .handler(handler.clone())
                .text_response(StatusCode::OK, "OK", if path.starts_with("/api") { "application/json" } else { "text/html" });
            for param in path.split('/').filter_map(|p| p.strip_prefix('{')?.strip_suffix('}')) {
                builder = builder.path_param(param, param.replace('_', " "));
            }
            // It only describes the operation. The route is common for all methods: a view answers to the wrong ones too
            _ = builder.register(Router::<()>::new(), openapi);
        }
        router = router.route(&path, axum::routing::any(handler));
    }

    let static_app = app.clone();
    let files = tower_http::services::ServeDir::new(&app.config.static_dir).append_index_html_on_directories(false);
    router = router.route(
        "/static/{*path}",
        axum::routing::get(move |request: Request| {
            let (files, app) = (files.clone(), static_app.clone());
            async move {
                use tower::ServiceExt;
                if check_host(&app, request.headers(), request.uri()).is_err() {
                    return StatusCode::BAD_REQUEST.into_response();
                }
                let path = request.uri().path().strip_prefix("/static").unwrap_or("/").to_owned();
                let (mut parts, body) = request.into_parts();
                parts.uri = path.parse().unwrap_or_default();
                match files.oneshot(Request::from_parts(parts, body)).await {
                    Ok(answer) => {
                        let mut answer = answer.map(axum::body::Body::new);
                        answer.extensions_mut().insert(ForeignPassthrough);
                        answer
                    }
                    Err(e) => match e {},
                }
            }
        }),
    );
    // The page 404 for all other addresses
    let handler = {
        let app = app.clone();
        move |request: Request| handle(app.clone(), request)
    };
    router = router.fallback(handler);
    _ = OperationBuilder::get("/static/{*path}")
        .operation_id("perftracker.static")
        .summary("Styles, scripts and pictures of the pages")
        .tag("PerfTracker pages: static")
        .anonymous()
        .handler(|| async {})
        .text_response(StatusCode::OK, "A file", "application/octet-stream")
        .register(Router::<()>::new(), openapi);
    router
}

/// `Host`, or the authority of HTTP/2
fn check_host(app: &App, headers: &http::HeaderMap, uri: &http::Uri) -> Res<()> {
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok()).or_else(|| uri.authority().map(http::uri::Authority::as_str));
    security::check_host(host.unwrap_or(""), &app.allowed_hosts).map_err(Error::Suspicious)
}

async fn handle(app: Arc<App>, request: Request) -> Response {
    let begin = Instant::now();
    let (parts, body) = request.into_parts();
    let path = percent(parts.uri.path());
    let raw_query = parts.uri.query().unwrap_or("").to_owned();
    let method = parts.method.clone();

    let request_bytes = parts.headers.get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()?.parse().ok()).unwrap_or(0);
    let ajax = parts.headers.get("x-requested-with").is_some_and(|v| v == "XMLHttpRequest");
    let host = check_host(&app, &parts.headers, &parts.uri);
    let is_allowed = host.is_ok();
    let (name, resp) = match find(&path) {
        _ if !is_allowed => (String::new(), host.map(|()| Resp::text(400, ""))),
        None => {
            let with_slash = format!("{path}/");
            if find(&with_slash).is_some() && matches!(method, Method::GET | Method::HEAD) {
                let query = if raw_query.is_empty() { String::new() } else { format!("?{raw_query}") };
                (String::new(), Ok(Resp::redirect(301, &format!("{with_slash}{query}"))))
            } else {
                (String::new(), Err(Error::Http404))
            }
        }
        Some(_) if is_for_users(&path) && !app.has_users() => (String::new(), Err(Error::Http404)),
        Some((route, args)) => {
            let query = form_urlencoded::parse(raw_query.as_bytes()).into_owned().collect();
            // The body of an answer to HEAD is dropped by the server
            let method = if method == Method::HEAD { Method::GET } else { method.clone() };
            let address = address(&parts);
            let req = Req { method, path: path.clone(), raw_query, query, headers: parts.headers, body: Bytes::new(), address };
            (view_name(route, &args), run(&app, route, args, req, body).await)
        }
    };
    let resp = resp.unwrap_or_else(|e| error_page(&app, &method, &path, e));
    app.metrics.add(&Record {
        view: &name,
        method: method.as_str(),
        ajax,
        request_bytes,
        status: resp.status.as_u16(),
        response_bytes: resp.size,
        exception: resp.exception.filter(|_| !name.is_empty()),
        template: resp.template,
        time: begin.elapsed(),
    });

    let mut answer = Response::new(resp.body.into_inner());
    *answer.status_mut() = resp.status;
    *answer.headers_mut() = resp.headers;
    let headers = answer.headers_mut();
    for (name, value) in [
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "same-origin"),
        (header::X_FRAME_OPTIONS, "DENY"),
        (http::HeaderName::from_static("cross-origin-opener-policy"), "same-origin"),
    ] {
        headers.entry(name).or_insert(http::HeaderValue::from_static(value));
    }
    // The clients know the errors of PerfTracker, so the gateway must not replace them with its own ones
    answer.extensions_mut().insert(ForeignPassthrough);
    answer
}

fn percent(path: &str) -> String {
    // '+' is not a space in a path
    form_urlencoded::parse(path.replace('+', "%2B").replace('&', "%26").replace('=', "%3D").as_bytes())
        .next()
        .map_or_else(String::new, |(k, _)| k.into_owned())
}

/// The address of the client. nginx tells it in a header, which counts only from a local network. Docker shows all clients of
/// a published port as local ones, so without nginx the header can be false there
fn address(parts: &http::request::Parts) -> String {
    let peer = parts.extensions.get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip().to_canonical());
    let is_proxy = peer.is_none_or(|ip| match ip {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local(),
    });
    let told = parts.headers.get("x-real-ip").and_then(|v| v.to_str().ok()?.trim().parse::<IpAddr>().ok());
    told.filter(|_| is_proxy).or(peer).map_or_else(String::new, |ip| ip.to_string())
}

/// The biggest answer that `call` reads, in bytes. A file can be much bigger
const MAX_CALL: usize = 64 << 20;

/// Sends a request to the API from inside of the server, with the credentials of the request that is running. It is checked in the
/// same way as a request from outside. Returns the status and the JSON of the answer, or its text
pub async fn call(
    cx: &Cx,
    method: Method,
    path: &str,
    query: Vec<(String, String)>,
    body: Option<serde_json::Value>,
) -> Res<(u16, serde_json::Value)> {
    let Some((route, args)) = find(path) else { return Err(Error::Internal(anyhow::anyhow!("no such address: {path}"))) };
    let mut headers = http::HeaderMap::new();
    for name in [header::AUTHORIZATION, header::COOKIE, header::HOST, header::ORIGIN] {
        for value in cx.req.headers.get_all(&name) {
            headers.append(name.clone(), value.clone());
        }
    }
    headers.insert(header::CONTENT_TYPE, http::HeaderValue::from_static("application/json"));
    let req = Req {
        method: method.clone(),
        path: path.to_owned(),
        raw_query: String::new(),
        query,
        headers,
        body: body.map_or_else(Bytes::new, |b| b.to_string().into()),
        address: cx.req.address.clone(),
    };
    let answer = async {
        let who = identity::identify(&cx.app, &req, false).await?;
        let inner = Cx {
            app: cx.app.clone(),
            req,
            user: who.user,
            scope: who.scope,
            tenant: who.tenant,
            flashes: Mutex::default(),
            cookies: Mutex::default(),
        };
        (route.view)(Arc::new(inner), args).await
    };
    let resp = match answer.await {
        Err(Error::Http404) => return Ok((404, serde_json::Value::Null)),
        Err(Error::Suspicious(why) | Error::Value(why) | Error::Validation(why)) => return Ok((400, why.into())),
        answer => answer.unwrap_or_else(|e| error_page(&cx.app, &method, path, e)),
    };
    let status = resp.status.as_u16();
    let Ok(body) = axum::body::to_bytes(resp.body.into_inner(), MAX_CALL).await else {
        return Ok((413, "The answer is too big, or it was interrupted".into()));
    };
    let value = serde_json::from_slice(&body).unwrap_or_else(|_| String::from_utf8_lossy(&body).into_owned().into());
    Ok((status, value))
}

async fn run(app: &Arc<App>, route: &Route, args: Args, mut req: Req, body: Body) -> Res<Resp> {
    let is_auth = route.path.ends_with("/auth");
    let who = match identity::identify(app, &req, is_open(route.path) || is_auth).await {
        Ok(who) => who,
        Err(e) => {
            limits::skip(body).await;
            return Err(e);
        }
    };
    // Only a name and a password. The gateway has a limit for the others
    let max = if is_auth || route.path == "/admin/login/" { limits::SMALL_BODY } else { usize::MAX };
    let (body, _permit) = app.bodies.read(body, max).await?;
    req.body = body;
    let list = req.cookie(django::FLASH_COOKIE).map_or_else(Vec::new, |c| django::read_flashes(&app.config.secret_key, &c));
    let cx = Arc::new(Cx {
        app: app.clone(),
        req,
        user: who.user,
        scope: who.scope,
        tenant: who.tenant,
        flashes: Mutex::new(Flashes { list, changed: false }),
        cookies: Mutex::default(),
    });
    let ret = AssertUnwindSafe((route.view)(cx.clone(), args)).catch_unwind().await;
    let mut resp = match ret {
        Ok(ret) => ret.unwrap_or_else(|e| error_page(app, &cx.req.method, &cx.req.path, e)),
        Err(_) => error_page(app, &cx.req.method, &cx.req.path, Error::Internal(anyhow::anyhow!("panic in {}", route.name))),
    };
    let flashes = cx.flashes.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if flashes.changed {
        cx.set_cookie(django::flash_cookie(&app.config.secret_key, &flashes.list));
    }
    let secure = if security::is_https(&app.trusted_origins, &cx.req) { "; Secure" } else { "" };
    for cookie in cx.cookies.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter() {
        if let Ok(value) = http::HeaderValue::from_str(&format!("{cookie}{secure}")) {
            resp.headers.append(header::SET_COOKIE, value);
        }
    }
    Ok(resp)
}

/// The answers of Django to the exceptions that a view does not handle
fn error_page(app: &App, method: &Method, path: &str, error: Error) -> Resp {
    let bad = || {
        Resp::text(
            400,
            "\n<!doctype html>\n<html lang=\"en\">\n<head>\n  <title>Bad Request (400)</title>\n</head>\n<body>\n  <h1>Bad Request (400)</h1><p></p>\n</body>\n</html>\n",
        )
    };
    let exception = match error {
        Error::Resp(_) => None,
        Error::Http404 => Some("Http404"),
        Error::Denied(_) => Some("PermissionDenied"),
        Error::Suspicious(_) => Some("SuspiciousOperation"),
        Error::Value(_) => Some("ValueError"),
        Error::Validation(_) => Some("ValidationError"),
        Error::Data(_) => Some("DataError"),
        Error::Internal(_) => Some("InternalError"),
    };
    let mut ret = match error {
        Error::Resp(resp) => *resp,
        Error::Http404 => pages::not_found(app),
        Error::Denied(why) => {
            tracing::warn!(%method, path, "{why}");
            Resp::message(403, "It is not allowed")
        }
        Error::Internal(e) => {
            tracing::error!(%method, path, "{e:?}");
            Resp::text(
                500,
                "\n<!doctype html>\n<html lang=\"en\">\n<head>\n  <title>Server Error (500)</title>\n</head>\n<body>\n  <h1>Server Error (500)</h1><p></p>\n</body>\n</html>\n",
            )
        }
        Error::Suspicious(e) | Error::Value(e) | Error::Validation(e) | Error::Data(e) => {
            tracing::warn!(%method, path = py::cut(path, 200), "{e}");
            bad()
        }
    };
    ret.exception = ret.exception.or(exception);
    ret
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(path: &str) -> &'static str {
        find(path).map_or("", |(r, _)| r.name.rsplit('.').next().unwrap())
    }

    #[test]
    fn addresses_of_the_users() {
        for path in [
            "/api/v1.0/auth",
            "/admin/login/",
            "/admin/logout/",
            "/admin/password_change/done/",
            "/admin/auth/",
            "/admin/auth/user/1/change/",
        ] {
            assert!(is_for_users(path) && find(path).is_some(), "{path}");
        }
        for path in ["/admin/", "/admin/perftracker/projectmodel/", "/api/v1.0/1/job/", "/1/job/"] {
            assert!(!is_for_users(path), "{path}");
        }
    }

    #[test]
    fn addresses() {
        for (path, expected) in [
            ("/", "root"),
            ("/api/v1.0/1/job/12", "pt_job_id_json"),
            ("/api/v1.0/1/job/5cc0b364-c095-11ee-8dd4-0242ac120002", "pt_job_tests_patch_json"),
            ("/api/v1.0/1/job/5cc0b364-c095-11ee-8dd4-0242ac120002/output", "pt_job_output_append_json"),
            ("/api/v1.0/1/job/12/output/", "pt_job_output_json"),
            ("/api/v1.0/1/job/12/usage/", "pt_job_usage_json"),
            ("/api/v1.0/1/job/12/configs/", "pt_job_configs_json"),
            ("/api/v1.0/1/profiles/", "pt_profiles_json"),
            ("/api/v1.0/1/job/status/", "pt_job_status_json"),
            ("/api/v1.0/1/event/token/", "pt_event_token"),
            ("/api/v1.0/1/job/12/output", ""),
            ("/api/v1.0/x/job/", ""),
            ("/api/1.0/1/job/", ""),
            ("/api/v1/1/job/", ""),
            ("/api/v10.12/0/job/", "pt_job_all_json"),
            ("/1/job/", "pt_job_all_html"),
            ("/1/job", ""),
            ("/-1/job/", ""),
        ] {
            assert_eq!(name(path), expected, "{path}");
        }
        let (_, args) = find("/api/v1.0/7/comparison/1/group/2/test/3").unwrap();
        assert_eq!((args.project, args.id(0), args.id(1), args.id(2)), (7, 1, 2, 3));
        assert_eq!((name("/admin/"), name("/admin/login/"), name("/admin/perftracker/")), ("admin:index", "admin:login", "admin:app_list"));
        let (route, args) = find("/admin/perftracker/jobmodel/5/change/").unwrap();
        assert_eq!((view_name(route, &args).as_str(), args.id(2)), ("admin:perftracker_jobmodel_change", 5));
        let (route, args) = find("/admin/perftracker/nope/").unwrap();
        assert_eq!(view_name(route, &args), "");
        assert!(find("/admin/perftracker/jobmodel/x/change/").is_none());
        assert_eq!(find("/1/job/99999999999999999999").unwrap().1.id(0), i64::MAX);
    }

    #[test]
    fn operations_of_the_api() {
        for (method, path, _) in api_operations() {
            // The numbers and the names that the address needs
            let real: Vec<_> = path
                .split('/')
                .map(|part| match part {
                    "{artifact_id}" | "{artifact_content_id}" | "{transfer_id}" => "5cc0b364-c095-11ee-8dd4-0242ac120002",
                    "{schema_id}" => "gts.pt.perftracker.core.job.v0~",
                    _ if part.starts_with('{') => "1",
                    _ => part,
                })
                .collect();
            let real = real.join("/");
            let for_uuid = real.replace("/job/1/", "/job/5cc0b364-c095-11ee-8dd4-0242ac120002/");
            assert!(api_methods(&real).contains(&method) || api_methods(&for_uuid).contains(&method), "{method} {path}");
        }
        assert!(api_methods("/api/v1.0/1/job/5cc0b364-c095-11ee-8dd4-0242ac120002").contains(&"PATCH"));
        assert!(api_methods("/metrics").is_empty() && api_methods("/admin/").is_empty() && api_methods("/1/job/").is_empty());
    }

    #[test]
    fn axum_has_no_conflicts() {
        let mut router = Router::<()>::new();
        let paths: std::collections::BTreeSet<_> = all_routes().map(|r| axum_path(r.path)).collect();
        for path in paths {
            router = router.route(&path, axum::routing::any(|| async {}));
        }
    }
}
