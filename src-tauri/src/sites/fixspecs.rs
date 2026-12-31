//! The command half of the doctor's repairs: the `sudo chown` line StackPort only ever *shows*
//! the user, and the two `ExecSpec`s a long fix runs (`php artisan …`, `php composer.phar
//! install`). Nothing here touches the filesystem — it only builds text and argument vectors,
//! which is why it sits apart from `fixes.rs`'s permission walk. `fixes.rs` re-exports
//! everything here, so `sites::fixes::{chown_command, artisan_spec, composer_install_spec}`
//! keeps resolving.
use std::path::Path;

use crate::core::paths::Paths;
use crate::core::shellquote::shell_quote;
use crate::process::exec::ExecSpec;
use crate::services::composer::php_env;
use crate::sites::model::Site;

/// The command the **user** has to run when part of their project belongs to another account.
/// StackPort never executes it: writing `/etc`'s resolver files is the one privileged operation
/// in the whole application (CLAUDE.md §1), and this is not it.
pub fn chown_command(site_path: &Path) -> String {
    format!(
        "sudo chown -R {}:{} {}",
        nix::unistd::geteuid().as_raw(),
        nix::unistd::getegid().as_raw(),
        shell_quote(site_path)
    )
}

/// `php artisan …` inside the project, with StackPort's own php.ini and nothing inherited.
pub fn artisan_spec(
    paths: &Paths,
    site: &Site,
    php: &Path,
    series: &str,
    args: &[&str],
) -> ExecSpec {
    let mut argv = vec!["artisan".to_string()];
    argv.extend(args.iter().map(|a| a.to_string()));
    ExecSpec {
        program: php.to_path_buf(),
        args: argv,
        cwd: site.path.clone(),
        env: php_env(paths, series),
        clear_env: true,
    }
}

/// `php composer.phar install` inside the project. `--no-ansi` keeps escape codes out of the
/// job log the UI shows.
pub fn composer_install_spec(
    paths: &Paths,
    site: &Site,
    php: &Path,
    phar: &Path,
    series: &str,
) -> ExecSpec {
    ExecSpec {
        program: php.to_path_buf(),
        args: vec![
            phar.display().to_string(),
            "install".to_string(),
            "--no-interaction".to_string(),
            "--no-ansi".to_string(),
            "--prefer-dist".to_string(),
        ],
        cwd: site.path.clone(),
        env: php_env(paths, series),
        clear_env: true,
    }
}
