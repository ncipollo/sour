use std::process::ExitCode;

use clap::{Args, ValueEnum};

use crate::feature::info;

#[derive(Args)]
pub struct InfoArgs {
    /// The topic to show. Omit to list them.
    #[arg(value_enum)]
    topic: Option<InfoTopic>,
}

/// Must match `info::TOPICS`; a test checks it.
#[derive(Clone, Copy, ValueEnum)]
enum InfoTopic {
    General,
    Setup,
    Config,
    Image,
    Policy,
    Secrets,
    Run,
    Volume,
    Discover,
    Logs,
}

impl InfoTopic {
    fn page(self) -> &'static str {
        let value = self.to_possible_value();
        value
            .and_then(|value| info::topic(value.get_name()))
            .expect("every InfoTopic has a page")
    }
}

pub fn run(args: InfoArgs) -> ExitCode {
    match args.topic {
        Some(topic) => print!("{}", topic.page()),
        None => print!("{}", info::directory()),
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use clap::error::ErrorKind;
    use clap::{Command, CommandFactory, Parser};

    use super::*;
    use crate::cli::router::Cli;

    #[test]
    fn topics_match_the_registry() {
        let variants: Vec<String> = InfoTopic::value_variants()
            .iter()
            .filter_map(|topic| topic.to_possible_value())
            .map(|value| value.get_name().to_owned())
            .collect();
        assert_eq!(variants, info::names());
    }

    #[test]
    fn unknown_topic_exits_2() {
        let error = Cli::try_parse_from(["sour", "info", "bogus"])
            .err()
            .expect("should not parse");
        assert_eq!(error.kind(), ErrorKind::InvalidValue);
        assert_eq!(error.exit_code(), 2);
    }

    /// The topic that documents a command, by the path of its subcommand names.
    fn topic_for(path: &str) -> Option<&'static str> {
        match path {
            "run" | "exec" => Some("run"),
            "setup" | "doctor" => Some("setup"),
            "image build" | "storage set" | "storage show" | "storage reset" => Some("image"),
            "policy check" => Some("policy"),
            "volume create" | "volume list" | "volume delete" => Some("volume"),
            "logs runs" | "logs summary" | "logs search" => Some("logs"),
            "info" => Some("general"),
            _ => None,
        }
    }

    fn visible_leaves(command: &Command, path: &str, leaves: &mut Vec<(String, Command)>) {
        let children: Vec<&Command> = command
            .get_subcommands()
            .filter(|child| !child.is_hide_set() && child.get_name() != "help")
            .collect();
        if children.is_empty() {
            leaves.push((path.to_owned(), command.clone()));
        }
        for child in children {
            let child_path = format!("{path} {}", child.get_name());
            visible_leaves(child, child_path.trim(), leaves);
        }
    }

    /// Fails when a command or flag is added without documenting it.
    #[test]
    fn pages_document_every_command_and_flag() {
        let mut leaves = Vec::new();
        visible_leaves(&Cli::command(), "", &mut leaves);
        for (path, command) in leaves {
            let topic = topic_for(&path).unwrap_or_else(|| panic!("no topic for `{path}`"));
            let page = info::topic(topic).expect("topic exists");
            assert!(page.contains(&format!("sour {path}")), "{topic}: {path}");
            let flags = command.get_arguments().filter_map(|arg| arg.get_long());
            for flag in flags.filter(|&flag| flag != "help" && flag != "version") {
                assert!(page.contains(&format!("--{flag}")), "{topic}: --{flag}");
            }
        }
    }
}
