pub mod cacert;
pub mod composer;
pub mod configure;
pub mod logsources;
pub mod mysql;
pub mod mysqld;
pub mod nginx;
pub mod node;
pub mod php;
pub mod php_fpm;
pub mod phpmyadmin;
pub mod registry;
pub mod runtime;
pub mod series;
#[cfg(test)]
pub mod testkit;
pub mod traits;
pub mod updates;
pub mod wording;

/// The series an installed version belongs to: the one it pins explicitly, or its own
/// `major.minor`. One home for the `series.unwrap_or_else(|| …_series(&v.version))` that
/// fifteen call sites across `services/`, `commands/` and `settings/` each spelled out —
/// with two identical fallbacks (`core::paths::php_series`, `services::mysql::mysql_series`)
/// behind them.
pub(crate) fn series_of(version: &str, explicit: Option<&str>) -> String {
    explicit.map_or_else(|| crate::core::paths::php_series(version), str::to_string)
}

#[cfg(test)]
mod tests {
    use super::series_of;

    /// One home for the `series.unwrap_or_else(|| …_series(&v.version))` fifteen call sites
    /// repeated: an explicit series wins verbatim, and without one the version's own
    /// `major.minor` is the answer — including the degenerate versions the old two copies
    /// (`core::paths::php_series` and `services::mysql::mysql_series`) both handled by
    /// returning the input.
    #[test]
    fn series_of_prefers_the_explicit_series_and_falls_back_to_major_minor() {
        assert_eq!(series_of("8.4.24", Some("8.3")), "8.3");
        assert_eq!(series_of("8.4.24", None), "8.4");
        assert_eq!(series_of("8.4", None), "8.4");
        assert_eq!(series_of("8", None), "8");
        // An empty explicit series is kept as-is: filtering it would change what the fifteen
        // `unwrap_or_else` sites did, and this collapse is behaviour-preserving.
        assert_eq!(series_of("8.4.24", Some("")), "");
    }
}
