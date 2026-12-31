use std::path::PathBuf;

use super::Paths;

impl Paths {
    pub fn mysql_config_dir(&self, series: &str) -> PathBuf {
        self.config().join("mysql").join(series)
    }
    pub fn mysql_cnf(&self, series: &str) -> PathBuf {
        self.mysql_config_dir(series).join("my.cnf")
    }
    pub fn mysql_bootstrap_sql(&self, series: &str) -> PathBuf {
        self.mysql_config_dir(series).join("bootstrap.sql")
    }
    pub fn mysql_data_dir(&self, series: &str) -> PathBuf {
        self.data().join("mysql").join(series)
    }
    pub fn mysql_log_dir(&self) -> PathBuf {
        self.logs().join("mysql")
    }
    pub fn mysql_error_log(&self) -> PathBuf {
        self.mysql_log_dir().join("mysql-error.log")
    }
    /// Unix socket paths are limited to 103 bytes — keep this short.
    pub fn mysql_sock(&self) -> PathBuf {
        self.run().join("mysql.sock")
    }
    pub fn mysql_pid(&self) -> PathBuf {
        self.run().join("mysql.pid")
    }
    pub fn mysql_tmp_dir(&self) -> PathBuf {
        self.tmp().join("mysql")
    }
}
