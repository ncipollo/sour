use std::cell::RefCell;
use std::collections::HashMap;

use crate::feature::command::{CommandError, CommandOutput, CommandRunner};

/// A scripted runner. Commands it was not told about behave like a missing program.
#[derive(Default)]
pub(crate) struct FakeRunner {
    responses: HashMap<String, CommandOutput>,
    calls: RefCell<Vec<String>>,
}

impl FakeRunner {
    pub(crate) fn succeeds(self, command: &str, stdout: &str) -> Self {
        self.responds(command, true, stdout, "")
    }

    pub(crate) fn fails(self, command: &str, stderr: &str) -> Self {
        self.responds(command, false, "", stderr)
    }

    fn responds(mut self, command: &str, success: bool, stdout: &str, stderr: &str) -> Self {
        let output = CommandOutput {
            success,
            stdout: stdout.to_owned(),
            stderr: stderr.to_owned(),
        };
        self.responses.insert(command.to_owned(), output);
        self
    }

    pub(crate) fn calls(&self) -> Vec<String> {
        self.calls.borrow().clone()
    }
}

impl CommandRunner for FakeRunner {
    fn run(&self, program: &str, args: &[&str]) -> Result<CommandOutput, CommandError> {
        let command = [&[program], args].concat().join(" ");
        self.calls.borrow_mut().push(command.clone());
        // A key ending in `*` stands for every command that starts with the rest of it.
        let prefixed = || {
            self.responses.iter().find_map(|(key, output)| {
                let prefix = key.strip_suffix('*')?;
                command.starts_with(prefix).then_some(output)
            })
        };
        self.responses
            .get(&command)
            .or_else(prefixed)
            .cloned()
            .ok_or_else(|| CommandError::NotFound(program.to_owned()))
    }
}
