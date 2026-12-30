//! Every test has its own database and its own server: a real process that gets requests over HTTP.
//!
//! The database is a file of `SQLite`. With `TEST_POSTGRES=postgres://user:password@host:port` it is a database of that
//! server, and the user must have the right to create databases. In both cases it is a copy of one with all migrations.
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use sea_orm::{ConnectOptions, ConnectionTrait, Database, DatabaseConnection, DbBackend, Statement};
pub use serde_json::{Value, json};
use tokio::runtime::Runtime;

pub const SCRIPT: &str = "</script><script>alert(1)</script>";
pub const PASSWORD: &str = "x";
/// PBKDF2 of [`PASSWORD`] with one iteration: a real hash takes too long
const HASH: &str = "pbkdf2_sha256$1$salt$mf2Nwi7lNl0wGAk8dwMtXJCbBfOomtPiYJ5w6XcT2us=";
const BINARY: &str = env!("CARGO_BIN_EXE_perftracker-server");
const CONFIG: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../config/perftracker.yaml");
const MODELS: &str = include_str!("../../../perftracker-gear/src/models.json");
const GEAR: &str = "APP__GEARS__PERFTRACKER__CONFIG__";

static RUNTIME: LazyLock<Runtime> = LazyLock::new(|| Runtime::new().unwrap());
static HTTP: LazyLock<reqwest::blocking::Client> = LazyLock::new(|| {
    let none = reqwest::redirect::Policy::none();
    reqwest::blocking::Client::builder().redirect(none).no_proxy().timeout(Duration::from_secs(60)).build().unwrap()
});
static NUMBER: AtomicU32 = AtomicU32::new(0);
static TEMPLATE: LazyLock<Place> = LazyLock::new(|| {
    let place = Place::new("template");
    place.create(None);
    let done = place.command(Path::new("/nonexistent"), &[]).arg("migrate").output().unwrap();
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    place
});

pub fn postgres() -> Option<String> {
    std::env::var("TEST_POSTGRES").ok().filter(|url| !url.is_empty())
}

pub fn uuid() -> String {
    uuid::Uuid::new_v4().to_string()
}

pub fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// The time some seconds from now
pub fn time(seconds: i64) -> String {
    (chrono::Utc::now() + chrono::Duration::seconds(seconds)).format("%Y-%m-%d %H:%M:%S%.6f+00:00").to_string()
}

/// 1 and 1.0 are the same number
fn plain(value: Value) -> Value {
    match value {
        Value::Number(n) => n.as_f64().filter(|f| f.fract() == 0.0 && f.abs() < 1e15).map_or(Value::Number(n), |f| json!(f as i64)),
        Value::Array(a) => a.into_iter().map(plain).collect(),
        Value::Object(o) => o.into_iter().map(|(k, v)| (k, plain(v))).collect(),
        other => other,
    }
}

#[track_caller]
pub fn same(left: Value, right: Value, what: &str) {
    let (left, right) = (plain(left), plain(right));
    assert!(left == right, "{what}\n     got: {left}\nexpected: {right}");
}

/// `eq!(anything, [1, "a", {"b": null}])`: the right side is JSON
macro_rules! eq {
    ($left:expr, $($right:tt)+) => {
        crate::common::same(serde_json::json!($left), serde_json::json!($($right)+), stringify!($left))
    };
}
pub(crate) use eq;

/// The values of some keys: `pick(&job, "id title")`
pub fn pick(object: &Value, keys: &str) -> Value {
    keys.split_whitespace().map(|k| object[k].clone()).collect()
}

/// One key of every object of a list
pub fn each(list: &Value, key: &str) -> Value {
    list.as_array().unwrap_or_else(|| panic!("not a list: {list}")).iter().map(|o| o[key].clone()).collect()
}

/// The only element of a list
#[track_caller]
pub fn only(list: &Value) -> &Value {
    match list.as_array().map(Vec::as_slice) {
        Some([one]) => one,
        _ => panic!("one element is expected: {list}"),
    }
}

/// The first object with more fields
pub fn merge(first: Value, second: Value) -> Value {
    let (Value::Object(mut a), Value::Object(b)) = (first, second) else { panic!("two objects are expected") };
    a.extend(b);
    a.into()
}

/// All matches of a regular expression: the group, or an array if there are several
pub fn find(pattern: &str, text: &str) -> Vec<Vec<String>> {
    let re = regex::RegexBuilder::new(pattern).dot_matches_new_line(true).build().unwrap();
    let groups = |c: regex::Captures| c.iter().skip(1).map(|m| m.map_or(String::new(), |m| m.as_str().to_owned())).collect();
    re.captures_iter(text).map(groups).collect()
}

pub fn find1(pattern: &str, text: &str) -> Vec<String> {
    find(pattern, text).into_iter().map(|mut m| m.remove(0)).collect()
}

/// Where a database is
struct Place {
    name: String,
    home: tempfile::TempDir,
}

impl Place {
    fn new(kind: &str) -> Place {
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        Place { name: format!("pt_{kind}_{}_{number}", std::process::id()), home: tempfile::tempdir().unwrap() }
    }
    fn file(&self) -> PathBuf {
        self.home.path().join("db.sqlite3")
    }
    fn create(&self, from: Option<&Place>) {
        match (postgres(), from) {
            (Some(url), _) => {
                let template = from.map_or(String::new(), |p| format!(" TEMPLATE {}", p.name));
                admin(&url, &format!("CREATE DATABASE {}{template}", self.name));
            }
            (None, Some(from)) => drop(std::fs::copy(from.file(), self.file()).unwrap()),
            (None, None) => {}
        }
    }
    fn connect(&self) -> DatabaseConnection {
        let url = postgres().map_or_else(|| format!("sqlite://{}", self.file().display()), |url| format!("{url}/{}", self.name));
        let mut options = ConnectOptions::new(url);
        options
            .max_connections(2)
            .sqlx_logging(false)
            .map_sqlx_sqlite_opts(|o| o.busy_timeout(Duration::from_secs(30)).foreign_keys(false));
        RUNTIME.block_on(Database::connect(options)).unwrap()
    }
    fn command(&self, artifacts: &Path, env: &[(&str, &str)]) -> Command {
        let home = self.home.path();
        let mut c = Command::new(BINARY);
        c.env_clear().envs(std::env::vars().filter(|(k, _)| ["PATH", "HOME", "TMPDIR", "SSL_CERT_FILE"].contains(&k.as_str())));
        c.env("PERFTRACKER_CONFIG", CONFIG)
            .env("SECRET_KEY", "the-key-of-the-tests")
            .env("ALLOWED_HOSTS", "testserver, .example.com, 127.0.0.1")
            // Most tests are about what a user may do. The default is in `single_user.rs`
            .env("USERS", "true");
        c.env("APP__SERVER__HOME_DIR", home.join("var")).env("ARTIFACTS_DIR", artifacts).env("DB_PASSWORD", "-");
        c.env("STATIC_DIR", concat!(env!("CARGO_MANIFEST_DIR"), "/../../static"));
        c.env(format!("{GEAR}REGRESSION_CACHE_SEC"), "0");
        if let Some(url) = postgres() {
            let parts = &find(r"^postgres(?:ql)?://([^:]+):([^@]*)@([^:/]+):(\d+)$", &url)[0];
            let names = ["DB_USER", "DB_PASSWORD", "DB_HOST", "DB_PORT"];
            c.envs(names.iter().zip(parts)).env("DB_NAME", &self.name);
        } else {
            c.env("DATABASE_FILE", self.file());
        }
        for (key, value) in env {
            // A setting of the gear, or a variable as it is
            let key = if key.chars().next().unwrap().is_lowercase() { format!("{GEAR}{}", key.to_uppercase()) } else { (*key).to_owned() };
            c.env(key, value);
        }
        c
    }
}

fn admin(url: &str, sql: &str) {
    RUNTIME.block_on(async {
        let mut options = ConnectOptions::new(format!("{url}/postgres"));
        options.max_connections(1).sqlx_logging(false);
        let db = Database::connect(options).await.unwrap();
        // Another copy of the template can be in progress
        for n in 0.. {
            match db.execute_unprepared(sql).await {
                Ok(_) => break,
                Err(e) if n > 100 => panic!("{sql}: {e}"),
                Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
            }
        }
        db.close().await.unwrap();
    });
}

pub struct R {
    pub status: u16,
    pub headers: reqwest::header::HeaderMap,
    /// None: the server has broken the answer off
    pub body: Option<Vec<u8>>,
    pub request: String,
}

impl R {
    pub fn header(&self, name: &str) -> &str {
        self.headers.get(name).map_or("", |v| v.to_str().unwrap())
    }
    pub fn bytes(&self) -> &[u8] {
        self.body.as_deref().expect("the whole answer")
    }
    pub fn text(&self) -> String {
        String::from_utf8_lossy(self.bytes()).into_owned()
    }
    #[track_caller]
    pub fn is(self, status: u16) -> R {
        assert_eq!(self.status, status, "{}: {}", self.request, self.text().chars().take(1500).collect::<String>());
        self
    }
    #[track_caller]
    pub fn ok(self) -> R {
        self.is(200)
    }
    #[track_caller]
    pub fn json(&self) -> Value {
        serde_json::from_slice(self.bytes()).unwrap_or_else(|_| panic!("{}: {} {}", self.request, self.status, self.text()))
    }
    #[track_caller]
    pub fn has(self, text: &str) -> R {
        let page = self.text();
        assert!(page.contains(text), "{}: there is no '{text}': {}", self.request, page.chars().take(5000).collect::<String>());
        self
    }
    #[track_caller]
    pub fn hasnt(self, text: &str) -> R {
        assert!(!self.text().contains(text), "{}: there is '{text}'", self.request);
        self
    }
}

pub enum Body {
    Nothing,
    Json(Value),
    Raw(Vec<u8>, &'static str),
    Form(Vec<(String, String)>),
    /// (field, file name, data)
    File(Vec<(String, String)>, Option<(&'static str, String, Vec<u8>)>),
}

impl From<Value> for Body {
    fn from(v: Value) -> Self {
        Body::Json(v)
    }
}

impl From<()> for Body {
    fn from((): ()) -> Self {
        Body::Nothing
    }
}

/// It is sent as JSON, but it can be anything
impl From<&str> for Body {
    fn from(v: &str) -> Self {
        Body::Raw(v.into(), "application/json")
    }
}

impl From<&[u8]> for Body {
    fn from(v: &[u8]) -> Self {
        Body::Raw(v.into(), "application/json")
    }
}

/// A browser, or a client of the API
pub struct Web {
    pub base: String,
    pub api: String,
    pub url: String,
    pub cookies: Mutex<BTreeMap<String, String>>,
    pub headers: Vec<(&'static str, String)>,
    /// It sends the forms as the pages do
    pub is_csrf_ok: bool,
}

impl Web {
    /// The path is relative to the API of the project, "~/job/" to its pages, and "!/admin/" to the root of the site
    pub fn send(&self, method: &str, path: &str, body: impl Into<Body>) -> R {
        let path = match (path.strip_prefix('~'), path.strip_prefix('!')) {
            (Some(page), _) => format!("{}{page}", self.url),
            (_, Some(path)) => path.to_owned(),
            _ => format!("{}{path}", self.api),
        };
        let method = method.to_uppercase();
        let request = format!("{method} {path}");
        let mut r = HTTP.request(method.parse().unwrap(), format!("{}{path}", self.base));
        let mut cookies = self.cookies.lock().unwrap().clone();
        for (name, value) in &self.headers {
            r = r.header(*name, value);
        }
        if method == "POST" && path.starts_with("/admin/") && self.is_csrf_ok {
            let token = cookies.entry("csrftoken".into()).or_insert_with(|| "a".repeat(32)).clone();
            r = r.header("X-CSRFToken", token);
        }
        if !cookies.is_empty() {
            r = r.header("Cookie", cookies.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; "));
        }
        r = match body.into() {
            Body::Nothing => r,
            Body::Json(v) => r.header("Content-Type", "application/json").body(v.to_string()),
            Body::Raw(v, "") => r.body(v),
            Body::Raw(v, kind) => r.header("Content-Type", kind).body(v),
            Body::Form(fields) => {
                let text = fields.iter().map(|(k, v)| format!("{}={}", encode(k), encode(v))).collect::<Vec<_>>().join("&");
                r.header("Content-Type", "application/x-www-form-urlencoded").body(text)
            }
            Body::File(fields, file) => {
                let mut form = reqwest::blocking::multipart::Form::new();
                for (k, v) in fields {
                    form = form.text(k, v);
                }
                if let Some((field, name, data)) = file {
                    form = form.part(field, reqwest::blocking::multipart::Part::bytes(data).file_name(name));
                }
                r.multipart(form)
            }
        };
        let answer = r.send().unwrap_or_else(|e| panic!("{request}: {e:?}"));
        for cookie in answer.headers().get_all("set-cookie") {
            let (name, value) = cookie.to_str().unwrap().split(';').next().unwrap().split_once('=').unwrap();
            if value.is_empty() || value == "\"\"" {
                self.cookies.lock().unwrap().remove(name);
            } else {
                self.cookies.lock().unwrap().insert(name.into(), value.into());
            }
        }
        R { status: answer.status().as_u16(), headers: answer.headers().clone(), body: answer.bytes().ok().map(Into::into), request }
    }
    /// An answer that has no end
    pub fn open(&self, path: &str) -> reqwest::blocking::Response {
        let path = path.strip_prefix('!').map_or_else(|| format!("{}{path}", self.api), str::to_owned);
        let headers = self.headers.iter().fold(HTTP.get(format!("{}{path}", self.base)), |r, (name, value)| r.header(*name, value));
        headers.send().unwrap()
    }
    pub fn get(&self, path: &str) -> R {
        self.send("GET", path, ())
    }
    pub fn post(&self, path: &str, body: impl Into<Body>) -> R {
        self.send("POST", path, body)
    }
    pub fn put(&self, path: &str, body: impl Into<Body>) -> R {
        self.send("PUT", path, body)
    }
    pub fn patch(&self, path: &str, body: impl Into<Body>) -> R {
        self.send("PATCH", path, body)
    }
    pub fn delete(&self, path: &str) -> R {
        self.send("DELETE", path, ())
    }
    pub fn form(&self, path: &str, fields: &[(&str, &str)]) -> R {
        self.post(path, Body::Form(fields.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect()))
    }
    #[track_caller]
    pub fn json(&self, path: &str) -> Value {
        self.get(path).ok().json()
    }
    /// What a table of the pages shows
    #[track_caller]
    pub fn rows(&self, path: &str) -> Value {
        self.json(path)["data"].clone()
    }
    /// All these requests have the same status
    #[track_caller]
    pub fn all(&self, status: u16, method: &str, path: &str, bodies: impl IntoIterator<Item = Value>) {
        for body in bodies {
            let shown = body.to_string();
            let r = self.send(method, path, body);
            assert_eq!(r.status, status, "{} {shown}: {}", r.request, r.text());
        }
    }
    pub fn sign_in(&self, name: &str, password: &str) -> R {
        use base64::Engine;
        let encode = |text: &str| base64::prelude::BASE64_STANDARD.encode(text);
        self.post("!/api/v1.0/auth", json!({"action": "login", "encoded_email": encode(name), "encoded_password": encode(password)}))
    }
}

/// For a query string or a form
pub fn encode(text: &str) -> String {
    let mut ret = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            ret.push(b.into());
        } else {
            _ = write!(ret, "%{b:02X}");
        }
    }
    ret
}

/// `query(&[("order[0][dir]", "asc")])`
pub fn query(params: &[(&str, &str)]) -> String {
    let all: Vec<_> = params.iter().map(|(k, v)| format!("{}={}", encode(k), encode(v))).collect();
    format!("?{}", all.join("&"))
}

pub struct T {
    place: Place,
    db: Option<DatabaseConnection>,
    process: Option<Child>,
    web: Web,
    /// The id of 'Test project'
    pub project: i64,
}

impl Deref for T {
    type Target = Web;
    fn deref(&self) -> &Web {
        &self.web
    }
}

impl T {
    pub fn new() -> T {
        T::with(&[])
    }
    /// A server with these settings
    pub fn with(env: &[(&str, &str)]) -> T {
        let place = Place::new("test");
        place.create(Some(&TEMPLATE));
        std::fs::create_dir(place.home.path().join("artifacts")).unwrap();
        let web = Web {
            base: String::new(),
            api: String::new(),
            url: String::new(),
            cookies: Mutex::default(),
            headers: vec![],
            is_csrf_ok: true,
        };
        let mut t = T { db: Some(place.connect()), place, process: None, web, project: 0 };
        t.exec("DELETE FROM perftracker_projectmodel");
        t.project = t.add("projectmodel", json!({"name": "Test project", "nav_prio": 1, "nav_visible": true}));
        t.web.url = format!("/{}", t.project);
        t.web.api = format!("/api/v1.0/{}", t.project);
        t.start(env);
        t
    }
    /// Starts the server, or restarts it with other settings
    pub fn start(&mut self, env: &[(&str, &str)]) {
        self.stop();
        while !self.try_start(env) {}
    }
    /// False: another program has taken the port before the server
    fn try_start(&mut self, env: &[(&str, &str)]) -> bool {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let address = format!("127.0.0.1:{port}");
        self.web.base = format!("http://{address}");
        let log = std::fs::OpenOptions::new().create(true).append(true).open(self.log_file()).unwrap();
        let mut c = self.command(env);
        c.env("APP__GEARS__API-GATEWAY__CONFIG__BIND_ADDR", &address).env("APP__GEARS__API-GATEWAY__CONFIG__ADVERTISE_URI", &self.web.base);
        c.stdin(Stdio::null()).stderr(log.try_clone().unwrap()).stdout(log);
        let mut child = c.spawn().unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        // None: nobody listens on the port yet
        let status = || HTTP.get(format!("{}/mcp/server-card", self.web.base)).send().ok().map(|r| r.status().as_u16());
        while let Some(status) = Some(status()).filter(|s| *s != Some(200)) {
            // A suite takes 404 for "the server is too old for this request", and never sends it again
            assert!(matches!(status, None | Some(503)), "the server answers {status:?} while it starts");
            if child.try_wait().unwrap().is_some() || Instant::now() > deadline {
                _ = child.kill();
                _ = child.wait();
                let log = self.log();
                let end = log.lines().rev().take(8).collect::<Vec<_>>();
                if end.iter().any(|l| l.contains("Address already in use")) {
                    return false;
                }
                panic!("the server does not start, the last lines of its log are the first here:\n{}", end.join("\n"));
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        self.process = Some(child);
        true
    }
    pub fn stop(&mut self) {
        if let Some(mut child) = self.process.take() {
            _ = child.kill();
            _ = child.wait();
        }
    }
    /// Asks the server to stop, like Docker does, and tells how long it takes
    pub fn terminate(&mut self) -> Duration {
        let mut child = self.process.take().unwrap();
        let begin = Instant::now();
        assert!(Command::new("kill").arg(child.id().to_string()).status().unwrap().success());
        while child.try_wait().unwrap().is_none() {
            if begin.elapsed() > Duration::from_secs(60) {
                _ = child.kill();
                panic!("the server does not stop");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        begin.elapsed()
    }
    pub fn home(&self) -> &Path {
        self.place.home.path()
    }
    fn log_file(&self) -> PathBuf {
        self.home().join("log")
    }
    pub fn log(&self) -> String {
        std::fs::read_to_string(self.log_file()).unwrap()
    }
    /// The server writes the log in the background, so a line can come after the answer
    #[track_caller]
    pub fn wait_log(&self, text: &str) {
        for _ in 0..100 {
            if self.log().contains(text) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("the log has no {text:?}:\n{}", self.log());
    }
    fn command(&self, env: &[(&str, &str)]) -> Command {
        self.place.command(&self.home().join("artifacts"), env)
    }
    /// Runs a command of the server: (is it successful, the output, the errors)
    pub fn try_run(&self, args: &[&str], env: &[(&str, &str)]) -> (bool, String, String) {
        let done = self.command(env).args(args).stdin(Stdio::null()).output().unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (done.status.success(), text(done.stdout), text(done.stderr))
    }
    #[track_caller]
    pub fn run(&self, args: &[&str]) -> String {
        let (is_ok, out, errors) = self.try_run(args, &[]);
        assert!(is_ok, "{args:?}: {out}{errors}");
        out
    }
    /// The same site in another browser
    pub fn browser(&self) -> Web {
        Web {
            base: self.base.clone(),
            api: self.api.clone(),
            url: self.url.clone(),
            cookies: Mutex::default(),
            headers: vec![],
            is_csrf_ok: true,
        }
    }

    pub fn is_postgres(&self) -> bool {
        self.db().get_database_backend() == DbBackend::Postgres
    }
    pub fn db(&self) -> &DatabaseConnection {
        self.db.as_ref().unwrap()
    }
    #[track_caller]
    pub fn exec(&self, sql: &str) {
        RUNTIME.block_on(self.db().execute_unprepared(sql)).unwrap_or_else(|e| panic!("{sql}: {e}"));
    }
    pub fn block_on<F: Future>(&self, future: F) -> F::Output {
        RUNTIME.block_on(future)
    }
    /// The rows of a query, as lists. The times and other rare types must be cast to a text
    #[track_caller]
    pub fn sql(&self, sql: &str) -> Value {
        let statement = Statement::from_string(self.db().get_database_backend(), sql);
        let rows = RUNTIME.block_on(self.db().query_all_raw(statement)).unwrap_or_else(|e| panic!("{sql}: {e}"));
        let cell = |r: &sea_orm::QueryResult, i: usize| {
            r.try_get_by_index::<Option<i32>>(i)
                .map(|v| json!(v))
                .or_else(|_| r.try_get_by_index::<Option<i16>>(i).map(|v| json!(v)))
                .or_else(|_| r.try_get_by_index::<Option<i64>>(i).map(|v| json!(v)))
                .or_else(|_| r.try_get_by_index::<Option<bool>>(i).map(|v| json!(v)))
                .or_else(|_| r.try_get_by_index::<Option<f64>>(i).map(|v| json!(v)))
                .or_else(|_| r.try_get_by_index::<Option<String>>(i).map(|v| json!(v)))
                .unwrap_or_else(|e| panic!("{sql}: {e}"))
        };
        rows.iter().map(|r| (0..r.column_names().len()).map(|i| cell(r, i)).collect::<Value>()).collect()
    }
    /// The first value of the only row
    #[track_caller]
    pub fn one(&self, sql: &str) -> Value {
        only(&self.sql(sql))[0].clone()
    }
    #[track_caller]
    pub fn count(&self, table: &str) -> i64 {
        self.one(&format!("SELECT count(*) FROM perftracker_{table}")).as_i64().unwrap()
    }
    /// Adds a row to a table of a model, and returns its id. The other fields get their defaults, or zeros
    #[track_caller]
    pub fn add(&self, model: &str, fields: Value) -> i64 {
        static ALL: LazyLock<Value> = LazyLock::new(|| serde_json::from_str(MODELS).unwrap());
        let m = ALL.as_array().unwrap().iter().find(|m| m["model"] == model).expect("a model");
        let (mut names, mut values) = (vec![], vec![]);
        for f in m["fields"].as_array().unwrap().iter().filter(|f| f["name"] != "id") {
            let (name, kind) = (f["column"].as_str().unwrap(), f["type"].as_str().unwrap());
            let value = match (&fields[name], &f["default"]) {
                (Value::Null, _) if f["null"] == true => continue,
                (Value::Null, Value::Null) => match kind {
                    "CharField" | "TextField" => json!(""),
                    "DateTimeField" => json!(time(0)),
                    "BooleanField" => json!(false),
                    "UUIDField" => json!(uuid()),
                    _ => json!(0),
                },
                (Value::Null, d) => match d.as_str() {
                    Some("@now") => json!(time(0)),
                    Some("@uuid1") => json!(uuid()),
                    Some("@list") => json!([]),
                    Some("@dict") => json!({}),
                    _ => d.clone(),
                },
                (v, _) => v.clone(),
            };
            names.push(format!("\"{name}\""));
            values.push(match (kind, value) {
                ("DurationField", _) if self.is_postgres() => "'0'".into(),
                ("UUIDField", v) if !self.is_postgres() => quote(&v.as_str().unwrap().replace('-', "")),
                ("JSONField", v) => quote(&v.to_string()),
                (_, Value::String(s)) => quote(&s),
                (_, v) => v.to_string(),
            });
        }
        assert!(fields.as_object().unwrap().keys().all(|k| names.contains(&format!("\"{k}\""))), "{model}: {fields}");
        let table = m["table"].as_str().unwrap();
        self.one(&format!("INSERT INTO \"{table}\" ({}) VALUES ({}) RETURNING id", names.join(", "), values.join(", "))).as_i64().unwrap()
    }
    pub fn add_host(&self, name: &str, fields: Value) -> i64 {
        let id = self.add("hwfarmnodemodel", merge(json!({"name": name, "hostname": name}), fields));
        self.exec(&format!(
            "INSERT INTO perftracker_hwfarmnodemodel_projects (hwfarmnodemodel_id, projectmodel_id) VALUES ({id}, {})",
            self.project
        ));
        id
    }
    /// A lock that is not applied to its hosts, only [`Self::apply_lock`] does it
    pub fn add_lock(&self, hosts: &[i64], fields: Value) -> i64 {
        let id = self.add("hwfarmnodelockmodel", fields);
        for host in hosts {
            self.exec(&format!(
                "INSERT INTO perftracker_hwfarmnodelockmodel_hw_nodes (hwfarmnodelockmodel_id, hwfarmnodemodel_id) VALUES ({id}, {host})"
            ));
        }
        id
    }
    pub fn apply_lock(&self, lock: i64) {
        self.exec(&format!(
            "UPDATE perftracker_hwfarmnodemodel SET locked_by_id = {lock} WHERE id IN
            (SELECT hwfarmnodemodel_id FROM perftracker_hwfarmnodelockmodel_hw_nodes WHERE hwfarmnodelockmodel_id = {lock})"
        ));
    }
    /// Its API and its id
    pub fn add_project(&self, name: &str) -> (String, i64) {
        let id = self.add("projectmodel", json!({"name": name, "nav_prio": 2, "nav_visible": true}));
        (format!("!/api/v1.0/{id}"), id)
    }
    /// The password is [`PASSWORD`]
    pub fn add_user(&self, name: &str, fields: Value) -> i64 {
        let user = json!({"username": name, "email": format!("{name}@example.com"), "password": HASH, "is_active": true});
        self.add("user", merge(user, fields))
    }
    /// Signs in as a new administrator
    pub fn login(&self) -> i64 {
        let id = self.add_user("admin", json!({"is_superuser": true, "is_staff": true}));
        eq!(self.sign_in("admin", PASSWORD).ok().json(), {"is_authenticated": true, "username": "admin"});
        id
    }

    /// Uploads a job, these fields replace the default ones
    pub fn upload(&self, fields: Value) -> R {
        let job = json!({"uuid": uuid::Uuid::new_v4(), "project_name": "Test project", "job_title": "My job",
                         "begin": "2024-04-30T10:00:00+00:00", "end": "2024-04-30T11:00:00+00:00",
                         "tests": [{"tag": "latency", "group": "disk", "scores": [1, 2, 3]}]});
        self.post("/job/", merge(job, fields))
    }
    /// Uploads a job and returns its id
    #[track_caller]
    pub fn job(&self, fields: Value) -> i64 {
        self.upload(fields).ok();
        self.last("jobmodel")
    }
    #[track_caller]
    pub fn last(&self, table: &str) -> i64 {
        self.one(&format!("SELECT max(id) FROM perftracker_{table}")).as_i64().expect("a row")
    }
    pub fn uuid_of(&self, table: &str, id: i64) -> String {
        let text = self.one(&format!("SELECT CAST(uuid AS text) FROM perftracker_{table} WHERE id = {id}"));
        uuid::Uuid::parse_str(text.as_str().unwrap()).unwrap().to_string()
    }
}

impl Drop for T {
    fn drop(&mut self) {
        self.stop();
        if std::thread::panicking() {
            let log = self.log();
            let errors: Vec<_> = log.lines().filter(|l| l.contains("ERROR") || l.contains("panicked")).collect();
            eprintln!("The errors in the log of the server:\n{}", errors[errors.len().saturating_sub(5)..].join("\n"));
        }
        if let Some(db) = self.db.take() {
            _ = RUNTIME.block_on(db.close());
        }
        if let Some(url) = postgres() {
            admin(&url, &format!("DROP DATABASE {} WITH (FORCE)", self.place.name));
        }
    }
}
