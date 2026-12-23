//! What the user leaves out of the copies.

use super::files::has_plain_name;
use serde::{Deserialize, Serialize};
use std::path::{MAIN_SEPARATOR, Path, PathBuf};

/// A path, which leaves out that file or folder, or a name such as `*.iso` or
/// `node_modules`, which leaves out everything called that. In a name, `*`
/// stands for any text and `?` for one character.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Exclusion(String);

impl Exclusion {
    /// Reads what the user typed or picked. `None` for something that would
    /// match nothing, or everything.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let is_path = Path::new(text).is_absolute();
        let has_separator = text.contains(['/', MAIN_SEPARATOR]);
        let covers_everything = text.chars().all(|c| "*?./\\".contains(c));

        (!text.is_empty() && !covers_everything && (is_path || !has_separator))
            .then(|| Self(text.to_string()))
    }

    /// The rule that leaves out exactly this file or folder, whose name may begin
    /// or end with a space. `None` for a name that cannot be written down.
    pub fn of_path(path: &Path) -> Option<Self> {
        let is_one = path.is_absolute() && path.parent().is_some() && has_plain_name(path);
        is_one.then(|| Self(path.to_string_lossy().into_owned()))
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

    /// Is this the address of `folder`, or of a folder around it?
    pub fn holds(&self, folder: &Path) -> bool {
        self.is_path() && folder.starts_with(&self.0)
    }

    /// The same rule in restic's pattern language, for a copy of `folders`.
    ///
    /// restic also looks for a bare name in the parents of a folder it copies,
    /// and then leaves out all of it. So a name is looked for below each folder
    /// only, and an address never covers a folder that was chosen.
    pub fn patterns(&self, folders: &[PathBuf]) -> Vec<String> {
        if self.is_path() {
            let covers = folders.iter().any(|folder| self.holds(folder));
            return if covers {
                Vec::new()
            } else {
                vec![literal(&self.0)]
            };
        }
        // restic reads `[` as a set and `\` as an escape. Here they are
        // characters like any other.
        below_each(folders, &escape(&self.0, &['[', '\\'])).collect()
    }
}

/// The restic patterns that match a `name`, itself a pattern, anywhere below each of
/// these folders.
pub fn below_each(folders: &[PathBuf], name: &str) -> impl Iterator<Item = String> {
    let folders = folders.iter().filter_map(|folder| folder.to_str());
    folders.map(move |folder| {
        let folder = literal(folder.trim_end_matches(MAIN_SEPARATOR));
        format!("{folder}{MAIN_SEPARATOR}**{MAIN_SEPARATOR}{name}")
    })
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

    /// `report ` is not `report`, and another file must not leave the copies in
    /// its place.
    #[cfg(unix)]
    #[test]
    fn a_path_is_taken_as_it_is() {
        use std::os::unix::ffi::OsStrExt;
        let rule = Exclusion::of_path(Path::new("/a/report ")).unwrap();
        assert!(rule.covers(Path::new("/a/report ")));
        assert!(!rule.covers(Path::new("/a/report")));
        assert_eq!(rule.patterns(&["/a".into()]), ["/a/report "]);

        let not_text = Path::new(std::ffi::OsStr::from_bytes(b"/a/caf\xe9"));
        // restic and the lists of Providence write such a name like this.
        let stand_in = not_text.to_string_lossy().into_owned();
        for path in [
            not_text,
            Path::new(&stand_in),
            Path::new("/"),
            Path::new("a"),
        ] {
            assert_eq!(Exclusion::of_path(path), None, "{path:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn restic_gets_the_same_rule() {
        let folders = ["/home/a/build".into(), "/mnt/[1]".into()];
        let patterns = |text| Exclusion::parse(text).unwrap().patterns(&folders);

        assert_eq!(
            patterns("*.iso"),
            ["/home/a/build/**/*.iso", "/mnt/\\[1]/**/*.iso"]
        );
        assert_eq!(patterns("[draft] *")[0], "/home/a/build/**/\\[draft] *");
        assert_eq!(patterns("/home/a/[x] *"), ["/home/a/\\[x] \\*"]);
        // What was chosen is copied, whatever the rules say.
        assert_eq!(patterns("/home/a"), Vec::<String>::new());
        assert_eq!(patterns("/home/a/build"), Vec::<String>::new());
        assert_eq!(patterns("/home/a/build/x"), ["/home/a/build/x"]);
        let everything = Exclusion::parse("x").unwrap().patterns(&["/".into()]);
        assert_eq!(everything, ["/**/x"]);

        let folder = Exclusion::parse("/home/a").unwrap();
        assert!(folder.covers(Path::new("/home/a")));
        assert!(!folder.covers(Path::new("/home/ab")));
    }
}
