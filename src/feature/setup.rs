//! Gets a Mac ready to run `sour`: the tools first, then the golden image.
//!
//! `scripts/setup.sh` installs and upgrades the tools.

mod error;
#[cfg(test)]
mod script_tests;

use std::io::{self, BufRead, Write};
use std::process::Command;

use crate::feature::command::CommandRunner;
use crate::feature::doctor::{self, Context, DEFAULT_IMAGE};
use crate::feature::image::{self, BuildOptions};
use crate::feature::vm::tart;

pub use error::SetupError;

const SCRIPT: &str = include_str!("../../scripts/setup.sh");

pub fn run(context: &Context) -> Result<(), SetupError> {
    doctor::require_supported_host(&context.platform)?;
    install_tools()?;
    // What was left alone, or could not be upgraded far enough, fails here.
    doctor::require_for_image_build(context)?;
    offer_image(
        context.runner,
        &mut io::stdin().lock(),
        &mut io::stdout(),
        || image::build(context, &BuildOptions::default()),
    )
}

fn install_tools() -> Result<(), SetupError> {
    let status = Command::new("bash")
        .args(["-c", SCRIPT, "setup.sh"])
        .status()
        .map_err(SetupError::Start)?;
    if status.success() {
        Ok(())
    } else {
        Err(SetupError::Script(status))
    }
}

/// Offers to build the golden image if there is none.
fn offer_image(
    runner: &dyn CommandRunner,
    input: &mut dyn BufRead,
    output: &mut dyn Write,
    build: impl FnOnce() -> Result<(), image::ImageError>,
) -> Result<(), SetupError> {
    let vms = tart::list(runner)?;
    if vms
        .iter()
        .any(|vm| vm.is_local() && vm.name == DEFAULT_IMAGE)
    {
        writeln!(output, "The golden image {DEFAULT_IMAGE} exists.")?;
    } else if confirms_build(input, output)? {
        build()?;
    } else {
        writeln!(output, "Build it later with: sour image build")?;
    }
    Ok(())
}

/// No answer means no.
fn confirms_build(input: &mut dyn BufRead, output: &mut dyn Write) -> io::Result<bool> {
    write!(
        output,
        "There is no golden image yet. Building it downloads about 34 GB. Build it now? [y/N] "
    )?;
    output.flush()?;
    let mut answer = String::new();
    if input.read_line(&mut answer)? == 0 {
        writeln!(output)?;
    }
    Ok(matches!(answer.trim(), "y" | "Y" | "yes"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature::command::fake::FakeRunner;

    /// Returns what was printed and whether the image was built.
    fn offer(vms: &str, answer: &str) -> (String, bool) {
        let runner = FakeRunner::default().succeeds("tart list --format json", vms);
        let mut output = Vec::new();
        let mut built = false;
        offer_image(&runner, &mut answer.as_bytes(), &mut output, || {
            built = true;
            Ok(())
        })
        .unwrap();
        (String::from_utf8(output).unwrap(), built)
    }

    #[test]
    fn an_existing_image_is_not_asked_about() {
        let vms = r#"[{"Name":"sour-golden-base","Source":"local","Running":false}]"#;
        let (output, built) = offer(vms, "y\n");
        assert!(!built);
        assert!(output.contains("exists"), "{output}");
        assert!(!output.contains("[y/N]"), "{output}");
    }

    #[test]
    fn builds_when_told_to() {
        for answer in ["y\n", "Y\n", "yes\n"] {
            assert!(offer("[]", answer).1, "{answer:?}");
        }
    }

    #[test]
    fn otherwise_says_how_to_build_later() {
        for answer in ["n\n", "\n", "nope\n", ""] {
            let (output, built) = offer("[]", answer);
            assert!(!built, "{answer:?}");
            assert!(output.contains("sour image build"), "{output}");
        }
    }
}
