use std::path::PathBuf;

use super::Paths;

impl Paths {
    pub fn php_config_dir(&self, series: &str) -> PathBuf {
        self.config().join("php").join(series)
    }
    pub fn php_log_dir(&self, series: &str) -> PathBuf {
        self.logs().join("php").join(series)
    }
    pub fn php_tmp_dir(&self, series: &str) -> PathBuf {
        self.tmp().join("php").join(series)
    }
    pub fn php_sock(&self, series: &str) -> PathBuf {
        self.run().join(format!("php-{series}.sock"))
    }
}
