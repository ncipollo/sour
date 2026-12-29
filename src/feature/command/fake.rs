use std::collections::HashMap;

use crate::feature::command::{CommandError, CommandOutput, CommandRunner};

/// A scripted runner. Commands it was not told about behave like a missing program.
#[derive(Default)]
pub(crate) struct FakeRunner {
    responses: HashMap<String, CommandOutput>,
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
}

impl CommandRunner for FakeRunner {
    fn run(&self, program: &str, args: &[&str]) -> Result<CommandOutput, CommandError> {
        let command = [&[program], args].concat().join(" ");
        self.responses
            .get(&command)
            .cloned()
            .ok_or_else(|| CommandError::NotFound(program.to_owned()))
    }
}
