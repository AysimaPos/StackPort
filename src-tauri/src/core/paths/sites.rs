use std::path::PathBuf;

use super::Paths;

impl Paths {
    pub fn nginx_sites_dir(&self) -> PathBuf {
        self.nginx_config_dir().join("sites")
    }
    /// A site's generated vhost. The `20-` prefix keeps sites after the default server (`00-`)
    /// and phpMyAdmin (`10-`) in nginx's alphabetical include order.
    pub fn nginx_site_conf(&self, id: &str) -> PathBuf {
        self.nginx_sites_dir().join(format!("20-{id}.conf"))
    }
    /// The user's own include directory for a site; StackPort creates it and never rewrites
    /// anything inside it.
    pub fn nginx_site_custom_dir(&self, id: &str) -> PathBuf {
        self.nginx_sites_dir().join(format!("{id}.custom"))
    }
    pub fn site_log_dir(&self) -> PathBuf {
        self.nginx_log_dir().join("sites")
    }
    pub fn site_access_log(&self, id: &str) -> PathBuf {
        self.site_log_dir().join(format!("{id}.access.log"))
    }
    pub fn site_error_log(&self, id: &str) -> PathBuf {
        self.site_log_dir().join(format!("{id}.error.log"))
    }
    /// Where a project's `.env` backups go. Deliberately inside the StackPort root: a backup
    /// next to the project's `.env` is not covered by Laravel's `.gitignore`, so a `git add .`
    /// after a fix would commit the user's credentials. It sits beside the configuration
    /// backups (`backups/config`), not inside them — `<root>/backups/env/<id>` is the path the
    /// UI texts and the spec name — and is built on `backups_root()`, the one place that decides
    /// where backups live.
    pub fn env_backups_dir(&self, site_id: &str) -> PathBuf {
        self.backups_root().join("env").join(site_id)
    }
    pub fn composer_root(&self) -> PathBuf {
        self.service_root("composer")
    }
    pub fn composer_phar(&self, version: &str) -> PathBuf {
        self.service_dir("composer", version).join("composer.phar")
    }
    /// StackPort's own `COMPOSER_HOME`, used when the user has no `~/.composer` or
    /// `~/.config/composer` yet (spec §4.9).
    pub fn composer_home_dir(&self) -> PathBuf {
        self.config().join("composer")
    }
}
