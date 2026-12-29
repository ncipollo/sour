use std::fs;
use std::os::unix::fs::PermissionsExt;

use super::*;

#[test]
fn nothing_saved_keeps_the_defaults() {
    let data = tempfile::tempdir().unwrap();
    assert_eq!(available(data.path()).unwrap(), None);
    assert_eq!(
        volumes_dir(data.path()).unwrap(),
        data.path().join("volumes")
    );
}

#[test]
fn a_saved_location_holds_tart_and_volumes_until_reset() {
    let data = tempfile::tempdir().unwrap();
    let drive = tempfile::tempdir().unwrap();
    let storage = set(data.path(), &drive.path().join("sour")).unwrap();
    let root = drive.path().canonicalize().unwrap().join("sour");
    assert_eq!(storage.root(), root);
    assert_eq!(storage.tart_home(), root.join("tart"));
    assert_eq!(volumes_dir(data.path()).unwrap(), root.join("volumes"));
    reset(data.path()).unwrap();
    reset(data.path()).unwrap();
    assert_eq!(configured(data.path()).unwrap(), None);
}

#[test]
fn a_new_data_directory_is_private() {
    let home = tempfile::tempdir().unwrap();
    let data = home.path().join("data");
    set(&data, &home.path().join("sour")).unwrap();
    let mode = fs::metadata(&data).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
}

#[test]
fn a_missing_location_is_an_error_that_names_it() {
    let data = tempfile::tempdir().unwrap();
    let drive = tempfile::tempdir().unwrap();
    let root = set(data.path(), drive.path()).unwrap().root;
    // An empty directory where the drive was mounted does not count.
    fs::remove_file(root.join(MARKER)).unwrap();
    let error = volumes_dir(data.path()).unwrap_err().to_string();
    assert!(error.contains(root.to_str().unwrap()), "{error}");
    assert!(configured(data.path()).unwrap().is_some());
}

#[test]
fn a_location_without_a_parent_is_refused() {
    let data = tempfile::tempdir().unwrap();
    let missing = data.path().join("no-drive/sour");
    assert!(set(data.path(), &missing).is_err());
    assert_eq!(configured(data.path()).unwrap(), None);
}

#[test]
fn a_broken_setting_is_an_error_rather_than_the_default() {
    let data = tempfile::tempdir().unwrap();
    fs::write(data.path().join(CONFIG), "storage = 3").unwrap();
    assert!(matches!(
        volumes_dir(data.path()),
        Err(StorageError::Config { .. })
    ));
}

#[test]
fn only_a_different_tart_home_is_overridden() {
    let home = Path::new("/Volumes/drive/tart");
    let ask = |current: &str| overrides(Some(OsStr::new(current)), home);
    assert!(ask("/elsewhere"));
    assert!(!ask("/Volumes/drive/tart"));
    assert!(!ask(""));
    assert!(!overrides(None, home));
}
