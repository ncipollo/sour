//! HTTP methods, in rules and in destinations.

use std::collections::BTreeSet;

use crate::feature::policy::PolicyError;
use crate::feature::policy::RuleError;
use crate::feature::policy::token::is_token;

/// Asks for a tunnel rather than doing anything, so rules cannot name it.
const CONNECT: &str = "CONNECT";

/// The method uppercased, or `None` for `CONNECT`, which is matched like no method at all.
pub(super) fn request_method(method: &str) -> Result<Option<String>, PolicyError> {
    let upper = method.to_ascii_uppercase();
    if !is_token(method) {
        return Err(RuleError::InvalidMethod(method.to_owned()).into());
    }
    Ok((upper != CONNECT).then_some(upper))
}

/// Validates the `methods` of a rule: uppercased, sorted and without duplicates.
pub(super) fn compile_methods(
    host: &str,
    methods: Option<&[String]>,
) -> Result<Option<Vec<String>>, PolicyError> {
    let Some(methods) = methods else {
        return Ok(None);
    };
    if methods.is_empty() {
        return Err(RuleError::NoMethods(host.to_owned()).into());
    }
    let compiled: BTreeSet<String> = methods
        .iter()
        .map(|method| {
            request_method(method)?
                .ok_or_else(|| PolicyError::from(RuleError::InvalidMethod(method.clone())))
        })
        .collect::<Result<_, _>>()?;
    Ok(Some(compiled.into_iter().collect()))
}
