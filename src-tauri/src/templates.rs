use std::sync::OnceLock;

use minijinja::Environment;

use crate::core::errors::{AppError, AppResult, ErrorKind};
use crate::core::lang::{self, Language};
use crate::core::text::{msg, Text};

pub const TEMPLATE_NAMES: &[&str] = &[
    "php.ini",
    "php-fpm.conf",
    "shim-php-version",
    "shim-php",
    "shim-mysql-client",
    "nginx.conf",
    "nginx-default-server",
    "nginx-php-snippet",
    "nginx-phpmyadmin",
    "nginx-index-html",
    "phpmyadmin-config",
    "my.cnf",
    "mysql-bootstrap",
    "nginx-site",
    "shim-composer",
    "shim-node",
    "shim-node-tool",
];

/// The parsed minijinja environment, built once.
///
/// Requirement 15: [`render`] used to call [`env`], so the seventeen templates in
/// [`TEMPLATE_NAMES`] were parsed again for every vhost, every `php.ini` and every shim — once
/// per file on a re-render that touches all of them.
///
/// A template that fails to parse must not take the application down, and this returns a
/// reference rather than a `Result`, so a build failure is logged and answered with an empty
/// environment: every call site goes through [`render`], which then reports
/// `Şablon bulunamadı` as an [`ErrorKind::Internal`] the user can see and the log can explain.
/// `TEMPLATE_NAMES` is covered by a test, so an unparseable template cannot reach a release.
pub fn shared() -> &'static Environment<'static> {
    static SHARED: OnceLock<Environment<'static>> = OnceLock::new();
    SHARED.get_or_init(|| {
        build().unwrap_or_else(|e| {
            log::error!("the template environment could not be built: {e}");
            Environment::new()
        })
    })
}

fn build() -> AppResult<Environment<'static>> {
    let mut env = Environment::new();
    // `{{ t("Türkçe", "English") }}`: what a generated file says to the user, in their language.
    env.add_function("t", |tr: String, en: String| match lang::current() {
        Language::Tr => tr,
        Language::En => en,
    });
    env.add_template(
        "php.ini",
        include_str!("../resources/templates/php/php.ini.j2"),
    )?;
    env.add_template(
        "php-fpm.conf",
        include_str!("../resources/templates/php/php-fpm.conf.j2"),
    )?;
    env.add_template(
        "shim-php-version",
        include_str!("../resources/templates/shims/php-version.sh.j2"),
    )?;
    env.add_template(
        "shim-php",
        include_str!("../resources/templates/shims/php.sh.j2"),
    )?;
    env.add_template(
        "shim-mysql-client",
        include_str!("../resources/templates/shims/mysql-client.sh.j2"),
    )?;
    env.add_template(
        "nginx.conf",
        include_str!("../resources/templates/nginx/nginx.conf.j2"),
    )?;
    env.add_template(
        "nginx-default-server",
        include_str!("../resources/templates/nginx/default-server.conf.j2"),
    )?;
    env.add_template(
        "nginx-php-snippet",
        include_str!("../resources/templates/nginx/php-snippet.conf.j2"),
    )?;
    env.add_template(
        "nginx-phpmyadmin",
        include_str!("../resources/templates/nginx/phpmyadmin.conf.j2"),
    )?;
    env.add_template(
        "nginx-index-html",
        include_str!("../resources/templates/nginx/index.html.j2"),
    )?;
    env.add_template(
        "phpmyadmin-config",
        include_str!("../resources/templates/phpmyadmin/config.inc.php.j2"),
    )?;
    env.add_template(
        "my.cnf",
        include_str!("../resources/templates/mysql/my.cnf.j2"),
    )?;
    env.add_template(
        "mysql-bootstrap",
        include_str!("../resources/templates/mysql/bootstrap.sql.j2"),
    )?;
    env.add_template(
        "nginx-site",
        include_str!("../resources/templates/nginx/site.conf.j2"),
    )?;
    env.add_template(
        "shim-composer",
        include_str!("../resources/templates/shims/composer.sh.j2"),
    )?;
    env.add_template(
        "shim-node",
        include_str!("../resources/templates/shims/node.sh.j2"),
    )?;
    env.add_template(
        "shim-node-tool",
        include_str!("../resources/templates/shims/node-tool.sh.j2"),
    )?;
    Ok(env)
}

pub fn render(name: &str, ctx: minijinja::Value) -> AppResult<String> {
    let template = shared().get_template(name).map_err(|e| {
        AppError::new(
            ErrorKind::Internal,
            msg!("Şablon bulunamadı: {name}", "Template not found: {name}"),
        )
        .hint(msg!(
            "Uygulama dosyaları eksik ya da bozuk olabilir; StackPort'u yeniden kur",
            "The app's files may be missing or damaged; reinstall StackPort"
        ))
        .details(e.to_string())
    })?;
    Ok(template.render(ctx)?)
}

/// The lines of a template that say something to the user, as a file can hold them.
pub fn worded_lines(name: &str) -> Vec<Text> {
    let Ok(template) = shared().get_template(name) else {
        return Vec::new();
    };
    let lines = template.source().lines();
    lines
        .filter(|line| line.contains("{{ t(\""))
        .map(|line| Text::both(|| shared().render_str(line, ()).unwrap_or_default()))
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::core::errors::ErrorKind;

    #[test]
    fn all_templates_compile() {
        for name in super::TEMPLATE_NAMES {
            assert!(super::shared().get_template(name).is_ok(), "{name}");
        }
    }

    /// Requirement 15: the seventeen templates are parsed once for the life of the process, not
    /// once per render. Same address twice is the cheapest proof that nothing rebuilt them.
    #[test]
    fn shared_returns_the_same_environment_twice() {
        assert!(std::ptr::eq(super::shared(), super::shared()));
    }

    #[test]
    fn render_reports_an_unknown_template_name_as_a_turkish_internal_error() {
        let err = super::render("yok-boyle-bir-sablon", minijinja::context! {}).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Internal);
        assert_eq!(err.message, "Şablon bulunamadı: yok-boyle-bir-sablon");
    }
}
