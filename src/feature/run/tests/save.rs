//! Saving the VM to an image.

use super::*;

#[tokio::test]
async fn a_shutdown_from_inside_saves_the_vm_as_the_image() {
    let mut fixture = Fixture::new(Fail::Nothing);
    fixture.request.save = Some(SaveRequest::Source);
    fixture
        .run_until_booted(|| fixture.machine.shut_down())
        .await
        .unwrap();
    // The old image is set aside and deleted; the VM takes its name and is not deleted.
    assert_eq!(fixture.journal.count("tart rename"), 2);
    assert_eq!(fixture.journal.count("tart delete"), 1);
    assert!(said(&fixture.journal).contains(&"saved the VM to the image gold".to_owned()));
}

#[tokio::test]
async fn a_new_image_takes_the_password_of_its_source() {
    let mut fixture = Fixture::new(Fail::Nothing);
    fixture.request.save = Some(SaveRequest::New("mine".to_owned()));
    let images = fixture.dir.path().join("data/images");
    fs::create_dir_all(&images).unwrap();
    fs::write(images.join("gold.password"), "secret").unwrap();
    fixture
        .run_until_booted(|| fixture.machine.shut_down())
        .await
        .unwrap();
    assert_eq!(fixture.journal.count("tart rename"), 1);
    assert_eq!(fixture.journal.count("tart delete"), 0);
    let copied = fs::read_to_string(images.join("mine.password")).unwrap();
    assert_eq!(copied, "secret");
}

/// The image is left alone and the VM thrown away.
fn assert_discarded(journal: &Journal) {
    assert_eq!(journal.count("tart rename"), 0);
    assert_order(journal, &FULL_TEARDOWN);
}

#[tokio::test]
async fn a_vm_stopped_from_the_host_is_not_saved() {
    let mut fixture = Fixture::new(Fail::Nothing);
    fixture.request.save = Some(SaveRequest::Source);
    fixture.machine.stops_from_the_host();
    let outcome = fixture
        .run_until_booted(|| fixture.machine.shut_down())
        .await;
    assert!(matches!(outcome, Err(RunError::NotShutDown)));
    assert_discarded(&fixture.journal);
}

#[tokio::test]
async fn an_interrupted_or_failed_run_is_not_saved() {
    let mut fixture = Fixture::new(Fail::Nothing);
    fixture.request.save = Some(SaveRequest::Source);
    let outcome = fixture
        .run_until_booted(|| {
            fixture.signal.send_replace(true);
        })
        .await;
    assert!(matches!(outcome, Err(RunError::Interrupted)));
    assert_discarded(&fixture.journal);

    let mut fixture = Fixture::new(Fail::VmExit);
    fixture.request.save = Some(SaveRequest::Source);
    assert!(matches!(fixture.run().await, Err(RunError::Vm(_))));
    assert_discarded(&fixture.journal);
}

#[tokio::test]
async fn nothing_is_saved_without_asking() {
    let fixture = Fixture::new(Fail::Nothing);
    fixture
        .run_until_booted(|| fixture.machine.shut_down())
        .await
        .unwrap();
    assert_discarded(&fixture.journal);
}

#[tokio::test]
async fn a_new_image_cannot_take_an_existing_or_unusable_name() {
    for name in ["gold", "a/b", "-x", "sour-run-1-0123abcd", ""] {
        let mut fixture = Fixture::new(Fail::Nothing);
        fixture.request.save = Some(SaveRequest::New(name.to_owned()));
        assert!(fixture.run().await.is_err(), "{name:?}");
        assert!(!fixture.journal.contains("tart clone"), "{name:?}");
    }
}

#[tokio::test]
async fn variables_stay_in_memory_when_the_vm_will_be_saved() {
    let mut fixture = Fixture::new(Fail::Nothing);
    env_policy(&fixture);
    fixture.request.save = Some(SaveRequest::Source);
    fixture.machine.answer();
    fixture
        .run_until("said VM ready", || fixture.machine.shut_down())
        .await
        .unwrap();
    assert!(fixture.machine.scripts()[0].contains("mount_tmpfs"));
}
