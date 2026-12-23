//! An old version of a file, to look at before it is taken back, next to the one
//! on this computer. It never touches the disk: a file the user deleted on
//! purpose must not come back in a temporary folder.

use super::failure::Failure;
use super::files::{self, Stamp};
use super::repository::{Repository, path_on_disk};
use super::restic::Cancel;
use super::versions::Version;
use image::{ImageDecoder, ImageFormat, ImageReader, Limits, metadata::Orientation};
use similar::{ChangeTag, TextDiff};
use std::fs;
use std::io::{self, Cursor, Read};
use std::path::Path;
use std::time::Duration;

/// Larger texts are not compared line by line.
const TEXT: u64 = 1_000_000;
/// Larger pictures are not shown.
const PICTURE: u64 = 20_000_000;
/// The lines of a comparison that are kept: nobody reads more in a preview.
const LINES: usize = 2000;
/// The letters of a line that are kept.
const LETTERS: usize = 400;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    pub content: Content,
    pub today: Today,
}

/// The file on this computer, next to the old version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Today {
    /// There is no such file any more.
    Missing,
    Same,
    Different(Stamp),
    /// It is there and cannot be read.
    Unreadable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    /// The old text, with what differs today. `is_cut` when there is more.
    Text { lines: Vec<Line>, is_cut: bool },
    Pictures {
        old: Picture,
        today: Option<Picture>,
    },
    /// A symbolic link, and where it leads.
    Link(String),
    /// Anything else, or too large.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub side: Side,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// In both versions.
    Both,
    /// In the old version only.
    Old,
    /// In the file of today only.
    Today,
    /// This many lines are the same in both, and left out.
    Skipped(usize),
}

/// The pixels of a picture, made small enough for the screen.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Four bytes for each pixel.
    pub pixels: Vec<u8>,
    /// Its real size.
    pub full: (u32, u32),
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "Picture {:?}", self.full)
    }
}

/// Reads one version of a file, and compares it with the one on this computer.
pub fn preview(
    repository: &Repository,
    path: &str,
    version: &Version,
    cancel: &Cancel,
) -> Result<Preview, Failure> {
    let here = path_on_disk(path);
    if let Some(target) = &version.link {
        return Ok(Preview {
            today: compare_link(target, &here),
            content: Content::Link(target.clone()),
        });
    }
    let (snapshot, size) = (version.first(), version.size);
    if !is_shown(&here, size) {
        return Ok(Preview {
            content: Content::Unknown,
            today: compare(repository, snapshot, path, size, &here, cancel)?,
        });
    }

    let mut old = Vec::new();
    repository.dump(snapshot, path, cancel, |bytes| {
        old.extend_from_slice(bytes);
        old.len() as u64 <= PICTURE
    })?;
    Ok(against(&old, &here))
}

/// The same for an old version that is on this computer, at another place than the
/// file of today. They are known to differ.
pub fn preview_here(old: &Path, here: &Path) -> Result<Preview, Failure> {
    let size = fs::metadata(old)?.len();
    if is_shown(here, size) {
        let old = read_here(old)?.ok_or(io::Error::from(io::ErrorKind::NotFound))?;
        return Ok(against(&old, here));
    }
    Ok(Preview {
        content: Content::Unknown,
        today: Stamp::of(here).map_or(Today::Missing, Today::Different),
    })
}

/// Is a file of this name and size worth reading for a look at it?
fn is_shown(here: &Path, size: u64) -> bool {
    let is_picture = ImageFormat::from_path(here).is_ok_and(|format| format.can_read());
    size <= if is_picture { PICTURE } else { TEXT }
}

fn against(old: &[u8], here: &Path) -> Preview {
    let now = read_here(here);
    let today = match (&now, Stamp::of(here)) {
        (Ok(None), _) => Today::Missing,
        (Err(_), _) => Today::Unreadable,
        (Ok(Some(now)), _) if now == old => Today::Same,
        (Ok(Some(_)), Some(stamp)) => Today::Different(stamp),
        (Ok(Some(_)), None) => Today::Missing,
    };
    let now = now.ok().flatten().filter(|_| today != Today::Same);
    Preview {
        content: content(old, now.as_deref()),
        today,
    }
}

fn compare_link(target: &str, here: &Path) -> Today {
    let Ok(there) = fs::symlink_metadata(here) else {
        return Today::Missing;
    };
    let is_same = fs::read_link(here).is_ok_and(|now| now.to_string_lossy() == target);
    if is_same {
        Today::Same
    } else {
        Today::Different(Stamp::from(&there))
    }
}

/// The file on this computer, `None` when there is none. One that is too large to
/// be shown is cut, and then differs from any old version read here.
fn read_here(here: &Path) -> io::Result<Option<Vec<u8>>> {
    let file = match files::open_plain(here) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        file => file?,
    };
    let mut content = Vec::new();
    file.take(PICTURE + 1).read_to_end(&mut content)?;
    Ok(Some(content))
}

/// Compares without keeping anything in memory, and stops at the first
/// difference.
fn compare(
    repository: &Repository,
    snapshot: &str,
    path: &str,
    size: u64,
    here: &Path,
    cancel: &Cancel,
) -> Result<Today, Failure> {
    let Some(stamp) = Stamp::of(here) else {
        return Ok(Today::Missing);
    };
    if stamp.size != size {
        return Ok(Today::Different(stamp));
    }
    let Ok(mut file) = files::open_plain(here) else {
        return Ok(Today::Unreadable);
    };
    let mut is_same = true;
    let mut buffer = Vec::new();
    repository.dump(snapshot, path, cancel, |bytes| {
        buffer.resize(bytes.len(), 0);
        is_same = file.read_exact(&mut buffer).is_ok() && buffer == bytes;
        is_same
    })?;
    Ok(if is_same {
        Today::Same
    } else {
        Today::Different(stamp)
    })
}

fn content(old: &[u8], today: Option<&[u8]>) -> Content {
    if image::guess_format(old).is_ok()
        && let Ok(old) = picture(old)
    {
        return Content::Pictures {
            old,
            today: today.and_then(|today| picture(today).ok()),
        };
    }
    let Some(old) = text(old) else {
        return Content::Unknown;
    };
    let today = today.and_then(text);
    // Against itself: every line is in both.
    let today = today.as_deref().unwrap_or(&old);
    let lines = lines(&old, today);
    let is_cut = lines.len() > LINES;
    Content::Text {
        lines: lines.into_iter().take(LINES).collect(),
        is_cut,
    }
}

/// The text of a file, `None` for anything else.
fn text(bytes: &[u8]) -> Option<String> {
    let is_odd = |byte: &u8| *byte < b' ' && !b"\t\n\r\x0c\x1b".contains(byte);
    if bytes.len() as u64 > TEXT || bytes.iter().any(is_odd) {
        return None;
    }
    Some(match std::str::from_utf8(bytes) {
        Ok(text) => text.trim_start_matches('\u{feff}').to_string(),
        // Text of the years before UTF-8, where each byte is a letter.
        Err(_) => bytes.iter().map(|byte| char::from(*byte)).collect(),
    })
}

fn lines(old: &str, today: &str) -> Vec<Line> {
    /// The lines around a difference that are shown.
    const AROUND: usize = 3;
    let line = |side, text: &str| Line {
        side,
        text: tidy(text),
    };
    if old == today {
        return old.lines().map(|text| line(Side::Both, text)).collect();
    }
    // Two files with nothing in common could take minutes to compare well.
    let diff = TextDiff::configure()
        .timeout(Duration::from_secs(2))
        .diff_lines(old, today);
    let mut lines = Vec::new();
    let mut next = 0;
    for group in diff.grouped_ops(AROUND) {
        let Some(first) = group.first() else {
            continue;
        };
        let skipped = first.old_range().start - next;
        if skipped > 0 {
            lines.push(line(Side::Skipped(skipped), ""));
        }
        for op in &group {
            next = op.old_range().end;
            lines.extend(diff.iter_changes(op).map(|change| {
                let side = match change.tag() {
                    ChangeTag::Equal => Side::Both,
                    ChangeTag::Delete => Side::Old,
                    ChangeTag::Insert => Side::Today,
                };
                line(side, change.value())
            }));
        }
    }
    let after = old.lines().count().saturating_sub(next);
    if after > 0 {
        lines.push(line(Side::Skipped(after), ""));
    }
    lines
}

/// A line as it can be drawn: no end of line, no colour code, no kilometre of
/// letters.
fn tidy(line: &str) -> String {
    let line = line.trim_end_matches(['\n', '\r']).replace('\t', "    ");
    let mut letters = line.chars();
    let mut tidy: String = letters
        .by_ref()
        .take(LETTERS)
        .map(|c| if c.is_control() { '\u{b7}' } else { c })
        .collect();
    if letters.next().is_some() {
        tidy.push('…');
    }
    tidy
}

/// Decodes a picture. The size it claims is checked before any memory is taken
/// for it.
fn picture(bytes: &[u8]) -> image::ImageResult<Picture> {
    /// The longest side that is kept.
    const SHOWN: u32 = 1200;
    let mut limits = Limits::default();
    limits.max_image_width = Some(20_000);
    limits.max_image_height = Some(20_000);
    limits.max_alloc = Some(400_000_000);

    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    reader.limits(limits.clone());
    let mut decoder = reader.into_decoder()?;
    limits.reserve(decoder.total_bytes())?;
    // Phones store a photo as the sensor saw it, and how it was held.
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut picture = image::DynamicImage::from_decoder(decoder)?;
    picture.apply_orientation(orientation);
    let full = (picture.width(), picture.height());
    if full.0.max(full.1) > SHOWN {
        picture = picture.thumbnail(SHOWN, SHOWN);
    }
    let picture = picture.into_rgba8();
    Ok(Picture {
        width: picture.width(),
        height: picture.height(),
        pixels: picture.into_raw(),
        full,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(lines: &[Line]) -> Vec<(Side, &str)> {
        lines
            .iter()
            .map(|line| (line.side, line.text.as_str()))
            .collect()
    }

    #[test]
    fn a_text_shows_what_differs_today() {
        let old: String = (1..=20).map(|n| format!("line {n}\r\n")).collect();
        let today = old.replace("line 10\r\n", "line\tten\r\nand more\r\n");
        let lines = lines(&old, &today);
        assert_eq!(
            told(&lines),
            [
                (Side::Skipped(6), ""),
                (Side::Both, "line 7"),
                (Side::Both, "line 8"),
                (Side::Both, "line 9"),
                (Side::Old, "line 10"),
                (Side::Today, "line    ten"),
                (Side::Today, "and more"),
                (Side::Both, "line 11"),
                (Side::Both, "line 12"),
                (Side::Both, "line 13"),
                (Side::Skipped(7), ""),
            ]
        );
    }

    #[test]
    fn only_text_is_read_as_text() {
        assert_eq!(text(b"caf\xc3\xa9\n").unwrap(), "café\n");
        assert_eq!(text(b"caf\xe9\n").unwrap(), "café\n", "Latin-1");
        assert_eq!(text(b"\x7fELF\x02\x01\x01\0"), None);
        assert_eq!(text(&vec![b'a'; TEXT as usize + 1]), None);
        assert_eq!(content(b"PK\x03\x04", None), Content::Unknown);

        // Nothing to compare with: the whole text.
        let Content::Text { lines, is_cut } = content(b"one\ntwo", None) else {
            panic!("a text");
        };
        assert_eq!(told(&lines), [(Side::Both, "one"), (Side::Both, "two")]);
        assert!(!is_cut);
        let long = "a\n".repeat(LINES + 1);
        let Content::Text { lines, is_cut } = content(long.as_bytes(), Some(b"b\n")) else {
            panic!("a text");
        };
        assert_eq!((lines.len(), is_cut), (LINES, true));
        assert_eq!(tidy(&"x".repeat(LETTERS + 9)).chars().count(), LETTERS + 1);
    }

    #[cfg(unix)]
    #[test]
    fn two_files_of_this_computer_are_compared() {
        let folder = tempfile::tempdir().unwrap();
        let path = |name: &str| folder.path().join(name);
        fs::write(path("old"), "one\ntwo\n").unwrap();
        fs::write(path("notes.txt"), "one\n2\n").unwrap();
        let look = |name: &str| preview_here(&path("old"), &path(name)).unwrap();
        let Preview {
            content: Content::Text { lines, .. },
            today: Today::Different(_),
        } = look("notes.txt")
        else {
            panic!("a text that differs");
        };
        let told = told(&lines);
        assert_eq!(told[1..], [(Side::Old, "two"), (Side::Today, "2")]);
        assert_eq!(look("gone").today, Today::Missing);

        // A pipe under the name of the file, which nobody writes to.
        let made = std::process::Command::new("mkfifo")
            .arg(path("pipe"))
            .status();
        assert!(made.unwrap().success());
        assert_eq!(look("pipe").today, Today::Unreadable);

        fs::write(path("old"), vec![b'x'; TEXT as usize + 1]).unwrap();
        assert_eq!(look("notes.txt").content, Content::Unknown);
        assert!(preview_here(&path("nothing"), &path("notes.txt")).is_err());
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut file = Cursor::new(Vec::new());
        image::RgbImage::from_pixel(width, height, image::Rgb([200, 30, 30]))
            .write_to(&mut file, ImageFormat::Png)
            .unwrap();
        file.into_inner()
    }

    #[test]
    fn a_large_picture_is_made_smaller() {
        let picture = picture(&png(2400, 600)).unwrap();
        assert_eq!((picture.width, picture.height), (1200, 300));
        assert_eq!(picture.full, (2400, 600));
        assert_eq!(picture.pixels.len(), 1200 * 300 * 4);
    }

    /// Sixty bytes that would fill the memory of the computer.
    #[test]
    fn a_picture_that_claims_enormous_dimensions_is_not_decoded() {
        let mut bytes = png(1, 1);
        for side in [16, 20] {
            bytes[side..side + 4].copy_from_slice(&2_000_000_000u32.to_be_bytes());
        }
        // The header has a checksum of its own.
        let sum = crc(&bytes[12..29]);
        bytes[29..33].copy_from_slice(&sum.to_be_bytes());
        assert!(picture(&bytes).is_err());
        assert_eq!(content(&bytes, None), Content::Unknown);

        // A photo of 19 000 by 19 000 points passes for its sides, not for the
        // memory it needs.
        for side in [16, 20] {
            bytes[side..side + 4].copy_from_slice(&19_000u32.to_be_bytes());
        }
        let sum = crc(&bytes[12..29]);
        bytes[29..33].copy_from_slice(&sum.to_be_bytes());
        assert!(picture(&bytes).is_err());
    }

    fn crc(bytes: &[u8]) -> u32 {
        !bytes.iter().fold(!0u32, |sum, byte| {
            (0..8).fold(sum ^ u32::from(*byte), |sum, _| {
                (sum >> 1) ^ if sum & 1 == 1 { 0xedb8_8320 } else { 0 }
            })
        })
    }
}
