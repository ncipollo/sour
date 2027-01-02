use super::*;

#[test]
fn debug_output_is_redacted() {
    let debug = format!("{:?}", Secret::new("hunter2".to_owned()));
    assert!(!debug.contains("hunter2"), "{debug}");
}
