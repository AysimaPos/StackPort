//! The re-validation every row of `sites.json` goes through on load. Split out of [`super`]
//! (CLAUDE.md §4.1).
use super::*;

/// A stored `php` value: the `<major>.<minor>` series shape `validate_form` writes. What is
/// *not* checked here is whether that series is installed — a site whose PHP was uninstalled
/// has to keep loading (that is `model::effective_series` and the doctor's job), and a
/// `sites.json` read at boot must not depend on the installer's state.
fn valid_series(series: &str) -> bool {
    matches!(
        series.split_once('.'),
        Some((major, minor))
            if !major.is_empty()
                && !minor.is_empty()
                && major.bytes().all(|b| b.is_ascii_digit())
                && minor.bytes().all(|b| b.is_ascii_digit())
    )
}

/// `valid_hostname` already demands lower-case ASCII labels, so an upper-case domain, an empty
/// label (`shop..test`) and a leading dash all land here.
fn check_hostname(value: &str, field: &'static str) -> Result<(), (&'static str, String)> {
    if valid_hostname(value) {
        Ok(())
    } else {
        Err((field, format!("not a lower-case hostname: {value:?}")))
    }
}

/// Re-validates one row that came back out of `config/sites.json` (controller ruling P8 of
/// 2026-09-17). That file is the user's to edit, and its values reach a generated file name, a
/// `remove_dir_all` and the nginx template — so nothing is trusted merely because serde could
/// deserialise it. `Err` carries the camelCase field name as the user sees it in the JSON and an
/// English reason for the log.
///
/// Two things are deliberately *not* checked, because both would refuse a file that is only out
/// of date rather than dangerous — and refusing it hides every other site with it:
/// TLD membership (a site whose TLD was removed from the settings must still load so the user
/// can see and fix it) and the existence of `path` (a moved or unmounted project folder is a
/// doctor finding). Uniqueness of `id` spans rows and therefore lives in `store::load`.
pub fn validate_stored(paths: &Paths, site: &Site) -> Result<(), (&'static str, String)> {
    let slug_char = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    if site.id.is_empty() || !site.id.bytes().all(slug_char) {
        return Err(("id", format!("not a slug of [a-z0-9-]: {:?}", site.id)));
    }
    // The same bounds the form applies. A megabyte-long `name` is shipped to the webview on
    // every `sites_list`, and 5 000 aliases produce a `server_name` line nginx may refuse —
    // which would then fail `nginx -t` on a save that has nothing to do with this site.
    let name = site.name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME {
        return Err((
            "name",
            format!(
                "not 1..={MAX_NAME} characters: {} chars",
                name.chars().count()
            ),
        ));
    }
    if site.aliases.len() > MAX_ALIASES {
        return Err((
            "aliases",
            format!("{} aliases, at most {MAX_ALIASES}", site.aliases.len()),
        ));
    }
    check_hostname(&site.domain, "domain")?;
    for alias in &site.aliases {
        check_hostname(alias, "aliases")?;
    }
    if !valid_size(&site.max_body_size) {
        return Err((
            "maxBodySize",
            format!("not a size like 256m: {:?}", site.max_body_size),
        ));
    }
    if !valid_public_path(&site.public_path) {
        return Err((
            "publicPath",
            format!("not a relative path free of ..: {:?}", site.public_path),
        ));
    }
    if has_nginx_unsafe_char(&site.public_path) {
        return Err((
            "publicPath",
            format!("nginx cannot represent {:?}", site.public_path),
        ));
    }
    if !site.path.is_absolute() {
        return Err(("path", format!("not absolute: {}", site.path.display())));
    }
    if has_nginx_unsafe_char(&site.path.to_string_lossy()) {
        return Err((
            "path",
            format!("nginx cannot represent {}", site.path.display()),
        ));
    }
    // The form's own rule (`pathrules::canonical_site_path`), re-applied here: this is the one
    // stored field that becomes an nginx `root`, so a row hand-edited (or restored from an old
    // backup) to point at StackPort's own tree would serve `config/stackport.json` and the CA
    // key over HTTP. Existence is still not required — see the note above.
    check_stored_path(paths, &site.path).map_err(|reason| ("path", reason))?;
    match site.php.as_deref() {
        Some(series) if !valid_series(series) => {
            Err(("php", format!("not a <major>.<minor> series: {series:?}")))
        }
        _ => Ok(()),
    }
}
