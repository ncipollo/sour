//! The values of `[[inject]]` rules. A variable is read once, when the run starts. A command runs
//! when a request needs its value, so a token that is refreshed on the host reaches a running VM.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant};

use tokio::sync::Mutex;
use tokio::time;

use crate::feature::policy::{CompiledInjection, Injection, Part, Source};
use crate::feature::secrets::{
    Errors, Problem, Secret, SecretError, Variables, error, read_command, read_variable,
};

/// A command that takes longer than this fails, so that a hanging one cannot hold requests.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(30);
/// One `git` or `gh` operation makes many requests. They share the output of one command, and so
/// does whatever asks within this time afterwards. A failure is shared the same way.
const REUSE_FOR: Duration = Duration::from_secs(10);

struct Rule {
    /// As the compiled policy names it.
    host: String,
    header: String,
    injection: Injection,
}

type Output = Option<(Instant, Result<String, Problem>)>;

/// What the proxy asks for the value of a header. Has no `Display`, and its `Debug` shows no value.
pub struct Injector {
    rules: Vec<Rule>,
    variables: HashMap<String, String>,
    /// One slot for each command. Whoever holds a slot's lock is running its command, and whoever
    /// waits for the lock then finds the output.
    commands: StdMutex<HashMap<String, Arc<Mutex<Output>>>>,
    reuse_for: Duration,
    timeout: Duration,
}

impl fmt::Debug for Injector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Injector")
            .field("rules", &self.rules.len())
            .finish_non_exhaustive()
    }
}

impl Injector {
    /// Reads every variable and runs every command once, so that a missing one stops the run
    /// before anything is created. `compiled` names the hosts as the proxy does, in the order of
    /// `injections`.
    pub async fn prepare(
        injections: &[Injection],
        compiled: &[CompiledInjection],
        variables: &Variables<'_>,
    ) -> Result<Self, SecretError> {
        let injector = Self::new(injections, compiled, read_variables(injections, variables)?);
        injector.run_commands().await?;
        Ok(injector)
    }

    fn new(
        injections: &[Injection],
        compiled: &[CompiledInjection],
        variables: HashMap<String, String>,
    ) -> Self {
        let rules = injections.iter().zip(compiled).map(|(injection, at)| Rule {
            host: at.host.clone(),
            header: at.header.to_ascii_lowercase(),
            injection: injection.clone(),
        });
        Self {
            rules: rules.collect(),
            variables,
            commands: StdMutex::default(),
            reuse_for: REUSE_FOR,
            timeout: COMMAND_TIMEOUT,
        }
    }

    #[cfg(test)]
    fn timing(mut self, reuse_for: Duration, timeout: Duration) -> Self {
        self.reuse_for = reuse_for;
        self.timeout = timeout;
        self
    }

    /// The first run of each command, with its errors shown, for the user who just started `sour`.
    async fn run_commands(&self) -> Result<(), SecretError> {
        for rule in &self.rules {
            let Injection { host, header, .. } = &rule.injection;
            for command in commands(&rule.injection) {
                let slot = self.slot(command);
                let mut output = slot.lock().await;
                if output.is_none() {
                    let value = read_command(command, Errors::Show).await;
                    *output = Some((Instant::now(), value.clone()));
                    let source = Source::Command(command.to_owned());
                    value.map_err(|problem| error(&source, host, header, problem))?;
                }
            }
        }
        Ok(())
    }

    fn slot(&self, command: &str) -> Arc<Mutex<Output>> {
        let mut slots = self.commands.lock().unwrap_or_else(|e| e.into_inner());
        Arc::clone(slots.entry(command.to_owned()).or_default())
    }

    /// The finished value of the rule for this header of this host. Runs a command only if its
    /// output is not recent. A failure says so on the terminal, once for each run of the command.
    pub async fn value(&self, host: &str, header: &str) -> Result<Secret, SecretError> {
        let rule = self
            .rules
            .iter()
            .find(|rule| rule.host == host && rule.header.eq_ignore_ascii_case(header))
            .ok_or_else(|| SecretError::NoRule {
                host: host.to_owned(),
                header: header.to_owned(),
            })?;
        let Injection { host, header, .. } = &rule.injection;
        let mut value = String::new();
        for part in rule.injection.value.parts() {
            match part {
                Part::Literal(text) => value.push_str(text),
                Part::Reference(Source::Env(name)) => value.push_str(&self.variables[name]),
                Part::Reference(source @ Source::Command(command)) => {
                    let (output, fresh) = self.command(command).await;
                    match output {
                        Ok(text) => value.push_str(&text),
                        Err(problem) => {
                            let failure = error(source, host, header, problem);
                            if fresh {
                                eprintln!("sour: {failure}");
                            }
                            return Err(failure);
                        }
                    }
                }
            }
        }
        Ok(Secret::new(value))
    }

    /// The output, and whether this call ran the command.
    async fn command(&self, command: &str) -> (Result<String, Problem>, bool) {
        let slot = self.slot(command);
        let mut output = slot.lock().await;
        if let Some((at, value)) = &*output
            && at.elapsed() < self.reuse_for
        {
            return (value.clone(), false);
        }
        let ran = time::timeout(self.timeout, read_command(command, Errors::Hide)).await;
        let value = ran.unwrap_or(Err(Problem::TimedOut));
        *output = Some((Instant::now(), value.clone()));
        (value, true)
    }
}

fn read_variables(
    injections: &[Injection],
    variables: &Variables<'_>,
) -> Result<HashMap<String, String>, SecretError> {
    let mut read = HashMap::new();
    for injection in injections {
        for part in injection.value.parts() {
            if let Part::Reference(source @ Source::Env(name)) = part
                && !read.contains_key(name)
            {
                let value = read_variable(name, variables).map_err(|problem| {
                    error(source, &injection.host, &injection.header, problem)
                })?;
                read.insert(name.clone(), value);
            }
        }
    }
    Ok(read)
}

fn commands(injection: &Injection) -> impl Iterator<Item = &str> {
    injection
        .value
        .parts()
        .iter()
        .filter_map(|part| match part {
            Part::Reference(Source::Command(command)) => Some(command.as_str()),
            _ => None,
        })
}

#[cfg(test)]
mod tests;
