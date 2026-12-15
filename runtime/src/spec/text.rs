//! Declared texts: paragraphs, and `{{NAME}}` placeholders filled from the answers.

use serde::Deserialize;

/// A text of the yaml. The lines of each paragraph are joined, so the text shown and its msgid
/// match however the yaml wraps it.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(from = "String")]
pub struct Text(String);

impl From<String> for Text {
    fn from(s: String) -> Text {
        let joined = s
            .split("\n\n")
            .map(|p| p.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|p| !p.is_empty())
            .collect::<Vec<_>>();
        Text(joined.join("\n\n"))
    }
}

impl std::fmt::Display for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::ops::Deref for Text {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

/// The first paragraph, and the rest.
pub fn split(s: &str) -> (&str, &str) {
    match s.split_once("\n\n") {
        Some((head, body)) => (head, body),
        None => (s, ""),
    }
}

/// Fills `{{NAME}}` from `get`, an unanswered name stays empty.
pub fn expand(s: &str, get: impl Fn(&str) -> String) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find("{{") {
        let Some(j) = rest[i..].find("}}") else { break };
        out.push_str(&rest[..i]);
        out.push_str(&get(rest[i + 2..i + j].trim()));
        rest = &rest[i + j + 2..];
    }
    out + rest
}

/// Each `{{NAME}}` once, in order.
pub fn names(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = s;
    while let Some(i) = rest.find("{{") {
        let Some(j) = rest[i..].find("}}") else { break };
        let name = rest[i + 2..i + j].trim().to_string();
        if !out.contains(&name) {
            out.push(name);
        }
        rest = &rest[i + j + 2..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reflows_paragraphs_and_fills_names() {
        assert_eq!(&*Text::from("A\n  b\n\n\n c\n".to_string()), "A b\n\nc");
        assert_eq!(
            split("Head\n\nBody one\n\nBody two"),
            ("Head", "Body one\n\nBody two")
        );
        assert_eq!(split("Only"), ("Only", ""));
        assert_eq!(
            expand("On {{ DISK }} for {{USER}} {{", |n| n.to_lowercase()),
            "On disk for user {{"
        );
        assert_eq!(names("{{A}} and {{B}}, {{A}} again"), ["A", "B"]);
    }
}
