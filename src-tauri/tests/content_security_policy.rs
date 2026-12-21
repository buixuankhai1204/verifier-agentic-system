use std::collections::HashMap;

fn directives() -> HashMap<String, Vec<String>> {
    let config: serde_json::Value =
        serde_json::from_str(include_str!("../tauri.conf.json")).expect("valid config");
    config["app"]["security"]["csp"]
        .as_str()
        .expect("a content security policy is set")
        .split(';')
        .filter_map(|directive| {
            let mut words = directive.split_whitespace().map(str::to_owned);
            words.next().map(|name| (name, words.collect()))
        })
        .collect()
}

#[test]
fn everything_not_listed_is_refused() {
    assert_eq!(directives()["default-src"], ["'none'"]);
}

#[test]
fn no_directive_allows_remote_or_inline_content() {
    let allowed = ["'none'", "'self'", "ipc:", "http://ipc.localhost"];
    for (name, sources) in directives() {
        for source in sources {
            assert!(allowed.contains(&source.as_str()), "{name} allows {source}");
        }
    }
}
