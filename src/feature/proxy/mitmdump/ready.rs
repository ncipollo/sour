use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::feature::proxy::ProxyError;
use crate::feature::proxy::mitmdump::files::io_error;

#[derive(Deserialize)]
struct ReadyLine {
    event: String,
    policy_sha256: String,
    port: u16,
}

/// Watches the decision log for the addon's `ready` line.
pub(super) struct ReadyLog {
    path: PathBuf,
    reader: BufReader<File>,
    policy_hash: String,
    partial: String,
}

impl ReadyLog {
    /// Must be opened before the proxy starts: lines already in the log are ignored.
    pub(super) fn open(path: &Path, policy_hash: String) -> Result<Self, ProxyError> {
        let open = || {
            let mut file = OpenOptions::new()
                .read(true)
                .append(true)
                .create(true)
                .mode(0o600)
                .open(path)?;
            file.seek(SeekFrom::End(0))?;
            Ok(file)
        };
        let file = open().map_err(|source| io_error(path, source))?;
        Ok(Self {
            path: path.to_owned(),
            reader: BufReader::new(file),
            policy_hash,
            partial: String::new(),
        })
    }

    /// The port the proxy listens on, once it reports having loaded this policy.
    pub(super) fn ready_port(&mut self) -> Result<Option<u16>, ProxyError> {
        loop {
            let read = self.reader.read_line(&mut self.partial);
            if read.map_err(|source| io_error(&self.path, source))? == 0 {
                return Ok(None);
            }
            if !self.partial.ends_with('\n') {
                return Ok(None);
            }
            let line = serde_json::from_str::<ReadyLine>(&self.partial);
            self.partial.clear();
            match line {
                Ok(line) if line.event == "ready" && line.policy_sha256 == self.policy_hash => {
                    return Ok(Some(line.port));
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Write;

    use super::*;

    #[test]
    fn accepts_only_a_new_complete_line_for_this_policy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log");
        let ready =
            |hash: &str| format!(r#"{{"event":"ready","policy_sha256":"{hash}","port":8}}"#) + "\n";
        fs::write(&path, ready("mine")).unwrap();
        let mut log = ReadyLog::open(&path, "mine".to_owned()).unwrap();
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        let mut append = |text: &str| file.write_all(text.as_bytes()).unwrap();

        assert_eq!(log.ready_port().unwrap(), None);
        append(&ready("other"));
        assert_eq!(log.ready_port().unwrap(), None);
        let line = ready("mine");
        append(&line[..10]);
        assert_eq!(log.ready_port().unwrap(), None);
        append(&line[10..]);
        assert_eq!(log.ready_port().unwrap(), Some(8));
    }
}
