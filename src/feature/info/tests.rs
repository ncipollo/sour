use std::collections::HashSet;

use super::*;
use crate::feature::image::definition;
use crate::feature::policy;

/// The contents of every ```` ```toml ```` block on a page.
fn toml_blocks(page: &str) -> Vec<String> {
    page.split("```toml\n")
        .skip(1)
        .map(|rest| rest.split("```").next().unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn names_are_unique_and_lowercase() {
    let names = names();
    let unique: HashSet<_> = names.iter().collect();
    assert_eq!(unique.len(), names.len());
    for name in names {
        assert!(name.chars().all(|c| c.is_ascii_lowercase()), "{name}");
    }
}

#[test]
fn every_topic_has_a_summary_and_a_page() {
    for t in TOPICS {
        assert!(!t.summary.is_empty(), "{}", t.name);
        assert!(!t.page.trim().is_empty(), "{}", t.name);
        assert_eq!(topic(t.name), Some(t.page));
    }
    assert_eq!(topic("bogus"), None);
}

#[test]
fn directory_lists_every_topic() {
    let directory = directory();
    for t in TOPICS {
        assert!(directory.contains(t.name) && directory.contains(t.summary));
    }
    assert!(directory.contains("run: sour info <topic>"));
}

#[test]
fn example_policies_compile() {
    for t in TOPICS {
        for block in toml_blocks(t.page) {
            // An image definition has rules of its own, but is not a policy.
            if block.contains("packages = ") {
                let parsed = definition::parse(&block, &|_| Ok(String::new()));
                assert!(parsed.is_ok(), "{}: {:?}\n{block}", t.name, parsed.err());
                continue;
            }
            let compiled = policy::parse(&block).and_then(|mut source| {
                // The files a page's example includes exist only in its prose.
                source.include.clear();
                source.extends = None;
                policy::compile(&source)
            });
            assert!(
                compiled.is_ok(),
                "{}: {:?}\n{block}",
                t.name,
                compiled.err()
            );
        }
    }
    for name in ["policy", "secrets"] {
        assert!(!toml_blocks(topic(name).unwrap()).is_empty(), "{name}");
    }
}

#[test]
fn pages_state_the_safety_rules() {
    assert!(topic("image").unwrap().contains("Never publish"));
    assert!(
        topic("secrets")
            .unwrap()
            .contains("`cmd:` runs on the host")
    );
}
