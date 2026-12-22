//! The text files of Steam: names and values between quotes, and blocks between
//! braces. Steam may be writing one while it is read, so a file that stops
//! early gives nothing.

/// How deep blocks may be inside each other. Steam goes to four.
const DEEPEST: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Text(String),
    /// In the order of the file. A name may come twice.
    Block(Vec<(String, Value)>),
}

impl Value {
    /// The value under a name, whatever its capital letters.
    pub fn get(&self, name: &str) -> Option<&Self> {
        let Self::Block(entries) = self else {
            return None;
        };
        entries
            .iter()
            .find(|(one, _)| one.eq_ignore_ascii_case(name))
            .map(|(_, value)| value)
    }

    pub fn text(&self, name: &str) -> Option<&str> {
        match self.get(name)? {
            Self::Text(text) => Some(text),
            Self::Block(_) => None,
        }
    }
}

/// Reads a whole file. `None` when it is not one of these, or is cut.
pub fn parse(content: &[u8]) -> Option<Value> {
    let text = String::from_utf8_lossy(content);
    let mut words = Words(text.trim_start_matches('\u{feff}').chars());
    let entries = block(&mut words, 0)?;
    (!entries.is_empty()).then_some(Value::Block(entries))
}

enum Word {
    Text(String),
    Open,
    Close,
    /// The end of the file, in the middle of a text or not.
    End,
    Cut,
}

/// The entries up to the closing brace, or to the end of the file at the top.
fn block(words: &mut Words<'_>, depth: usize) -> Option<Vec<(String, Value)>> {
    let mut entries = Vec::new();
    loop {
        let name = match words.next() {
            Word::Text(name) => name,
            Word::Close if depth > 0 => return Some(entries),
            Word::End if depth == 0 => return Some(entries),
            _ => return None,
        };
        let value = match words.next() {
            Word::Text(text) => Value::Text(text),
            Word::Open if depth < DEEPEST => Value::Block(block(words, depth + 1)?),
            _ => return None,
        };
        entries.push((name, value));
    }
}

struct Words<'a>(std::str::Chars<'a>);

impl Words<'_> {
    fn next(&mut self) -> Word {
        loop {
            match self.0.next() {
                None => return Word::End,
                Some('{') => return Word::Open,
                Some('}') => return Word::Close,
                Some('"') => return self.quoted(),
                // `// a remark`, up to the end of the line.
                Some('/') => while self.0.next().is_some_and(|c| c != '\n') {},
                Some(c) if c.is_whitespace() => {}
                Some(_) => return Word::Cut,
            }
        }
    }

    fn quoted(&mut self) -> Word {
        let mut text = String::new();
        while let Some(c) = self.0.next() {
            match c {
                '"' => return Word::Text(text),
                '\\' => match self.0.next() {
                    Some('n') => text.push('\n'),
                    Some('t') => text.push('\t'),
                    Some(other) => text.push(other),
                    None => return Word::Cut,
                },
                _ => text.push(c),
            }
        }
        Word::Cut
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_names_and_escapes() {
        let file = br#"
            // written by Steam
            "AppState"
            {
                "name"  "The \"Best\" Game\\Ever"
                "Inner" { "a" "" "a" "2" }
            }"#;
        let value = parse(file).unwrap();
        let state = value.get("appstate").unwrap();
        assert_eq!(state.text("name"), Some(r#"The "Best" Game\Ever"#));
        assert_eq!(state.get("inner").unwrap().text("a"), Some(""));
        assert_eq!(state.text("inner"), None);
        assert_eq!(state.get("none"), None);
    }

    #[test]
    fn a_cut_or_hostile_file_gives_nothing() {
        for file in [
            &b""[..],
            b"\"a\"",
            b"\"a\" { \"b\" \"c\"",
            b"\"a\" \"b",
            b"\"a\" \"b\\",
            b"{ \"a\" \"b\" }",
            b"\"a\" \"b\" }",
            b"a b",
        ] {
            assert_eq!(parse(file), None, "{:?}", String::from_utf8_lossy(file));
        }
        let deep = "\"a\" {".repeat(100_000);
        assert_eq!(parse(deep.as_bytes()), None);
    }
}
