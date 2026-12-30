//! The settings and the state of the gear
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use authn_resolver_sdk::AuthNResolverApi;
use authz_resolver_sdk::pep::PolicyEnforcer;
use regex::Regex;
use serde::{Deserialize, Serialize};
use tenant_resolver_sdk::TenantResolverClient;
use toolkit_db::DBProvider;
use uuid::Uuid;

use crate::error::Error;
use crate::metrics::Metrics;
use crate::templates::Templates;

#[derive(Clone, Deserialize, Serialize, toolkit_macros::ExpandVars)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// It signs the sessions and the messages. After a change of it everybody has to sign in again
    #[expand_vars]
    pub secret_key: String,
    /// The folder of the files of the page, `static`
    #[expand_vars]
    pub static_dir: String,
    /// The folder of the artifacts. Empty: the artifacts are off
    #[expand_vars]
    pub artifacts_dir: String,
    pub artifacts_max_unpacked_size: u64,
    pub artifacts_log_ttl_days: i32,
    /// A launcher that prints forever must not fill the database
    pub job_output_max_chars: i64,
    /// The largest file of an export or an import of a job, in bytes. While it is in use, it is in the temporary folder
    pub transfer_max_size: u64,
    /// The address of VictoriaMetrics, or of another server with the API of Prometheus, that has the metrics of the test
    /// suites. The page of a job reads the load of its environment from there. Empty: the page shows only the limits
    #[expand_vars]
    pub metrics_url: String,
    /// Grafana that gets the dashboards of the test suites, `http://grafana:3000/grafana`. Empty: they are only saved
    #[expand_vars]
    pub grafana_url: String,
    /// A user of Grafana who can edit the dashboards
    #[expand_vars]
    pub grafana_user: String,
    #[expand_vars]
    pub grafana_password: String,
    /// The address of Grafana for the browsers. A path is on this site
    #[expand_vars]
    pub grafana_public_url: String,
    /// The days of the home page and the times in the API are in this time zone
    #[expand_vars]
    pub time_zone: String,
    /// The test suites and the viewers have no login, they work in the default tenant. False: every request needs a user
    pub allow_anonymous: bool,
    /// The names of this site, with commas between them. `.example.com` is a domain with its subdomains, `*` is any host
    #[expand_vars]
    pub allowed_hosts: String,
    /// The addresses that can send the forms of the admin site besides the site itself, for example when TLS ends in a
    /// proxy: `https://perftracker.example.com`
    #[expand_vars]
    pub csrf_trusted_origins: String,
    /// Where `collectstatic` copies the files of `static_dir`, for a web server like nginx
    #[expand_vars]
    pub static_root: String,
    /// A regular expression and its replacement, for the names of the hosts on the pages
    pub env_node_display_name_re: Option<(String, String)>,
    /// The login via Active Directory
    #[expand_vars]
    pub ldap: crate::ldap::Config,
    /// False: the pages do not show the bookings of the hosts, and the API refuses them. It is a text, so that a variable
    /// can set it. The locks of the runs work in both cases, see `run_lock.rs`
    #[expand_vars]
    pub host_booking: String,
    /// True: people sign in, and a token can belong to another tenant. False: one user in one tenant, who may do everything, and there
    /// is no login anywhere. It is a text, so that a variable can set it
    #[expand_vars]
    pub users: String,
    /// For how long the home page keeps the summary of a regression
    pub regression_cache_sec: u64,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            secret_key: String::new(),
            static_dir: "static".into(),
            artifacts_dir: String::new(),
            artifacts_max_unpacked_size: 1 << 30,
            artifacts_log_ttl_days: 90,
            job_output_max_chars: 64 * 1024 * 1024,
            transfer_max_size: 4 << 30,
            metrics_url: String::new(),
            grafana_url: String::new(),
            grafana_user: "admin".into(),
            grafana_password: String::new(),
            grafana_public_url: "/grafana".into(),
            time_zone: "UTC".into(),
            allow_anonymous: true,
            allowed_hosts: "*".into(),
            csrf_trusted_origins: String::new(),
            static_root: String::new(),
            env_node_display_name_re: None,
            ldap: Default::default(),
            host_booking: "true".into(),
            users: "false".into(),
            regression_cache_sec: 60,
        }
    }
}

fn flag(text: &str, default: bool) -> Option<bool> {
    match text.trim().to_lowercase().as_str() {
        "" => Some(default),
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

impl Config {
    /// None: the setting is not clear
    pub fn host_booking(&self) -> Option<bool> {
        flag(&self.host_booking, true)
    }
    pub fn users(&self) -> Option<bool> {
        flag(&self.users, false)
    }
    /// Without users everybody may do everything. A server that asks for a login must not become such one after an update
    pub fn users_problem(&self) -> Option<String> {
        match self.users() {
            None => Some(format!("'users' must be true or false, and not '{}'", self.users)),
            Some(true) => None,
            Some(false) if !self.allow_anonymous => Some(
                "'allow_anonymous' is false, so every request needs a user, but the users are turned off. Set USERS=true to keep the login, \
                 or 'allow_anonymous' to true to let everybody read and change everything"
                    .into(),
            ),
            Some(false) if !self.ldap.server_uri.is_empty() => Some(
                "The login via Active Directory is configured, but the users are turned off. Set USERS=true to keep the login, or remove \
                 AUTH_LDAP_SERVER_URI to let everybody read and change everything"
                    .into(),
            ),
            Some(false) => None,
        }
    }
}

pub struct App {
    pub config: Config,
    pub db: DBProvider<Error>,
    pub enforcer: PolicyEnforcer,
    pub authn: Arc<dyn AuthNResolverApi>,
    pub tenants: Arc<dyn TenantResolverClient>,
    /// The tenants that the resolver has confirmed
    pub known_tenants: RwLock<HashSet<Uuid>>,
    pub display_name_re: Option<(Regex, String)>,
    pub allowed_hosts: Vec<String>,
    pub trusted_origins: Vec<String>,
    pub metrics: Metrics,
    pub templates: Templates,
    pub regressions: Mutex<crate::home::Cache>,
    pub suites: Mutex<crate::suites::Cache>,
    pub grafana: crate::dashboards::State,
    pub next_gc: tokio::sync::Mutex<Option<std::time::Instant>>,
    pub bodies: crate::limits::Bodies,
    pub transfers: crate::transfers::Transfers,
    pub logins: crate::limits::Logins,
    /// The test endpoint "contact" is slow on purpose
    pub contact: tokio::sync::Mutex<()>,
    pub events: crate::events::Events,
}

impl App {
    pub fn artifacts_dir(&self) -> Option<PathBuf> {
        let dir = &self.config.artifacts_dir;
        (!dir.is_empty()).then(|| PathBuf::from(dir))
    }
    pub fn display_name(&self, name: &str) -> String {
        match &self.display_name_re {
            Some((re, replacement)) => re.replace_all(name, replacement.as_str()).into_owned(),
            None => name.to_owned(),
        }
    }
    /// People can book the hosts. The gear does not start with a setting that is not clear
    pub fn has_booking(&self) -> bool {
        self.config.host_booking().unwrap_or(true)
    }
    /// People sign in. If not, there is one user in one tenant, see `identity.rs`
    pub fn has_users(&self) -> bool {
        self.config.users().unwrap_or(false)
    }
    pub fn regression_cache(&self) -> Duration {
        Duration::from_secs(self.config.regression_cache_sec)
    }
}
