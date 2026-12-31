//! The shape of `config/stackport.json` — every type `AppConfig` is made of, and their
//! defaults. A pure split out of `config.rs` (addendum A7): reading, repairing and writing the
//! file is next door, in `ConfigStore`.
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum WindowMode {
    #[default]
    Maximized,
    Fullscreen,
    Normal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Ports {
    pub http: u16,
    pub https: u16,
    pub mysql: u16,
    pub dns: u16,
}
impl Default for Ports {
    fn default() -> Self {
        Self {
            http: 80,
            https: 443,
            mysql: 3306,
            dns: 35353,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ServiceConfig {
    pub autostart: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct MysqlConfig {
    pub active_version: Option<String>,
    pub root_password: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RestartPolicy {
    pub enabled: bool,
    pub max_restarts: u32,
    pub window_seconds: u32,
}
impl Default for RestartPolicy {
    fn default() -> Self {
        Self {
            enabled: true,
            max_restarts: 3,
            window_seconds: 120,
        }
    }
}

/// The `nginx.conf` values the Nginx page edits as a form; rendered by `configure_all`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NginxSettings {
    /// u32, not u8, so a number typed past the range still reaches [`NginxSettings::validate`]
    /// (and its message) instead of failing deserialisation with a serde error.
    pub worker_processes: u32,
    pub client_max_body_size: String,
    /// The `client_max_body_size` of the generated phpMyAdmin vhost, separate from the
    /// http-level one: a phpMyAdmin upload (a SQL dump) is the one request routinely larger
    /// than what a site needs, and the vhost's own value overrides the `http` block's.
    pub php_my_admin_client_max_body_size: String,
    pub gzip: bool,
    pub keepalive_timeout: u32,
}
impl Default for NginxSettings {
    fn default() -> Self {
        Self {
            worker_processes: 2,
            client_max_body_size: "256m".into(),
            php_my_admin_client_max_body_size: "256m".into(),
            gzip: true,
            keepalive_timeout: 65,
        }
    }
}

pub use crate::core::config_limits::{repair_in_place, routable_tlds, valid_size};

/// Bookkeeping for the SSL page. `firefox_enterprise_enabled_by_us` remembers that StackPort
/// turned Firefox's `EnterprisePoliciesEnabled` on, so removing the policy only turns it off
/// again when the user had not enabled it themselves.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SslConfig {
    pub firefox_enterprise_enabled_by_us: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum StepState {
    #[default]
    Pending,
    Done,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SetupState {
    pub completed: bool,
    pub packages: StepState,
    pub dns: StepState,
    pub ssl: StepState,
    pub path: StepState,
    pub autostart: StepState,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppConfig {
    pub version: u32,
    pub language: String,
    pub theme: Theme,
    pub window_mode: WindowMode,
    pub start_hidden: bool,
    pub login_item: bool,
    pub ports: Ports,
    pub tlds: Vec<String>,
    pub default_php: Option<String>,
    pub path_integration: bool,
    pub services: BTreeMap<String, ServiceConfig>,
    pub mysql: MysqlConfig,
    pub restart_policy: RestartPolicy,
    pub nginx: NginxSettings,
    pub ssl: SslConfig,
    pub setup: SetupState,
    /// The package series the user has been shown (`services::series`); `None` until the first
    /// start that knows about them, which takes the list the app was built with.
    pub seen_series: Option<BTreeMap<String, BTreeSet<String>>>,
}
impl AppConfig {
    /// A service starts with StackPort from its first install on. What the user chose since then
    /// stands: installing another version of it (an update) must not switch it back on.
    pub fn autostart_by_default(&mut self, id: &str) {
        self.services
            .entry(id.to_string())
            .or_insert(ServiceConfig { autostart: true });
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            version: 1,
            language: crate::core::lang::system().code().into(),
            theme: Theme::System,
            window_mode: WindowMode::Maximized,
            start_hidden: true,
            login_item: false,
            ports: Ports::default(),
            tlds: vec!["test".into()],
            default_php: None,
            path_integration: false,
            services: BTreeMap::new(),
            mysql: MysqlConfig::default(),
            restart_policy: RestartPolicy::default(),
            nginx: NginxSettings::default(),
            ssl: SslConfig::default(),
            setup: SetupState::default(),
            seen_series: None,
        }
    }
}
