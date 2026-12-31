use std::path::{Path, PathBuf};

use crate::feature::data_dir;

/// The `mitmdump` to run: the one `sour setup` installed under the data directory, or else the one
/// on `PATH`.
pub fn program(data_dir: Option<&Path>) -> PathBuf {
    data_dir
        .map(data_dir::managed_mitmdump)
        .filter(|managed| managed.is_file())
        .unwrap_or_else(|| PathBuf::from("mitmdump"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn prefers_the_installed_copy() {
        let dir = tempfile::tempdir().unwrap();
        let managed = data_dir::managed_mitmdump(dir.path());
        fs::create_dir_all(managed.parent().unwrap()).unwrap();
        fs::write(&managed, "").unwrap();
        assert_eq!(program(Some(dir.path())), managed);
    }

    #[test]
    fn otherwise_uses_path() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(program(Some(dir.path())), Path::new("mitmdump"));
        assert_eq!(program(None), Path::new("mitmdump"));
    }
}
