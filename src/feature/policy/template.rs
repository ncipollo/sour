//! The value of an injected header: literal text around references to secrets on the host.

use std::error::Error;
use std::fmt;

use serde::Deserialize;

const OPEN: &str = "${{";
const CLOSE: &str = "}}";

/// A parsed `inject.value`. It holds where secrets come from, never the secrets.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct ValueTemplate {
    parts: Vec<Part>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Literal(String),
    Reference(Source),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Source {
    /// `${{env:NAME}}`: a host environment variable.
    Env(String),
    /// `${{cmd:...}}`: the output of a shell command run on the host.
    Command(String),
}

impl ValueTemplate {
    pub fn parts(&self) -> &[Part] {
        &self.parts
    }
}

/// Messages never quote the value: it may be a key that was pasted in by mistake.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemplateError {
    NoReference,
    Unclosed,
    UnknownSource,
    InvalidVariable,
    EmptyCommand,
    InvalidLiteral,
}

impl fmt::Display for TemplateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoReference => {
                "`inject.value` must refer to a secret with `${{env:NAME}}` or `${{cmd:...}}`, \
                 not contain it"
            }
            Self::Unclosed => "`inject.value` has a `${{` without a closing `}}`",
            Self::UnknownSource => "a reference in `inject.value` must start with `env:` or `cmd:`",
            Self::InvalidVariable => "`inject.value` names an invalid environment variable",
            Self::EmptyCommand => "`inject.value` has an empty command",
            Self::InvalidLiteral => "`inject.value` may only contain printable ASCII",
        })
    }
}

impl Error for TemplateError {}

impl TryFrom<String> for ValueTemplate {
    type Error = TemplateError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let mut parts = Vec::new();
        let mut rest = text.as_str();
        while let Some((literal, reference)) = rest.split_once(OPEN) {
            let (body, after) = reference.split_once(CLOSE).ok_or(TemplateError::Unclosed)?;
            push_literal(&mut parts, literal)?;
            parts.push(Part::Reference(parse_source(body)?));
            rest = after;
        }
        if parts.is_empty() {
            return Err(TemplateError::NoReference);
        }
        push_literal(&mut parts, rest)?;
        Ok(Self { parts })
    }
}

fn push_literal(parts: &mut Vec<Part>, text: &str) -> Result<(), TemplateError> {
    if !text.bytes().all(|b| (b' '..=b'~').contains(&b)) {
        return Err(TemplateError::InvalidLiteral);
    }
    if !text.is_empty() {
        parts.push(Part::Literal(text.to_owned()));
    }
    Ok(())
}

fn parse_source(body: &str) -> Result<Source, TemplateError> {
    match body.split_once(':') {
        Some(("env", name)) if is_variable_name(name) => Ok(Source::Env(name.to_owned())),
        Some(("env", _)) => Err(TemplateError::InvalidVariable),
        Some(("cmd", command)) if !command.trim().is_empty() => {
            Ok(Source::Command(command.to_owned()))
        }
        Some(("cmd", _)) => Err(TemplateError::EmptyCommand),
        _ => Err(TemplateError::UnknownSource),
    }
}

fn is_variable_name(name: &str) -> bool {
    !name.starts_with(|c: char| c.is_ascii_digit())
        && !name.is_empty()
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<ValueTemplate, TemplateError> {
        ValueTemplate::try_from(text.to_owned())
    }

    #[test]
    fn splits_literals_and_references() {
        let template = parse("Bearer ${{env:API_KEY}}.${{cmd:gh auth token}}!").unwrap();
        assert_eq!(
            template.parts(),
            [
                Part::Literal("Bearer ".to_owned()),
                Part::Reference(Source::Env("API_KEY".to_owned())),
                Part::Literal(".".to_owned()),
                Part::Reference(Source::Command("gh auth token".to_owned())),
                Part::Literal("!".to_owned()),
            ]
        );
    }

    #[test]
    fn rejects_bad_values_without_quoting_them() {
        let cases = [
            ("", TemplateError::NoReference),
            ("Bearer hunter2", TemplateError::NoReference),
            ("hunter2 ${{env:A", TemplateError::Unclosed),
            ("${{hunter2}}", TemplateError::UnknownSource),
            ("${{keychain:hunter2}}", TemplateError::UnknownSource),
            ("${{env:}}", TemplateError::InvalidVariable),
            ("${{env:1A}}", TemplateError::InvalidVariable),
            ("${{env: A}}", TemplateError::InvalidVariable),
            ("${{cmd: }}", TemplateError::EmptyCommand),
            ("hunter2\n${{env:A}}", TemplateError::InvalidLiteral),
            ("${{env:A}}é", TemplateError::InvalidLiteral),
        ];
        for (text, expected) in cases {
            let error = parse(text).unwrap_err();
            assert_eq!(error, expected, "{text:?}");
            assert!(!error.to_string().contains("hunter2"), "{error}");
        }
    }
}
