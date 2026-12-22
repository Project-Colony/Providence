//! The password of a destination.

use std::fmt;
use std::io;

/// Letters and digits that stay distinct once printed and typed back: no
/// `0 1 i l o`. 31 of them carry about 4.95 bits each.
const ALPHABET: &[u8] = b"23456789abcdefghjkmnpqrstuvwxyz";
const GROUPS: usize = 7;
const GROUP_LENGTH: usize = 4;

/// Never printed, logged or saved by accident: `Debug` hides it, and there is
/// no `Display` and no `Serialize`.
#[derive(Clone, PartialEq, Eq)]
pub struct Password(String);

impl Password {
    /// Seven groups of four characters, 138 bits.
    pub fn generate() -> io::Result<Self> {
        // A byte above the last whole multiple of 31 is drawn again: folding
        // it back would favour the first characters.
        let limit = (256 / ALPHABET.len() * ALPHABET.len()) as u8;
        let mut text = String::new();
        let mut drawn = 0;

        while drawn < GROUPS * GROUP_LENGTH {
            let mut bytes = [0; 64];
            getrandom::fill(&mut bytes).map_err(io::Error::other)?;
            for byte in bytes.into_iter().filter(|byte| *byte < limit) {
                if drawn == GROUPS * GROUP_LENGTH {
                    break;
                }
                if drawn > 0 && drawn % GROUP_LENGTH == 0 {
                    text.push('-');
                }
                text.push(char::from(ALPHABET[usize::from(byte) % ALPHABET.len()]));
                drawn += 1;
            }
        }
        Ok(Self(text))
    }

    /// A password the user typed for copies that exist already. `None` when
    /// it is empty or holds a line break, which ends a password for restic.
    pub fn typed(text: &str) -> Option<Self> {
        let text = text.trim();
        (!text.is_empty() && !text.contains(['\n', '\r'])).then(|| Self(text.to_string()))
    }

    /// What a password typed from a sheet can mean, the most likely first. The
    /// sheet says to type the dashes, and nobody should lose their files over
    /// one: letters that can only be a password of Providence are put back in
    /// its form.
    pub fn readings(text: &str) -> Vec<Self> {
        let letters = essence(text);
        let is_ours = letters.len() == GROUPS * GROUP_LENGTH
            && letters.bytes().all(|byte| ALPHABET.contains(&byte));
        let ours = is_ours.then(|| {
            let groups: Vec<&str> = (0..GROUPS)
                .map(|group| &letters[group * GROUP_LENGTH..][..GROUP_LENGTH])
                .collect();
            Self(groups.join("-"))
        });
        let mut readings: Vec<Self> = ours.into_iter().collect();
        if let Some(typed) = Self::typed(text)
            && !readings.contains(&typed)
        {
            readings.push(typed);
        }
        readings
    }

    /// The text itself, for restic, the keyring and the recovery sheet.
    pub fn reveal(&self) -> &str {
        &self.0
    }

    /// Did the user copy this password from the sheet? Capitals, spaces and
    /// dashes are forgiven: the point is that the sheet can be read.
    pub fn is_typed_back(&self, typed: &str) -> bool {
        essence(&self.0) == essence(typed)
    }

    /// The first group, counted from 1, that was typed in full and is not the
    /// one on the sheet.
    pub fn wrong_group(&self, typed: &str) -> Option<usize> {
        let typed = essence(typed);
        let mut rest = typed.as_str();
        let mut last = 0;
        for (number, group) in (1..).zip(self.0.split('-').map(essence)) {
            let (start, end) = rest.split_at_checked(group.len())?;
            if start != group {
                return Some(number);
            }
            (rest, last) = (end, number);
        }
        // Everything is right, and something follows.
        (!rest.is_empty()).then_some(last)
    }
}

/// What must be the same for two passwords to count as one.
fn essence(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .flat_map(char::to_lowercase)
        .collect()
}

impl fmt::Debug for Password {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Password(hidden)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_typed_without_its_dashes_is_still_the_one() {
        let read = |text: &str| -> Vec<String> {
            let readings = Password::readings(text);
            readings.iter().map(|one| one.reveal().into()).collect()
        };
        let whole = "7k2m-xqzr-9bna-hw4t-pc6e-3vuj-d8gf";
        assert_eq!(read(whole), [whole]);
        assert_eq!(read("  7K2M xqzr 9bna hw4t pc6e 3vuj d8gf ")[0], whole);
        assert_eq!(read("7k2mxqzr9bnahw4tpc6e3vujd8gf")[0], whole);
        // The password of someone else's copies is taken as it is.
        assert_eq!(read("Correct horse"), ["Correct horse"]);
        assert_eq!(read("  "), Vec::<String>::new());
    }

    #[test]
    fn a_generated_password_has_seven_readable_groups() {
        let password = Password::generate().unwrap();
        let groups: Vec<_> = password.reveal().split('-').collect();

        assert_eq!(groups.len(), GROUPS);
        assert!(groups.iter().all(|group| {
            group.len() == GROUP_LENGTH && group.bytes().all(|byte| ALPHABET.contains(&byte))
        }));
        assert_ne!(password, Password::generate().unwrap());
    }

    #[test]
    fn typing_it_back_forgives_the_layout_and_nothing_else() {
        let password = Password("ab2c-de3f".into());

        assert!(password.is_typed_back("ab2c-de3f"));
        assert!(password.is_typed_back(" AB2C de3f "));
        assert!(!password.is_typed_back("ab2c-de3g"));
        assert!(!password.is_typed_back("ab2c-de3"));
        assert!(!password.is_typed_back(""));
    }

    #[test]
    fn the_first_wrong_group_is_named() {
        let password = Password("ab2c-de3f-gh4j".into());
        let wrong = |typed| password.wrong_group(typed);

        assert_eq!(wrong(""), None);
        assert_eq!(wrong("ab2c de"), None, "not finished");
        assert_eq!(wrong("AB2C-DE3F-GH4J"), None);
        assert_eq!(wrong("ab2x"), Some(1));
        assert_eq!(wrong("ab2c-dx3f-gh4j"), Some(2));
        assert_eq!(wrong("ab2c-de3f-gh4jj"), Some(3));
        assert_eq!(wrong("ab2é"), None, "a letter is not cut in half");
    }

    #[test]
    fn debug_hides_the_password() {
        let password = Password("ab2c-de3f".into());
        assert_eq!(format!("{password:?}"), "Password(hidden)");
    }
}
