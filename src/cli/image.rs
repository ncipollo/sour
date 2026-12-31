use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Subcommand, ValueEnum};

use crate::cli::report;
use crate::feature::command::SystemRunner;
use crate::feature::data_dir::data_dir;
use crate::feature::doctor::{Context, DEFAULT_IMAGE, Platform};
use crate::feature::image::{self, BuildOptions, Flavor, Os};

#[derive(Args)]
pub struct ImageArgs {
    #[command(subcommand)]
    command: ImageCommand,
}

#[derive(Subcommand)]
enum ImageCommand {
    /// Build the golden VM image.
    Build {
        /// The upstream image to start from.
        #[arg(long, value_enum, default_value_t = FlavorArg::Base)]
        flavor: FlavorArg,
        /// The macOS version of the upstream image.
        #[arg(long, value_enum, default_value_t = OsArg::GoldenGate)]
        os: OsArg,
        /// Name of the local image [default: sour-golden-<flavor>, or
        /// sour-golden-<os>-<flavor> for another version than golden-gate].
        #[arg(long)]
        name: Option<String>,
        /// Replace an existing image without asking.
        #[arg(long)]
        yes: bool,
        /// A file describing the image: its name, flavor, packages, setup scripts and what they
        /// may reach.
        #[arg(long, conflicts_with_all = ["flavor", "os", "name"])]
        file: Option<PathBuf>,
        /// Use the cached copy of a repository the file extends, without fetching.
        #[arg(long, requires = "file")]
        offline: bool,
    },
    /// Used by the build script: create the proxy CA and print the certificate's path.
    #[command(hide = true)]
    EnsureCa,
    /// Used by the build script: run a VM with no network access until it shuts down.
    #[command(hide = true)]
    Boot { name: String },
    /// Used by the build script: apply an image definition to a VM, behind the proxy.
    #[command(hide = true)]
    Install {
        name: String,
        #[arg(long)]
        file: PathBuf,
        /// The commit of the extended repository to use.
        #[arg(long)]
        base_commit: Option<String>,
        /// The name the image gets when the build ends.
        #[arg(long)]
        image: Option<String>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum FlavorArg {
    Base,
    Xcode,
}

impl From<FlavorArg> for Flavor {
    fn from(flavor: FlavorArg) -> Self {
        match flavor {
            FlavorArg::Base => Self::Base,
            FlavorArg::Xcode => Self::Xcode,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum OsArg {
    Sonoma,
    Sequoia,
    Tahoe,
    GoldenGate,
}

impl From<OsArg> for Os {
    fn from(os: OsArg) -> Self {
        match os {
            OsArg::Sonoma => Self::Sonoma,
            OsArg::Sequoia => Self::Sequoia,
            OsArg::Tahoe => Self::Tahoe,
            OsArg::GoldenGate => Self::GoldenGate,
        }
    }
}

pub fn run(args: ImageArgs) -> ExitCode {
    match args.command {
        ImageCommand::Build {
            flavor,
            os,
            name,
            yes,
            file,
            offline,
        } => report(build(BuildOptions {
            flavor: flavor.into(),
            os: os.into(),
            name,
            assume_yes: yes,
            definition: file,
            offline,
        })),
        ImageCommand::EnsureCa => report(image::ensure_ca().map(|path| print_path(&path))),
        ImageCommand::Boot { name } => report(image::boot(&name)),
        ImageCommand::Install {
            name,
            file,
            base_commit,
            image,
        } => report(image::install(
            &name,
            &file,
            base_commit.as_deref(),
            image.as_deref(),
        )),
    }
}

fn build(options: BuildOptions) -> Result<(), image::ImageError> {
    let context = Context {
        runner: &SystemRunner,
        platform: Platform::current(),
        data_dir: data_dir(),
        image: DEFAULT_IMAGE.to_owned(),
    };
    image::build(&context, &options)
}

fn print_path(path: &Path) {
    println!("{}", path.display());
}
