use super::*;
use crate::doctor::checks::run;
use crate::doctor::checks::testkit::{healthy, one};
use crate::doctor::finding::*;
use crate::shell::path::FileStatus;

#[test]
fn the_path_block_is_judged_against_what_the_user_asked_for() {
    let missing = |wanted: bool| {
        let mut facts = healthy();
        facts.path_integration_wanted = wanted;
        facts.path_files = vec![FileStatus {
            path: "/Users/h/.zshrc".into(),
            exists: true,
            state: BlockState::Missing,
        }];
        run(&facts)
    };
    assert_eq!(
        one(&missing(true), CheckId::PathMissing).severity,
        Severity::Warn
    );
    assert_eq!(
        one(&missing(false), CheckId::PathMissing).severity,
        Severity::Info
    );
    assert_eq!(
        one(&missing(true), CheckId::PathMissing).fix,
        Some(FixId::EnablePath)
    );

    let mut facts = healthy();
    facts.path_files = vec![FileStatus {
        path: "/Users/h/.zshrc".into(),
        exists: true,
        state: BlockState::Stale {
            root: "/Users/h/Old".into(),
        },
    }];
    let f = one(&run(&facts), CheckId::PathStale).clone();
    assert_eq!(f.fix, Some(FixId::EnablePath));
    assert!(f.detail.contains("/Users/h/Old"), "{}", f.detail);

    let mut facts = healthy();
    facts.path_files = vec![FileStatus {
        path: "/Users/h/.zshrc".into(),
        exists: true,
        state: BlockState::Broken,
    }];
    let f = one(&run(&facts), CheckId::PathBroken).clone();
    assert_eq!(f.severity, Severity::Warn);
    assert!(
        f.fix.is_none(),
        "a file StackPort cannot parse is never rewritten"
    );
}
