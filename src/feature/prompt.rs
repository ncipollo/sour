//! Yes-or-no questions for the person at the terminal.

use std::io::{self, BufRead, Write};

/// No answer means no.
pub fn confirms(
    question: &str,
    input: &mut dyn BufRead,
    output: &mut dyn Write,
) -> io::Result<bool> {
    write!(output, "{question} [y/N] ")?;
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

    #[test]
    fn only_a_yes_confirms() {
        for (answer, expected) in [
            ("y\n", true),
            ("Y\n", true),
            ("yes\n", true),
            ("n\n", false),
            ("\n", false),
            ("", false),
        ] {
            let mut output = Vec::new();
            let confirmed = confirms("Sure?", &mut answer.as_bytes(), &mut output).unwrap();
            assert_eq!(confirmed, expected, "{answer:?}");
            assert!(
                String::from_utf8(output)
                    .unwrap()
                    .starts_with("Sure? [y/N] ")
            );
        }
    }
}
