//! What the user leaves out of the copies.

use serde::{Deserialize, Serialize};
use std::path::Path;

/// A path, which leaves out that file or folder, or a name such as `*.iso` or
/// `node_modules`, which leaves out everything called that. In a name, `*`
/// stands for any text and `?` for one character.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Exclusion(String);

impl Exclusion {
    /// Reads what the user typed or picked. `None` for something that would
    /// match nothing, or everything.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let is_path = Path::new(text).is_absolute();
        let has_separator = text.contains(['/', std::path::MAIN_SEPARATOR]);
        let covers_everything = text.chars().all(|c| "*?./\\".contains(c));

        (!text.is_empty() && !covers_everything && (is_path || !has_separator))
            .then(|| Self(text.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn is_path(&self) -> bool {
        Path::new(&self.0).is_absolute()
    }

    /// Does this leave out `path` itself? A walk that never enters an excluded
    /// folder needs nothing more.
    pub fn covers(&self, path: &Path) -> bool {
        if self.is_path() {
            return path == Path::new(&self.0);
        }
        path.file_name()
            .is_some_and(|name| matches(&self.0, &name.to_string_lossy()))
    }

    /// The same rule in restic's pattern language.
    pub fn pattern(&self) -> String {
        if self.is_path() {
            return literal(&self.0);
        }
        // restic reads `[` as a set, `\` as an escape and a leading `!` as
        // "put it back". Here they are characters like any other.
        let escaped = escape(&self.0, &['[', '\\']);
        match escaped.strip_prefix('!') {
            Some(rest) => format!("[!]{rest}"),
            None => escaped,
        }
    }
}

/// The restic pattern that matches exactly `path`.
pub fn literal(path: &str) -> String {
    // On Windows `\` separates folders, and restic turns it into `/` itself.
    if cfg!(windows) {
        escape(path, &[])
    } else {
        escape(path, &['*', '?', '[', '\\'])
    }
}

/// Puts a `\` before each of the `special` characters.
pub fn escape(text: &str, special: &[char]) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        if special.contains(&c) {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

/// Matches `name` against a pattern of `*` and `?`.
fn matches(pattern: &str, name: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let name: Vec<char> = name.chars().collect();
    let (mut p, mut n) = (0, 0);
    // Where the last `*` was and how much of the name it has taken so far.
    let mut star = None;

    while n < name.len() {
        if pattern.get(p) == Some(&'*') {
            star = Some((p, n));
            p += 1;
        } else if pattern.get(p).is_some_and(|c| *c == '?' || *c == name[n]) {
            p += 1;
            n += 1;
        } else if let Some((star_p, star_n)) = star {
            star = Some((star_p, star_n + 1));
            p = star_p + 1;
            n = star_n + 1;
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_with_stars_and_question_marks() {
        assert!(matches("*.iso", "arch.iso"));
        assert!(matches("*.iso", ".iso.iso"));
        assert!(!matches("*.iso", "arch.iso.part"));
        assert!(matches("a*b*c", "a-b-b-c"));
        assert!(!matches("a*b*c", "a-c-b"));
        assert!(matches("caf?", "café"));
        assert!(!matches("node_modules", "node_modules2"));
        assert!(matches("*", ""));
    }

    #[test]
    fn useless_or_dangerous_exclusions_are_refused() {
        for text in ["", "  ", "*", "**", "*.*", "/", ".", "some/folder"] {
            assert_eq!(Exclusion::parse(text), None, "{text:?}");
        }
        assert_eq!(Exclusion::parse(" *.iso ").unwrap().as_str(), "*.iso");
    }

    #[cfg(unix)]
    #[test]
    fn restic_gets_the_same_rule() {
        let pattern = |text| Exclusion::parse(text).unwrap().pattern();

        assert_eq!(pattern("*.iso"), "*.iso");
        assert_eq!(pattern("[draft] *"), "\\[draft] *");
        assert_eq!(pattern("!important"), "[!]important");
        assert_eq!(pattern("/home/a/[x] *"), "/home/a/\\[x] \\*");

        let folder = Exclusion::parse("/home/a").unwrap();
        assert!(folder.covers(Path::new("/home/a")));
        assert!(!folder.covers(Path::new("/home/ab")));
    }
}
