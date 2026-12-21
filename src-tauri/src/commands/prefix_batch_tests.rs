use super::*;
use crate::commands::test_util::TestDir;
use std::os::unix::fs::symlink;

#[test]
fn open_dir_checked_unterscheidet_opened_missing_symlink_und_unreadable() {
    let fixture = TestDir::new("prefix-batch", "outcomes");
    fs::create_dir_all(fixture.join("echt")).unwrap();
    fs::write(fixture.join("datei"), b"x").unwrap();
    let external = fixture.join("extern");
    fs::create_dir_all(&external).unwrap();
    symlink(&external, fixture.join("verweis")).unwrap();
    let parent = fd::open_absolute_dir(&fixture).unwrap();

    assert!(matches!(
        open_dir_checked(parent.as_raw_fd(), OsStr::new("echt")),
        DirOpenOutcome::Opened(_)
    ));
    assert!(matches!(
        open_dir_checked(parent.as_raw_fd(), OsStr::new("fehlt")),
        DirOpenOutcome::Missing
    ));
    assert!(matches!(
        open_dir_checked(parent.as_raw_fd(), OsStr::new("verweis")),
        DirOpenOutcome::Symlink
    ));
    assert!(matches!(
        open_dir_checked(parent.as_raw_fd(), OsStr::new("datei")),
        DirOpenOutcome::Unreadable
    ));
}
