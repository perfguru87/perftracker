//! The request, the response and what a view has at hand
use std::fmt;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use bytes::Bytes;
use http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
use sync_wrapper::SyncWrapper;
use toolkit_db::secure::{AccessScope, DBRunner, DbConn};
use uuid::Uuid;

use crate::app::App;
use crate::db::Q;
use crate::error::{Error, Res, suspicious};
use crate::limits::heavy;
use crate::obj;
use crate::py::{self, Dict, J};

pub struct Resp {
    pub status: StatusCode,
    pub headers: HeaderMap,
    /// The wrapper makes it `Sync`, which the errors of the commands need
    pub body: SyncWrapper<Body>,
    /// The message of an error or of a success, for the pages
    pub text: String,
    /// The size of the body, None if it is a stream
    pub size: Option<usize>,
    /// For the metrics: the class of the exception in Python, and the template of the admin site
    pub exception: Option<&'static str>,
    pub template: Option<&'static str>,
}

impl fmt::Debug for Resp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.status, self.text)
    }
}

impl Resp {
    pub fn new(status: u16, content_type: &str, body: impl Into<Bytes>) -> Self {
        let body = body.into();
        let text = String::from_utf8_lossy(&body[..body.len().min(4096)]).into_owned();
        let mut ret = Resp {
            status: StatusCode::from_u16(status).unwrap_or(StatusCode::OK),
            headers: HeaderMap::new(),
            size: Some(body.len()),
            body: SyncWrapper::new(Body::from(body)),
            text,
            exception: None,
            template: None,
        };
        ret.set(header::CONTENT_TYPE, content_type);
        ret
    }
    pub fn text(status: u16, body: impl Into<String>) -> Self {
        Self::new(status, "text/html; charset=utf-8", body.into())
    }
    pub fn json(value: impl Into<J>) -> Self {
        Self::json_status(200, value)
    }
    pub fn json_status(status: u16, value: impl Into<J>) -> Self {
        Self::new(status, "application/json", heavy(|| value.into().dumps()))
    }
    /// An error of the newer views: `{"message": ...}`
    pub fn message(status: u16, message: impl Into<String>) -> Self {
        Self::json_status(status, obj! {"message" => message.into()})
    }
    pub fn redirect(status: u16, location: &str) -> Self {
        let mut ret = Self::text(status, "");
        ret.set(header::LOCATION, location);
        ret
    }
    pub fn set(&mut self, name: HeaderName, value: &str) {
        match HeaderValue::from_str(value) {
            Ok(value) => _ = self.headers.insert(name, value),
            Err(_) => tracing::warn!(%name, "a wrong value of a header"),
        }
    }
    pub fn with(mut self, name: HeaderName, value: &str) -> Self {
        self.set(name, value);
        self
    }
    pub fn never_cache(self) -> Self {
        self.with(header::CACHE_CONTROL, "max-age=0, no-cache, no-store, must-revalidate, private")
    }
}

pub fn login_required() -> Resp {
    Resp::message(401, "Sign in to change or delete it")
}

/// Who has sent the request
#[derive(Debug, Clone)]
pub struct User {
    pub name: String,
    /// None: it is another service with a token, not a person
    pub id: Option<i32>,
    /// Can use the admin site
    pub is_staff: bool,
    /// Has all permissions there
    pub is_superuser: bool,
}

impl User {
    /// The only user of a server without users
    pub fn local() -> Self {
        User { name: "local user".into(), id: None, is_staff: true, is_superuser: true }
    }
}

pub struct Req {
    pub method: Method,
    pub path: String,
    pub raw_query: String,
    pub query: Vec<(String, String)>,
    pub headers: HeaderMap,
    pub body: Bytes,
    /// The address of the client
    pub address: String,
}

impl Req {
    /// The last value, like in Django
    pub fn get(&self, key: &str) -> Option<&str> {
        self.query.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }
    /// The value, None if it is empty
    pub fn has(&self, key: &str) -> Option<&str> {
        self.get(key).filter(|v| !v.is_empty())
    }
    /// The value without the characters that the database can't have
    pub fn text(&self, key: &str) -> String {
        py::storable(self.get(key).unwrap_or(""))
    }
    /// A list of numbers: 1,2,3
    pub fn ids(&self, key: &str, max_count: usize) -> Res<Vec<i64>> {
        let ids: Option<Vec<_>> = self.get(key).unwrap_or("").split(',').filter(|i| !i.is_empty()).map(py::parse_int).collect();
        match ids {
            Some(mut ids) => {
                ids.truncate(max_count);
                Ok(ids)
            }
            None => suspicious(format!("'{key}' must be a list of numbers")),
        }
    }
    pub fn id(&self, key: &str) -> Res<Option<i64>> {
        Ok(self.ids(key, 1)?.first().copied())
    }
    pub fn header(&self, name: HeaderName) -> &str {
        self.headers.get(name).and_then(|v| v.to_str().ok()).unwrap_or("")
    }
    pub fn content_type(&self) -> String {
        self.header(header::CONTENT_TYPE).split(';').next().unwrap_or("").trim().to_lowercase()
    }
    pub fn cookie(&self, name: &str) -> Option<String> {
        let cookies = self.headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';'));
        cookies.filter_map(|c| c.trim().split_once('=')).find(|(k, _)| *k == name).map(|(_, v)| v.trim_matches('"').to_owned())
    }
    pub fn json(&self) -> Res<J> {
        heavy(|| py::loads(&self.body))
    }
    pub fn object(&self) -> Res<Dict> {
        match self.json()? {
            J::Dict(d) => Ok(d),
            _ => Err(Error::Value("a json object is expected".into())),
        }
    }
    /// Other sites can't send this type without a permission, so they can't use the browser of a user to change the data
    pub fn safe_object(&self) -> Res<Dict> {
        if self.content_type() != "application/json" {
            return Err(Error::Value("content_type must be 'application/json'".into()));
        }
        self.object()
    }
}

/// A message to show on the next page
#[derive(Debug, Clone, PartialEq)]
pub struct Flash {
    pub level: i64,
    pub text: String,
}
pub const SUCCESS: i64 = 25;
pub const ERROR: i64 = 40;

#[derive(Default)]
pub struct Flashes {
    pub list: Vec<Flash>,
    pub changed: bool,
}

/// What a view has at hand
pub struct Cx {
    pub app: Arc<App>,
    pub req: Req,
    pub user: Option<User>,
    pub scope: Arc<AccessScope>,
    pub tenant: Uuid,
    pub flashes: Mutex<Flashes>,
    pub cookies: Mutex<Vec<String>>,
}

impl Cx {
    pub fn conn(&self) -> Res<DbConn<'_>> {
        self.app.db.conn()
    }
    pub fn q<'a, R: DBRunner>(&'a self, run: &'a R) -> Q<'a, R> {
        Q { run, scope: &self.scope, tenant: self.tenant }
    }
    pub fn flash(&self, level: i64, text: impl Into<String>) {
        let mut flashes = self.flashes.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        flashes.list.push(Flash { level, text: text.into() });
        flashes.changed = true;
    }
    pub fn take_flashes(&self) -> Vec<Flash> {
        let mut flashes = self.flashes.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        flashes.changed |= !flashes.list.is_empty();
        std::mem::take(&mut flashes.list)
    }
    pub fn set_cookie(&self, cookie: String) {
        self.cookies.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(cookie);
    }
    pub fn needs_login(&self, methods: &[Method]) -> Res<()> {
        if self.user.is_none() && methods.contains(&self.req.method) { Err(Error::Resp(Box::new(login_required()))) } else { Ok(()) }
    }
}

/// Runs the body in a transaction: `tx!(cx, |q| { ... })`. It owns its variables, so clone what it needs
#[macro_export]
macro_rules! tx {
    ($cx:expr, |$q:ident| $body:expr) => {{
        let scope = $cx.scope.clone();
        let tenant = $cx.tenant;
        $cx.app
            .db
            .transaction(move |tx| {
                Box::pin(async move {
                    let $q = $crate::db::Q { run: tx, scope: &scope, tenant };
                    $body
                })
            })
            .await
    }};
}
