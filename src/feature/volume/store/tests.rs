use std::cell::RefCell;

use super::*;
use crate::feature::command::{CommandError, CommandOutput};

/// Stands in for `diskutil`, which writes the image named by its last argument.
#[derive(Default)]
struct FakeDiskutil {
    fails: bool,
    calls: RefCell<Vec<String>>,
}

impl CommandRunner for FakeDiskutil {
    fn run(&self, program: &str, args: &[&str]) -> Result<CommandOutput, CommandError> {
        self.calls
            .borrow_mut()
            .push(format!("{program} {}", args.join(" ")));
        fs::write(args.last().unwrap(), "image").unwrap();
        Ok(CommandOutput {
            success: !self.fails,
            stdout: String::new(),
            stderr: "no space".to_owned(),
        })
    }
}

fn name(value: &str) -> VolumeName {
    value.parse().unwrap()
}

fn mount(value: &str) -> VolumeMount {
    value.parse().unwrap()
}

fn size() -> Size {
    "1G".parse().unwrap()
}

/// Another test's fork can briefly hold a lock that was just released.
fn retry<T>(mut action: impl FnMut() -> Result<T, VolumeError>) -> Result<T, VolumeError> {
    for _ in 0..200 {
        match action() {
            Err(VolumeError::InUse(_)) => std::thread::sleep(std::time::Duration::from_millis(5)),
            other => return other,
        }
    }
    action()
}

#[test]
fn create_formats_an_apfs_image_named_after_the_volume() {
    let dir = tempfile::tempdir().unwrap();
    let runner = FakeDiskutil::default();
    let volumes = Volumes::new(&runner, dir.path().join("volumes"));
    volumes.create(&name("cache"), size()).unwrap();

    let image = dir.path().join("volumes/cache.asif");
    assert_eq!(
        *runner.calls.borrow(),
        [format!(
            "diskutil image create blank --format ASIF --fs APFS --volumeName cache \
             --size 1073741824 {}",
            image.display()
        )]
    );
    let mode = fs::metadata(dir.path().join("volumes")).unwrap().mode();
    assert_eq!(mode & 0o777, 0o700);
    assert!(matches!(
        retry(|| volumes.create(&name("cache"), size())),
        Err(VolumeError::Exists(_))
    ));
}

#[test]
fn a_failed_create_leaves_no_image() {
    let dir = tempfile::tempdir().unwrap();
    let runner = FakeDiskutil {
        fails: true,
        ..FakeDiskutil::default()
    };
    let volumes = Volumes::new(&runner, dir.path().join("volumes"));
    let error = volumes.create(&name("cache"), size()).unwrap_err();
    assert!(error.to_string().contains("no space"), "{error}");
    assert!(volumes.list().unwrap().is_empty());
}

#[test]
fn list_is_by_name_and_shows_what_is_in_use() {
    let dir = tempfile::tempdir().unwrap();
    let runner = FakeDiskutil::default();
    let volumes = Volumes::new(&runner, dir.path().join("volumes"));
    assert!(volumes.list().unwrap().is_empty());
    for value in ["repos", "cache"] {
        volumes.create(&name(value), size()).unwrap();
    }
    let _disks = retry(|| volumes.open(&[mount("repos")])).unwrap();

    let listed = volumes.list().unwrap();
    let names: Vec<&str> = listed.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(names, ["cache", "repos"]);
    assert!(listed[1].in_use);
    assert_eq!(listed[1].size, Some(size()));
}

#[test]
fn an_open_volume_cannot_be_opened_or_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let runner = FakeDiskutil::default();
    let volumes = Volumes::new(&runner, dir.path().join("volumes"));
    volumes.create(&name("cache"), size()).unwrap();
    let disks = retry(|| volumes.open(&[mount("cache:ro")])).unwrap();
    assert!(disks[0].read_only);

    let again = volumes.open(&[mount("cache")]);
    assert!(matches!(again, Err(VolumeError::InUse(_))));
    let deleted = volumes.delete(&name("cache"), || Ok(true));
    assert!(matches!(deleted, Err(VolumeError::InUse(_))));

    drop(disks);
    retry(|| volumes.delete(&name("cache"), || Ok(true))).unwrap();
    assert!(volumes.list().unwrap().is_empty());
}

#[test]
fn delete_keeps_the_volume_unless_confirmed() {
    let dir = tempfile::tempdir().unwrap();
    let runner = FakeDiskutil::default();
    let volumes = Volumes::new(&runner, dir.path().join("volumes"));
    volumes.create(&name("cache"), size()).unwrap();
    let declined = retry(|| volumes.delete(&name("cache"), || Ok(false)));
    assert!(matches!(declined, Err(VolumeError::NotConfirmed(_))));
    assert_eq!(volumes.list().unwrap().len(), 1);
}

#[test]
fn missing_and_repeated_volumes_are_errors() {
    let dir = tempfile::tempdir().unwrap();
    let runner = FakeDiskutil::default();
    let volumes = Volumes::new(&runner, dir.path().join("volumes"));
    let missing = volumes.open(&[mount("cache")]);
    assert!(matches!(missing, Err(VolumeError::Missing(_))));
    assert!(!dir.path().join("volumes/cache.lock").exists());

    volumes.create(&name("cache"), size()).unwrap();
    let repeated = retry(|| volumes.open(&[mount("cache"), mount("cache:ro")]));
    assert!(matches!(repeated, Err(VolumeError::Repeated(_))));
}
