//! The tests of the whole server, see `common.rs`. `cargo test -p perftracker-server`
mod common;

mod admin;
mod artifacts;
mod auth;
mod commands;
mod comparisons;
mod dashboards;
mod export;
mod hosts;
mod jobs;
mod ldap;
mod limits;
mod lists;
mod mcp;
mod notifications;
mod output;
mod pages;
mod problems;
mod regressions;
mod results;
mod run_locks;
mod runner;
mod status;
mod suites;
mod tenants;
mod usage;
