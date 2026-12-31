use std::path::PathBuf;

use super::Paths;

impl Paths {
    pub fn ssl_ca_dir(&self) -> PathBuf {
        self.ssl().join("ca")
    }
    pub fn ssl_ca_cert(&self) -> PathBuf {
        self.ssl_ca_dir().join("stackport-ca.pem")
    }
    pub fn ssl_ca_key(&self) -> PathBuf {
        self.ssl_ca_dir().join("stackport-ca.key")
    }
    pub fn ssl_sites_dir(&self) -> PathBuf {
        self.ssl().join("sites")
    }
    /// `name` is a certificate name: a site's primary domain, or `_default`.
    pub fn ssl_site_dir(&self, name: &str) -> PathBuf {
        self.ssl_sites_dir().join(name)
    }
    /// Leaf + CA chain, what nginx's `ssl_certificate` points at.
    pub fn ssl_site_cert(&self, name: &str) -> PathBuf {
        self.ssl_site_dir(name).join("cert.pem")
    }
    /// The leaf alone — `security verify-cert` wants the leaf and the CA as separate files.
    pub fn ssl_site_leaf(&self, name: &str) -> PathBuf {
        self.ssl_site_dir(name).join("leaf.pem")
    }
    pub fn ssl_site_key(&self, name: &str) -> PathBuf {
        self.ssl_site_dir(name).join("key.pem")
    }
    pub fn ssl_site_meta(&self, name: &str) -> PathBuf {
        self.ssl_site_dir(name).join("issued.json")
    }
}
