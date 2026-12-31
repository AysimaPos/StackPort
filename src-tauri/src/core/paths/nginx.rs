use std::path::PathBuf;

use super::Paths;

impl Paths {
    pub fn nginx_config_dir(&self) -> PathBuf {
        self.config().join("nginx")
    }
    pub fn nginx_log_dir(&self) -> PathBuf {
        self.logs().join("nginx")
    }
    pub fn nginx_tmp_dir(&self) -> PathBuf {
        self.tmp().join("nginx")
    }
    pub fn nginx_pid(&self) -> PathBuf {
        self.run().join("nginx.pid")
    }
    pub fn phpmyadmin_config_dir(&self) -> PathBuf {
        self.config().join("phpmyadmin")
    }
    pub fn phpmyadmin_tmp_dir(&self) -> PathBuf {
        self.tmp().join("phpmyadmin")
    }
}
