use std::process::ExitCode;

use clap::{Args, Subcommand, ValueEnum};

use crate::cli::report;
use crate::feature::data_dir::data_dir;
use crate::feature::logs::{self, DEFAULT_LIMIT, Filter, LogsError, Outcome, Page, render};

#[derive(Args)]
pub struct LogsArgs {
    #[command(subcommand)]
    command: LogsCommand,
}

#[derive(Subcommand)]
enum LogsCommand {
    /// List runs and image builds, newest first, with their image and policy.
    Runs {
        #[command(flatten)]
        filter: FilterArgs,
        #[command(flatten)]
        output: OutputArgs,
    },
    /// Count requests by destination and outcome.
    Summary {
        #[command(flatten)]
        filter: FilterArgs,
        #[command(flatten)]
        output: OutputArgs,
    },
    /// List requests, newest first.
    Search {
        #[command(flatten)]
        filter: FilterArgs,
        #[command(flatten)]
        output: OutputArgs,
    },
}

#[derive(Args)]
struct FilterArgs {
    /// A run id, or its VM's name (sour-run-<id>).
    #[arg(long)]
    run: Option<String>,
    /// An image that a run cloned, built or saved. A name that was reused matches every run that
    /// used it, so narrow it with --since.
    #[arg(long)]
    image: Option<String>,
    /// An exact host, or *.domain for its subdomains.
    #[arg(long)]
    host: Option<String>,
    /// An exact path, or a prefix ending in /*.
    #[arg(long)]
    path: Option<String>,
    /// An HTTP method, such as GET.
    #[arg(long)]
    method: Option<String>,
    /// Only requests that were allowed or denied.
    #[arg(long, value_enum)]
    outcome: Option<OutcomeArg>,
    /// From this UTC time on: a date (2026-12-30) or a date and time (2026-12-30T15:00).
    #[arg(long)]
    since: Option<String>,
    /// Before this UTC time.
    #[arg(long)]
    until: Option<String>,
    /// Also show the CONNECT row that an HTTPS request's own row repeats.
    #[arg(long)]
    connects: bool,
}

#[derive(Args)]
struct OutputArgs {
    /// Print JSON, for programs.
    #[arg(long)]
    json: bool,
    /// The most rows to print.
    #[arg(long, default_value_t = DEFAULT_LIMIT, value_parser = clap::value_parser!(u32).range(1..=100_000))]
    limit: u32,
}

#[derive(Clone, Copy, ValueEnum)]
enum OutcomeArg {
    Allowed,
    Denied,
}

impl From<FilterArgs> for Filter {
    fn from(args: FilterArgs) -> Self {
        Self {
            run: args.run,
            image: args.image,
            host: args.host,
            path: args.path,
            method: args.method,
            outcome: args.outcome.map(|outcome| match outcome {
                OutcomeArg::Allowed => Outcome::Allowed,
                OutcomeArg::Denied => Outcome::Denied,
            }),
            since: args.since,
            until: args.until,
            connects: args.connects,
        }
    }
}

pub fn run(args: LogsArgs) -> ExitCode {
    report(print(args.command))
}

fn print(command: LogsCommand) -> Result<(), LogsError> {
    let data_dir = data_dir().ok_or(LogsError::NoHome)?;
    match command {
        LogsCommand::Runs { filter, output } => {
            let page = logs::runs(&data_dir, &filter.into(), output.limit)?;
            show(&page, &output, render::runs);
        }
        LogsCommand::Summary { filter, output } => {
            let page = logs::summary(&data_dir, &filter.into(), output.limit)?;
            show(&page, &output, render::summary);
        }
        LogsCommand::Search { filter, output } => {
            let page = logs::search(&data_dir, &filter.into(), output.limit)?;
            show(&page, &output, render::search);
        }
    }
    Ok(())
}

fn show<T: serde::Serialize>(page: &Page<T>, output: &OutputArgs, text: fn(&Page<T>) -> String) {
    if output.json {
        println!("{}", render::json(page));
        return;
    }
    print!("{}", text(page));
    if let Some(note) = render::truncation(page) {
        eprintln!("sour: {note}");
    }
}
