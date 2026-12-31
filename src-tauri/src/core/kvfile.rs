//! Line-oriented editing of ini-style files (my.cnf, php-fpm.conf, php.ini): rewrite a few
//! managed keys in place and leave every other byte — comments, order, unknown keys — alone.

/// An active (uncommented) `key = value` line for exactly `key`.
pub fn is_active_key(line: &str, key: &str) -> bool {
    let t = line.trim();
    !t.starts_with(';')
        && !t.starts_with('#')
        && t.split_once('=')
            .map(|(k, _)| k.trim() == key)
            .unwrap_or(false)
}

/// `(first line after "[section]", index of the next section header or the end)`.
pub fn section_range(lines: &[String], section: &str) -> Option<(usize, usize)> {
    let header = format!("[{section}]");
    let start = lines.iter().position(|l| l.trim() == header)? + 1;
    let end = lines[start..]
        .iter()
        .position(|l| l.trim().starts_with('['))
        .map(|i| start + i)
        .unwrap_or(lines.len());
    Some((start, end))
}

/// The value of the first active `key` inside `range`.
pub fn lookup(lines: &[String], range: (usize, usize), key: &str) -> Option<String> {
    lines[range.0..range.1]
        .iter()
        .find(|l| is_active_key(l, key))
        .and_then(|l| l.split_once('=').map(|(_, v)| v.trim().to_string()))
}

/// Which group a rewrite edits when a name appears more than once in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Placement<'a> {
    /// The first `[section]`, or anywhere in the file when the name is `None`.
    First(Option<&'a str>),
    /// The **last** group whose header matches any of these names.
    Last(&'a [&'a str]),
}

/// The one insert loop both public rewrites share: replace the first active occurrence of each
/// key inside `range`, append the missing ones at the end of that range.
fn write_pairs(lines: &mut Vec<String>, range: (usize, usize), pairs: &[(&str, String)]) {
    let (start, mut end) = range;
    for (key, value) in pairs {
        let pos = lines[start..end]
            .iter()
            .position(|l| is_active_key(l, key))
            .map(|i| start + i);
        match pos {
            Some(i) => lines[i] = format!("{key} = {value}"),
            None => {
                lines.insert(end, format!("{key} = {value}"));
                end += 1;
            }
        }
    }
}

/// Appends `[name]` at the end of `lines` (with a blank line before it when the file does not
/// end in one) and returns the empty range just after the new header.
fn append_section(lines: &mut Vec<String>, name: &str) -> (usize, usize) {
    if lines.last().map(|l| !l.trim().is_empty()).unwrap_or(false) {
        lines.push(String::new());
    }
    lines.push(format!("[{name}]"));
    (lines.len(), lines.len())
}

fn rewrite(text: &str, placement: Placement, pairs: &[(&str, String)]) -> String {
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let range = match placement {
        Placement::First(None) => Some((0, lines.len())),
        Placement::First(Some(name)) => {
            Some(section_range(&lines, name).unwrap_or_else(|| append_section(&mut lines, name)))
        }
        // An empty `sections` has nothing to write into and nothing to create.
        Placement::Last(sections) => last_section_range(&lines, sections).or_else(|| {
            sections
                .first()
                .map(|name| append_section(&mut lines, name))
        }),
    };
    if let Some(range) = range {
        write_pairs(&mut lines, range, pairs);
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// Rewrites the first active occurrence of each key inside `section` (anywhere when `None`)
/// and appends the missing ones at the end of that section (creating it) or of the file.
pub fn rewrite_keys(text: &str, section: Option<&str>, pairs: &[(&str, String)]) -> String {
    rewrite(text, Placement::First(section), pairs)
}

/// `(first line after the **last** `[section]` among `sections`, index of the next section
/// header or the end)`.
fn last_section_range(lines: &[String], sections: &[&str]) -> Option<(usize, usize)> {
    let headers: Vec<String> = sections.iter().map(|s| format!("[{s}]")).collect();
    let start = lines
        .iter()
        .rposition(|l| headers.iter().any(|h| l.trim() == h.as_str()))?
        + 1;
    let end = lines[start..]
        .iter()
        .position(|l| l.trim().starts_with('['))
        .map(|i| start + i)
        .unwrap_or(lines.len());
    Some((start, end))
}

/// Like [`rewrite_keys`], but edits the **last** group whose header matches any name in
/// `sections`, rather than the first `[section]`.
///
/// An option file may open the same group more than once, and the reader takes the last
/// assignment (`mysql::cnf::server_option`) because that is the one the server uses. A writer
/// that always edits the *first* `[mysqld]` therefore writes a value nothing reads: the user's
/// save is read back as the old value and looks lost, with no error anywhere. This keeps the
/// two halves in step.
///
/// Missing keys are appended inside that same group; when no group of any of those names
/// exists, the first name is created at the end of the file, exactly as [`rewrite_keys`] does.
/// An empty `sections` has nothing to write into and returns the text unchanged.
pub fn rewrite_keys_last(text: &str, sections: &[&str], pairs: &[(&str, String)]) -> String {
    rewrite(text, Placement::Last(sections), pairs)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONF: &str = "[client]\nport=1\n\n[mysqld]\n# comment\n; also comment\nport = 3306\nmax_connections=50\n\n[other]\nport=9\n";

    #[test]
    fn active_keys_ignore_comments_and_match_exactly() {
        assert!(is_active_key("port = 3306", "port"));
        assert!(is_active_key("  port=3306", "port"));
        assert!(!is_active_key("# port = 1", "port"));
        assert!(!is_active_key("; port = 1", "port"));
        assert!(!is_active_key("portal = 1", "port"));
        assert!(!is_active_key("[mysqld]", "mysqld"));
    }

    #[test]
    fn section_range_and_lookup_are_section_scoped() {
        let lines: Vec<String> = CONF.lines().map(str::to_string).collect();
        let (start, end) = section_range(&lines, "mysqld").unwrap();
        assert_eq!(lines[start - 1], "[mysqld]");
        assert_eq!(lines[end], "[other]");
        assert_eq!(
            lookup(&lines, (start, end), "port").as_deref(),
            Some("3306")
        );
        assert_eq!(
            lookup(&lines, (start, end), "max_connections").as_deref(),
            Some("50")
        );
        assert_eq!(lookup(&lines, (start, end), "missing"), None);
        assert!(section_range(&lines, "nope").is_none());
    }

    #[test]
    fn rewrite_keys_edits_in_place_inserts_missing_and_keeps_everything_else() {
        let out = rewrite_keys(
            CONF,
            Some("mysqld"),
            &[
                ("port", "3307".into()),
                ("max_connections", "80".into()),
                ("performance_schema", "OFF".into()),
            ],
        );
        let mysqld: Vec<&str> = out
            .lines()
            .skip_while(|l| l.trim() != "[mysqld]")
            .take_while(|l| l.trim() != "[other]")
            .collect();
        assert!(mysqld.contains(&"port = 3307"));
        assert!(mysqld.contains(&"max_connections = 80"));
        assert!(
            mysqld.contains(&"performance_schema = OFF"),
            "missing keys land inside the section"
        );
        assert!(mysqld.contains(&"# comment") && mysqld.contains(&"; also comment"));
        assert!(
            out.starts_with("[client]\nport=1\n"),
            "other sections untouched"
        );
        assert!(out.ends_with("[other]\nport=9\n"));
    }

    #[test]
    fn rewrite_keys_creates_the_section_and_handles_no_section_mode() {
        let out = rewrite_keys(
            "[client]\nport=1\n",
            Some("mysqld"),
            &[("port", "3306".into())],
        );
        assert!(out.ends_with("\n[mysqld]\nport = 3306\n"));
        let flat = rewrite_keys(
            "a = 1\n; b = 2\nb = 2\n",
            None,
            &[("b", "3".into()), ("c", "4".into())],
        );
        assert_eq!(flat, "a = 1\n; b = 2\nb = 3\nc = 4\n");
        assert!(rewrite_keys("x=1", None, &[]).ends_with('\n'));
    }

    // Plan 07 Task 4 (review Important #3): the my.cnf readers take the *last* assignment across
    // every group mysqld honours, so the managed writers have to land in that same group or a
    // save silently does nothing.
    #[test]
    fn rewrite_keys_last_edits_the_last_matching_group() {
        let conf = "[mysqld]\nport = 3306\n\n[client]\nport = 1\n\n[mysqld]\nport = 3399\n";
        let out = rewrite_keys_last(conf, &["mysqld"], &[("port", "13306".into())]);
        assert_eq!(
            out, "[mysqld]\nport = 3306\n\n[client]\nport = 1\n\n[mysqld]\nport = 13306\n",
            "the first group is left exactly as it was"
        );
    }

    #[test]
    fn rewrite_keys_last_takes_the_last_of_any_named_group() {
        let conf = "[mysqld]\nport = 3306\n\n[server]\nport = 3307\n";
        let out = rewrite_keys_last(conf, &["mysqld", "server"], &[("port", "13306".into())]);
        assert!(out.contains("[mysqld]\nport = 3306\n"), "{out}");
        assert!(out.ends_with("[server]\nport = 13306\n"), "{out}");
    }

    #[test]
    fn rewrite_keys_last_appends_a_missing_key_inside_that_group_and_creates_an_absent_one() {
        let out = rewrite_keys_last(
            "[mysqld]\nport = 3306\n\n[other]\nx = 1\n\n[mysqld]\nmax_connections = 50\n",
            &["mysqld"],
            &[("port", "13306".into())],
        );
        assert!(
            out.ends_with("[mysqld]\nmax_connections = 50\nport = 13306\n"),
            "{out}"
        );
        // No group of any of those names: the first name is created at the end, like
        // `rewrite_keys` does.
        let created = rewrite_keys_last(
            "[client]\nport=1\n",
            &["mysqld", "server"],
            &[("port", "3306".into())],
        );
        assert!(created.ends_with("\n[mysqld]\nport = 3306\n"), "{created}");
        // Nothing to write into and nothing named: the text comes back unchanged.
        assert_eq!(
            rewrite_keys_last("a=1\n", &[], &[("a", "2".into())]),
            "a=1\n"
        );
    }
}
