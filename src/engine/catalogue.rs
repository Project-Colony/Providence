//! The name of every file the copies hold, and in which of them it is, so that a
//! search over all dates takes a moment.
//!
//! One SQLite file for each repository. A pass writes it, after its copy is safe.
//! It is a cache: whatever is wrong with it, it is removed and made again, and
//! taking files back never reads it.

use super::difference::Change;
use super::failure::Failure;
use super::files;
use super::messages::Snapshot;
use super::places::Places;
use super::put_back::is_in_work_folder;
use super::repository::{NodeKind, Repository, is_own_settings, parent, path_on_disk};
use super::restic::Cancel;
use super::settings::Settings;
use super::versions::covers;
use jiff::Timestamp;
use rusqlite::{Connection, ErrorCode, OpenFlags, OptionalExtension, Transaction, params};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Changes with the tables. A file with another number is made again.
const FORMAT: i64 = 2;

/// Two copies that take longer than this to compare are compared once a week.
const SLOW: Duration = Duration::from_secs(120);
const WEEK: i64 = 7 * 24 * 3600;
/// A list that never fits in the time it is given gets twice as much at each try, this
/// many times. restic keeps what it read, so a second try goes further anyway.
const PATIENT: u32 = 2;

/// `first` and `last` are copies. A name that is still in the newest copy of its
/// computer has no last one, so an ordinary day touches a few lines only.
const TABLES: &str = "
    CREATE TABLE copies (
        id INTEGER PRIMARY KEY,
        snapshot TEXT NOT NULL,
        host TEXT NOT NULL,
        made INTEGER NOT NULL
    );
    CREATE TABLE folders (
        id INTEGER PRIMARY KEY,
        path TEXT NOT NULL UNIQUE,
        letters TEXT
    );
    CREATE TABLE files (
        folder INTEGER NOT NULL,
        name TEXT NOT NULL,
        host TEXT NOT NULL,
        first INTEGER NOT NULL,
        last INTEGER,
        kind INTEGER NOT NULL,
        letters TEXT,
        PRIMARY KEY (folder, name, host, first)
    ) WITHOUT ROWID;
    CREATE TABLE notes (slow INTEGER NOT NULL, whole INTEGER NOT NULL, cut INTEGER NOT NULL);
    INSERT INTO notes VALUES (0, 0, 0);";

pub struct Catalogue {
    db: Connection,
    path: PathBuf,
    is_hurried: bool,
}

/// A name that a search found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub path: String,
    pub kind: NodeKind,
    /// The copies that have it, the oldest first: when they were made, and their
    /// numbers.
    pub copies: Vec<(Timestamp, String)>,
    /// The newest copy of its computer no longer has it.
    pub is_removed: bool,
    /// Nothing has this name on this computer now.
    pub is_gone: bool,
}

impl Found {
    /// The last copy that has it.
    pub fn last(&self) -> Option<&(Timestamp, String)> {
        self.copies.last()
    }
}

/// The names a search found, the best first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Results {
    pub found: Vec<Found>,
    /// There are more, which were not read.
    pub is_cut: bool,
}

/// How much of a repository its catalogue covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Coverage {
    pub copies: u64,
    /// The date of the newest copy in it.
    pub newest: Option<Timestamp>,
}

impl Catalogue {
    /// Opens the catalogue of a repository to write in it, and makes a new one when
    /// there is none, or one that is damaged or from another version.
    pub fn open(places: &Places, repository: &str) -> Result<Self, Failure> {
        let path = file(places, repository);
        let opened = Self::connect(&path, true);
        match opened {
            Ok(Some(catalogue)) => return Ok(catalogue),
            Ok(None) => {}
            Err(error) => tracing::warn!("the catalogue is made again: {error}"),
        }
        remove(places, repository)?;
        fs::create_dir_all(places.catalogues())?;
        // SQLite would let other users read it.
        files::open_private(File::options().create(true).append(true), &path)?;
        let db = Connection::open(&path).map_err(failed)?;
        let made = db
            .pragma_update(None, "journal_mode", "WAL")
            .and_then(|()| db.execute_batch(&format!("BEGIN;{TABLES}COMMIT;")))
            .and_then(|()| db.pragma_update(None, "user_version", FORMAT));
        made.map_err(failed)?;
        Self::connect(&path, true)
            .map_err(failed)?
            .ok_or_else(|| Failure::File {
                detail: format!("{} is empty", path.display()),
            })
    }

    /// Opens a catalogue to read it. `None` when there is none that can be used;
    /// a damaged one is removed, for the next pass to make another.
    pub fn read(places: &Places, repository: &str) -> Option<Self> {
        let opened = Self::connect(&file(places, repository), false);
        opened.unwrap_or_else(|error| {
            tracing::warn!("cannot read the catalogue: {error}");
            if is_damage(&error) {
                let _ = remove(places, repository);
            }
            None
        })
    }

    fn connect(path: &Path, writes: bool) -> rusqlite::Result<Option<Self>> {
        if !path.exists() {
            return Ok(None);
        }
        // Reading takes a lock in a file beside this one, hence not READ_ONLY.
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let db = Connection::open_with_flags(path, flags)?;
        db.busy_timeout(Duration::from_secs(5))?;
        // What the last seconds before a power cut lose is made again.
        db.pragma_update(None, "synchronous", "NORMAL")?;
        if !writes {
            db.pragma_update(None, "query_only", true)?;
        }
        let format: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        Ok((format == FORMAT).then(|| Self {
            db,
            path: path.to_path_buf(),
            is_hurried: false,
        }))
    }

    /// Someone asked for the names: a slow repository does not wait for its week.
    #[must_use]
    pub fn hurried(self, is_hurried: bool) -> Self {
        Self { is_hurried, ..self }
    }

    /// Brings the catalogue up to the copies a repository lists, one copy at a time,
    /// until nothing is left to do or `patience` is over: someone may wait for the disk.
    /// What is done stays done. `true` when it covers everything it should.
    pub fn update(
        &mut self,
        repository: &Repository,
        snapshots: &[Snapshot],
        now: Timestamp,
        patience: Duration,
        cancel: &Cancel,
    ) -> Result<bool, Failure> {
        self.forget_missing(snapshots).map_err(failed)?;
        self.note("whole", 0).map_err(failed)?;
        let covered = self.coverage().copies;
        let cuts = self.read_note("cut").map_err(failed)?;
        let patience = patience * 2_u32.pow(cuts.min(PATIENT));
        let result = cancel.within(patience, |limited| {
            while let Some((before, copy)) = self.next(snapshots, now).map_err(failed)? {
                limited.check()?;
                self.add(repository, before.as_ref(), copy, limited)?;
                self.note("cut", 0).map_err(failed)?;
            }
            Ok(())
        });
        match result {
            Err(Failure::Stopped) if !cancel.is_stopped() => {
                if self.coverage().copies == covered {
                    self.note("cut", cuts.saturating_add(1)).map_err(failed)?;
                }
                return Ok(false);
            }
            result => result?,
        }
        self.note("whole", 1).map_err(failed)?;
        Ok(true)
    }

    /// Is there something to add, when the last copy made here is from `newest`? The
    /// answer needs neither the disk nor the password.
    pub fn is_behind(&self, newest: Option<Timestamp>, now: Timestamp) -> bool {
        let is = |note: &str| self.read_note(note).is_ok_and(|one| one > 0);
        let (Some(covered), true) = (self.coverage().newest, is("whole")) else {
            return true;
        };
        newest.is_some_and(|newest| newest > covered) && (!is("slow") || self.is_time(covered, now))
    }

    /// Is it time to compare two copies of a slow repository again?
    fn is_time(&self, covered: Timestamp, now: Timestamp) -> bool {
        self.is_hurried || is_a_week_old(covered, now)
    }

    fn read_note(&self, note: &str) -> rusqlite::Result<u32> {
        let query = format!("SELECT {note} FROM notes");
        self.db.query_row(&query, [], |row| row.get(0))
    }

    fn note(&self, note: &str, number: u32) -> rusqlite::Result<()> {
        let query = format!("UPDATE notes SET {note} = ?");
        self.db.execute(&query, [number]).map(drop)
    }

    pub fn coverage(&self) -> Coverage {
        let read = |row: &rusqlite::Row<'_>| {
            Ok(Coverage {
                copies: row.get::<_, i64>(0)?.unsigned_abs(),
                newest: row.get::<_, Option<i64>>(1)?.and_then(moment),
            })
        };
        let query = "SELECT count(*), max(made) FROM copies";
        self.db.query_row(query, [], read).unwrap_or_else(|error| {
            tracing::warn!("cannot read the catalogue: {error}");
            Coverage {
                copies: 0,
                newest: None,
            }
        })
    }

    /// The next copy to add, and the one of the same computer it is compared with.
    fn next<'a>(
        &self,
        snapshots: &'a [Snapshot],
        now: Timestamp,
    ) -> rusqlite::Result<Option<(Option<Known>, &'a Snapshot)>> {
        let is_slow = self.read_note("slow")? > 0;
        let mut newest = self.db.prepare(
            "SELECT id, snapshot, made FROM copies WHERE host = ? ORDER BY id DESC LIMIT 1",
        )?;
        let mut last_of: HashMap<&str, Option<Known>> = HashMap::new();
        let mut late: HashMap<&str, &Snapshot> = HashMap::new();
        for copy in snapshots.iter().filter(|one| one.is_ours()) {
            let host = copy.hostname.as_str();
            if !last_of.contains_key(host) {
                let known = |row: &rusqlite::Row<'_>| {
                    Ok(Known {
                        id: row.get(0)?,
                        snapshot: row.get(1)?,
                        made: row.get(2)?,
                    })
                };
                last_of.insert(host, newest.query_row([host], known).optional()?);
            }
            let last = &last_of[host];
            // A copy older than those that are covered comes from a clock that was
            // wrong, and has no place among them.
            if last
                .as_ref()
                .is_some_and(|last| copy.time.as_millisecond() <= last.made)
            {
                continue;
            }
            if !is_slow || last.is_none() {
                return Ok(Some((last.clone(), copy)));
            }
            late.insert(host, copy);
        }
        // Once a week, straight to the newest one.
        let due = late.into_iter().find_map(|(host, copy)| {
            let last = last_of[host].as_ref()?;
            self.is_time(moment(last.made)?, now)
                .then(|| (Some(last.clone()), copy))
        });
        Ok(due)
    }

    /// Adds one copy, whole or not at all.
    fn add(
        &mut self,
        repository: &Repository,
        before: Option<&Known>,
        copy: &Snapshot,
        cancel: &Cancel,
    ) -> Result<(), Failure> {
        let start = Instant::now();
        let transaction = self.db.transaction().map_err(failed)?;
        transaction
            .execute(
                "INSERT INTO copies (snapshot, host, made) VALUES (?, ?, ?)",
                params![copy.id, copy.hostname, copy.time.as_millisecond()],
            )
            .map_err(failed)?;
        let mut names = Names {
            copy: transaction.last_insert_rowid(),
            host: &copy.hostname,
            transaction: &transaction,
            folder: None,
        };
        match before {
            None => {
                let mut result = Ok(());
                repository.walk(&copy.id, &[], cancel, |node| {
                    let path = &node.path;
                    let is_apart = is_own_settings(path) || is_in_work_folder(path);
                    if result.is_ok() && covers(copy, path) && !is_apart {
                        result = names.add(&node.path, node.kind);
                    }
                })?;
                result.map_err(failed)?;
            }
            Some(before) => {
                let altered = repository.difference(&before.snapshot, &copy.id, cancel)?;
                let gone = altered.iter().filter(|one| one.change == Change::Removed);
                for one in gone {
                    names.close(&one.path, before.id).map_err(failed)?;
                }
                let new = altered.iter().filter(|one| one.change == Change::Added);
                for one in new.filter(|one| covers(copy, &one.path)) {
                    names.add(&one.path, one.kind).map_err(failed)?;
                }
                note_pace(&transaction, start.elapsed()).map_err(failed)?;
            }
        }
        transaction.commit().map_err(failed)
    }

    /// Forgets the copies that are no longer in the repository, and the names that
    /// only they had.
    fn forget_missing(&mut self, snapshots: &[Snapshot]) -> rusqlite::Result<()> {
        let known: Vec<(i64, String, String)> = self
            .db
            .prepare("SELECT id, snapshot, host FROM copies")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let transaction = self.db.transaction()?;
        let mut hosts = Vec::new();
        for (id, snapshot, host) in known {
            match snapshots.iter().find(|one| one.is(&snapshot)) {
                // `restic tag` gives a copy another number.
                Some(copy) if copy.id != snapshot => {
                    let query = "UPDATE copies SET snapshot = ? WHERE id = ?";
                    transaction.execute(query, params![copy.id, id])?;
                }
                Some(_) => {}
                None => {
                    transaction.execute("DELETE FROM copies WHERE id = ?", [id])?;
                    hosts.push(host);
                }
            }
        }
        hosts.sort();
        hosts.dedup();
        for host in hosts {
            let query = "SELECT max(id) FROM copies WHERE host = ?";
            let newest: Option<i64> = transaction.query_row(query, [&host], |row| row.get(0))?;
            // Back to what the newest one that stays has.
            transaction.execute(
                "DELETE FROM files WHERE host = ?1 AND first > ?2",
                params![host, newest.unwrap_or(0)],
            )?;
            transaction.execute(
                "UPDATE files SET last = NULL WHERE host = ?1 AND last >= ?2",
                params![host, newest.unwrap_or(0)],
            )?;
            transaction.execute(
                "DELETE FROM files WHERE host = ?1 AND last IS NOT NULL AND NOT EXISTS (
                    SELECT 1 FROM copies
                    WHERE copies.host = ?1 AND copies.id BETWEEN files.first AND files.last)",
                [&host],
            )?;
        }
        transaction.commit()
    }

    /// The files and folders whose name holds all the words of `text`. A word may
    /// also be in the name of a folder around it, as long as another one is not.
    pub fn search(&self, text: &str, limit: usize) -> Result<Results, Failure> {
        let words: Vec<String> = text.split_whitespace().map(letters_of).collect();
        if words.is_empty() {
            return Ok(Results::default());
        }
        let results = self.find(&words, limit);
        results.map_err(|error| {
            if is_damage(&error) {
                let _ = remove_files(&self.path);
            }
            failed(error)
        })
    }

    fn find(&self, words: &[String], limit: usize) -> rusqlite::Result<Results> {
        let name = "coalesce(files.letters, files.name)";
        let folder = "coalesce(folders.letters, folders.path)";
        let join = |parts: Vec<String>, word: &str| format!("({})", parts.join(word));
        let numbers = || 1..=words.len();
        let one = numbers().map(|n| format!("instr({name}, ?{n}) > 0"));
        let all =
            numbers().map(|n| format!("(instr({name}, ?{n}) > 0 OR instr({folder}, ?{n}) > 0)"));
        let (one, all) = (join(one.collect(), " OR "), join(all.collect(), " AND "));

        let mut by_path: HashMap<String, Found> = HashMap::new();
        let mut is_cut = false;
        // The names that went first: they are what people look for.
        for (condition, order) in [
            ("files.last IS NOT NULL", "files.last DESC"),
            ("files.last IS NULL", "files.first DESC"),
        ] {
            let query = format!(
                "SELECT folders.path, files.name, files.kind, files.host, files.first, files.last
                 FROM files JOIN folders ON folders.id = files.folder
                 WHERE {condition} AND {one} AND {all}
                 ORDER BY length(files.name), {order} LIMIT {}",
                limit + 1
            );
            let mut query = self.db.prepare(&query)?;
            let mut rows = query.query(rusqlite::params_from_iter(words))?;
            let mut read = 0;
            while let Some(row) = rows.next()? {
                read += 1;
                if read > limit {
                    is_cut = true;
                    break;
                }
                let folder: String = row.get(0)?;
                let name: String = row.get(1)?;
                let path = format!("{}/{name}", folder.trim_end_matches('/'));
                let last: Option<i64> = row.get(5)?;
                self.meet(
                    by_path.entry(path.clone()).or_insert_with(|| Found {
                        path,
                        kind: NodeKind::Other,
                        copies: Vec::new(),
                        is_removed: true,
                        is_gone: false,
                    }),
                    row.get(2)?,
                    row.get_ref(3)?.as_str()?,
                    (row.get(4)?, last),
                )?;
            }
        }
        let mut found: Vec<Found> = by_path.into_values().collect();
        for one in &mut found {
            // The name of a file that is not text is not known here.
            let is_known = !one.path.contains(char::REPLACEMENT_CHARACTER);
            let there = path_on_disk(&one.path).symlink_metadata();
            one.is_gone = if is_known {
                there.is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
            } else {
                one.is_removed
            };
        }
        let rank = |one: &Found| {
            let name = letters_of(name_of(&one.path));
            let nearness = words
                .iter()
                .map(|word| match name.strip_prefix(word.as_str()) {
                    Some("") => 0,
                    Some(_) => 1,
                    None => 2,
                });
            (
                !one.is_gone,
                nearness.min(),
                std::cmp::Reverse(one.last().map(|last| last.0)),
                one.path.clone(),
            )
        };
        found.sort_by_cached_key(rank);
        is_cut |= found.len() > limit;
        found.truncate(limit);
        Ok(Results { found, is_cut })
    }

    /// Adds to `found` the copies between two others.
    fn meet(
        &self,
        found: &mut Found,
        kind: i64,
        host: &str,
        (first, last): (i64, Option<i64>),
    ) -> rusqlite::Result<()> {
        let mut query = self.db.prepare_cached(
            "SELECT snapshot, made FROM copies
             WHERE host = ? AND id BETWEEN ? AND ? ORDER BY id",
        )?;
        let copies = query.query_map(params![host, first, last.unwrap_or(i64::MAX)], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        let before = found.last().cloned();
        for copy in copies {
            let (snapshot, made) = copy?;
            let copy = (moment(made).unwrap_or(Timestamp::MIN), snapshot);
            if let Err(place) = found.copies.binary_search(&copy) {
                found.copies.insert(place, copy);
            }
        }
        // It may have been a file in one copy and a folder in another.
        if found.last() != before.as_ref() {
            found.kind = match kind {
                0 => NodeKind::Folder,
                1 => NodeKind::File,
                _ => NodeKind::Other,
            };
        }
        found.is_removed &= last.is_some();
        Ok(())
    }
}

/// Remembers how long it took to compare two copies. One that was slow because the
/// computer was busy counts until the next one, a week later.
fn note_pace(db: &Connection, took: Duration) -> rusqlite::Result<()> {
    db.execute("UPDATE notes SET slow = ?", [took > SLOW])
        .map(drop)
}

/// A copy that is in the catalogue.
#[derive(Debug, Clone)]
struct Known {
    id: i64,
    snapshot: String,
    made: i64,
}

/// Writes the names of one copy.
struct Names<'a> {
    copy: i64,
    host: &'a str,
    transaction: &'a Transaction<'a>,
    /// The folder of the last name: restic lists them one folder at a time.
    folder: Option<(String, i64)>,
}

impl Names<'_> {
    fn add(&mut self, path: &str, kind: NodeKind) -> rusqlite::Result<()> {
        let Some(folder) = parent(path) else {
            return Ok(());
        };
        let folder = self.folder(folder)?;
        let name = name_of(path);
        let kind = match kind {
            NodeKind::Folder => 0,
            NodeKind::File => 1,
            NodeKind::Other => 2,
        };
        // Two names that are not text may look the same here.
        let mut insert = self.transaction.prepare_cached(
            "INSERT OR IGNORE INTO files (folder, name, host, first, kind, letters)
             VALUES (?, ?, ?, ?, ?, ?)",
        )?;
        let letters = Some(letters_of(name)).filter(|letters| letters != name);
        insert.execute(params![folder, name, self.host, self.copy, kind, letters])?;
        Ok(())
    }

    /// This name is in `last` and in no copy after it.
    fn close(&mut self, path: &str, last: i64) -> rusqlite::Result<()> {
        let Some(folder) = parent(path) else {
            return Ok(());
        };
        let folder = self.folder(folder)?;
        let mut update = self.transaction.prepare_cached(
            "UPDATE files SET last = ? WHERE folder = ? AND name = ? AND host = ? AND last IS NULL",
        )?;
        update.execute(params![last, folder, name_of(path), self.host])?;
        Ok(())
    }

    fn folder(&mut self, path: &str) -> rusqlite::Result<i64> {
        if let Some((_, id)) = self.folder.as_ref().filter(|(last, _)| last == path) {
            return Ok(*id);
        }
        let mut select = self
            .transaction
            .prepare_cached("SELECT id FROM folders WHERE path = ?")?;
        let id = match select.query_row([path], |row| row.get(0)).optional()? {
            Some(id) => id,
            None => {
                let letters = Some(letters_of(path)).filter(|letters| letters != path);
                let query = "INSERT INTO folders (path, letters) VALUES (?, ?)";
                let mut insert = self.transaction.prepare_cached(query)?;
                insert.insert(params![path, letters])?
            }
        };
        self.folder = Some((path.to_string(), id));
        Ok(id)
    }
}

fn file(places: &Places, repository: &str) -> PathBuf {
    places.catalogues().join(format!("{repository}.sqlite"))
}

/// Removes the catalogue of a repository.
pub fn remove(places: &Places, repository: &str) -> io::Result<()> {
    remove_files(&file(places, repository))
}

fn remove_files(path: &Path) -> io::Result<()> {
    for end in ["", "-wal", "-shm"] {
        let mut name = path.as_os_str().to_os_string();
        name.push(end);
        files::remove(name.as_ref())?;
    }
    Ok(())
}

/// Removes all of them: the user does not want such a list.
pub fn remove_all(places: &Places) -> io::Result<()> {
    files::remove_tree(&places.catalogues())
}

/// What all of them take on the disk.
pub fn size(places: &Places) -> u64 {
    let files = fs::read_dir(places.catalogues()).into_iter().flatten();
    let sizes = files.filter_map(|file| Some(file.ok()?.metadata().ok()?.len()));
    sizes.sum()
}

/// Removes the catalogues that are of no use: those of disks the user removed, or
/// all of them when the search is off.
pub fn tidy(places: &Places, settings: &Settings) -> io::Result<()> {
    if !settings.search {
        return remove_all(places);
    }
    let Ok(all) = fs::read_dir(places.catalogues()) else {
        return Ok(());
    };
    for one in all {
        let name = one?.file_name();
        let name = name.to_string_lossy();
        let Some((repository, _)) = name.split_once('.') else {
            continue;
        };
        let mut wanted = settings.destinations.iter();
        if !wanted.any(|one| one.repository.as_deref() == Some(repository)) {
            remove(places, repository)?;
        }
    }
    Ok(())
}

fn is_a_week_old(made: Timestamp, now: Timestamp) -> bool {
    now.as_second() - made.as_second() >= WEEK
}

fn is_damage(error: &rusqlite::Error) -> bool {
    matches!(
        error.sqlite_error_code(),
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
    ) || matches!(error, rusqlite::Error::SqliteFailure(_, Some(text)) if text.contains("no such table"))
}

fn failed(error: rusqlite::Error) -> Failure {
    if error.sqlite_error_code() == Some(ErrorCode::DiskFull) {
        return Failure::HomeFull;
    }
    Failure::File {
        detail: error.to_string(),
    }
}

fn moment(milliseconds: i64) -> Option<Timestamp> {
    Timestamp::from_millisecond(milliseconds).ok()
}

fn name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// A text as it is compared: small letters without their accents, which nobody
/// types in a search and which some systems write apart.
fn letters_of(text: &str) -> String {
    let mut letters = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            'à'..='å' | 'ā' | 'ă' | 'ą' => letters.push('a'),
            'æ' => letters.push_str("ae"),
            'ç' | 'ć' | 'č' => letters.push('c'),
            'ď' | 'đ' => letters.push('d'),
            'è'..='ë' | 'ē' | 'ę' | 'ě' => letters.push('e'),
            'ğ' => letters.push('g'),
            'ì'..='ï' | 'ī' | 'ı' => letters.push('i'),
            'ł' => letters.push('l'),
            'ñ' | 'ń' | 'ň' => letters.push('n'),
            'ò'..='ö' | 'ø' | 'ō' | 'ő' => letters.push('o'),
            'œ' => letters.push_str("oe"),
            'ř' => letters.push('r'),
            'ś' | 'ş' | 'š' => letters.push('s'),
            'ß' => letters.push_str("ss"),
            'ť' => letters.push('t'),
            'ù'..='ü' | 'ū' | 'ů' | 'ű' => letters.push('u'),
            'ý' | 'ÿ' => letters.push('y'),
            'ź' | 'ż' | 'ž' => letters.push('z'),
            '\u{300}'..='\u{36f}' => {}
            c => letters.push(c),
        }
    }
    letters
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accents_and_capitals_do_not_matter() {
        assert_eq!(letters_of("Été à Noël, Œuvre"), "ete a noel, oeuvre");
        assert_eq!(letters_of("E\u{301}te\u{301}"), "ete", "as macOS writes it");
        assert_eq!(letters_of("日本 [1].TXT"), "日本 [1].txt");
    }

    fn copy(id: &str, host: &str, day: u32) -> Snapshot {
        let json = format!(
            r#"{{"id":"{id}","time":"2026-12-{day:02}T10:00:00Z","paths":["/a"],"hostname":"{host}","tags":["providence"]}}"#
        );
        serde_json::from_str(&json).unwrap()
    }

    fn now() -> Timestamp {
        "2026-12-20T10:00:00Z".parse().unwrap()
    }

    /// Puts a copy in without a repository: these came and those went.
    fn put(catalogue: &mut Catalogue, copy: &Snapshot, came: &[&str], went: &[&str]) {
        let (before, next) = {
            let (before, next) = catalogue
                .next(std::slice::from_ref(copy), now())
                .unwrap()
                .unwrap();
            (before, next.clone())
        };
        let transaction = catalogue.db.transaction().unwrap();
        transaction
            .execute(
                "INSERT INTO copies (snapshot, host, made) VALUES (?, ?, ?)",
                params![next.id, next.hostname, next.time.as_millisecond()],
            )
            .unwrap();
        let mut names = Names {
            copy: transaction.last_insert_rowid(),
            host: &next.hostname,
            transaction: &transaction,
            folder: None,
        };
        for path in went {
            names.close(path, before.as_ref().unwrap().id).unwrap();
        }
        for path in came {
            names.add(path, NodeKind::File).unwrap();
        }
        transaction.commit().unwrap();
    }

    fn told(catalogue: &Catalogue, text: &str) -> Vec<(String, Vec<String>, bool)> {
        let results = catalogue.search(text, 100).unwrap();
        let told = results.found.into_iter();
        told.map(|one| {
            let copies = one.copies.into_iter().map(|copy| copy.1).collect();
            (one.path, copies, one.is_removed)
        })
        .collect()
    }

    fn world() -> (tempfile::TempDir, Places) {
        let folder = tempfile::tempdir().unwrap();
        let places = Places::inside(folder.path().into());
        (folder, places)
    }

    #[test]
    fn a_name_is_found_in_the_copies_that_have_it() {
        let (_folder, places) = world();
        let mut catalogue = Catalogue::open(&places, "number").unwrap();
        let all = [
            copy("1", "desk", 1),
            copy("2", "desk", 2),
            copy("3", "desk", 3),
            copy("4", "desk", 4),
        ];
        put(
            &mut catalogue,
            &all[0],
            &["/a/Été.txt", "/a/photos/ete 1.jpg"],
            &[],
        );
        put(&mut catalogue, &all[1], &["/a/ete"], &["/a/Été.txt"]);
        put(&mut catalogue, &all[2], &["/a/Été.txt"], &["/a/ete"]);
        put(&mut catalogue, &all[3], &[], &["/a/Été.txt"]);
        let strings = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect::<Vec<_>>();

        // None of them is on this computer: the exact name comes first.
        assert_eq!(
            told(&catalogue, "ETE"),
            [
                ("/a/ete".into(), strings(&["2"]), true),
                (
                    "/a/photos/ete 1.jpg".into(),
                    strings(&["1", "2", "3", "4"]),
                    false
                ),
                ("/a/Été.txt".into(), strings(&["1", "3"]), true),
            ]
        );
        let paths = |text| {
            told(&catalogue, text)
                .into_iter()
                .map(|one| one.0)
                .collect::<Vec<_>>()
        };
        assert_eq!(paths("photos jpg"), ["/a/photos/ete 1.jpg"]);
        assert_eq!(
            paths("photos"),
            Vec::<String>::new(),
            "a folder alone is no name"
        );
        assert_eq!(paths("%"), Vec::<String>::new());
        assert_eq!(paths("  "), Vec::<String>::new());
        assert!(catalogue.search("ete", 1).unwrap().is_cut);

        // The last two are cleaned away: back to the state of the second.
        catalogue.forget_missing(&all[..2]).unwrap();
        assert_eq!(
            told(&catalogue, "ete")[0],
            ("/a/ete".into(), strings(&["2"]), false)
        );
        // And then the first one, with the names only it had.
        catalogue.forget_missing(&all[1..2]).unwrap();
        assert_eq!(
            told(&catalogue, "ete"),
            [
                ("/a/ete".into(), strings(&["2"]), false),
                ("/a/photos/ete 1.jpg".into(), strings(&["2"]), false),
            ]
        );
        catalogue.forget_missing(&[]).unwrap();
        assert_eq!(told(&catalogue, "ete"), []);
    }

    #[test]
    fn each_computer_has_its_own_past() {
        let (_folder, places) = world();
        let mut catalogue = Catalogue::open(&places, "number").unwrap();
        let (desk, laptop) = (copy("1", "desk", 1), copy("2", "laptop", 2));
        put(&mut catalogue, &desk, &["/a/x"], &[]);
        put(&mut catalogue, &laptop, &["/a/x", "/a/y"], &[]);
        let all = [desk, laptop, copy("3", "desk", 3)];
        let (before, next) = catalogue.next(&all, now()).unwrap().unwrap();
        assert_eq!(
            (before.unwrap().snapshot.as_str(), next.id.as_str()),
            ("1", "3")
        );
        put(&mut catalogue, &all[2], &[], &["/a/x"]);

        let x = &told(&catalogue, "x")[0];
        assert_eq!(x.1, ["1", "2"]);
        assert!(!x.2, "the laptop still has it");
        assert!(!catalogue.next(&all, now()).unwrap().is_some());
        assert_eq!(catalogue.coverage().copies, 3);
    }

    /// `diff` reads every folder of both copies. On a very large home folder it
    /// then waits a week, and goes straight to the newest copy.
    #[test]
    fn a_slow_repository_is_compared_once_a_week() {
        let (_folder, places) = world();
        let mut catalogue = Catalogue::open(&places, "number").unwrap();
        put(&mut catalogue, &copy("1", "desk", 1), &["/a/x"], &[]);
        note_pace(&catalogue.db, Duration::from_secs(121)).unwrap();
        let all = [1, 5, 7, 8].map(|day| copy(&day.to_string(), "desk", day));
        let at = |text: &str| text.parse::<Timestamp>().unwrap();
        let early = at("2026-12-07T12:00:00Z");
        assert!(catalogue.next(&all, early).unwrap().is_none());
        assert!(catalogue.is_behind(None, early), "it was never finished");
        catalogue.note("whole", 1).unwrap();
        assert!(!catalogue.is_behind(Some(all[2].time), early));
        let later = at("2026-12-08T12:00:00Z");
        assert!(catalogue.is_behind(Some(all[3].time), later));
        let (_, next) = catalogue
            .next(&all, at("2026-12-08T12:00:00Z"))
            .unwrap()
            .unwrap();
        assert_eq!(next.id, "8");

        // Someone asks for it now.
        let catalogue = catalogue.hurried(true);
        assert!(catalogue.is_behind(Some(all[2].time), early));
        let (_, next) = catalogue.next(&all, early).unwrap().unwrap();
        assert_eq!(next.id, "8");
        let catalogue = catalogue.hurried(false);

        // It was the computer that was busy that day.
        note_pace(&catalogue.db, Duration::from_secs(3)).unwrap();
        assert!(catalogue.is_behind(Some(all[2].time), early));
        let (_, next) = catalogue.next(&all, early).unwrap().unwrap();
        assert_eq!(next.id, "5", "one after the other again");
    }

    #[cfg(unix)]
    #[test]
    fn nobody_else_can_read_the_names() {
        use std::os::unix::fs::PermissionsExt;
        let (_folder, places) = world();
        let mut catalogue = Catalogue::open(&places, "number").unwrap();
        put(&mut catalogue, &copy("1", "desk", 1), &["/a/x"], &[]);
        let files: Vec<_> = fs::read_dir(places.catalogues()).unwrap().collect();
        assert!(files.len() > 1, "the journal of SQLite too");
        for file in files {
            let file = file.unwrap();
            let mode = file.metadata().unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "{:?}", file.file_name());
        }
        drop(catalogue);

        // The disk of this repository is no longer in the settings.
        let mut settings = Settings::default();
        tidy(&places, &settings).unwrap();
        assert!(Catalogue::read(&places, "number").is_none());
        settings.search = false;
        tidy(&places, &settings).unwrap();
        assert!(!places.catalogues().exists());
    }

    #[test]
    fn a_damaged_or_old_catalogue_is_made_again() {
        let (_folder, places) = world();
        let path = file(&places, "number");
        let fill = || {
            let mut catalogue = Catalogue::open(&places, "number").unwrap();
            let names: Vec<String> = (0..5000).map(|n| format!("/a/file {n}")).collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            put(&mut catalogue, &copy("1", "desk", 1), &names, &[]);
        };
        let covered = || Catalogue::read(&places, "number").map(|one| one.coverage().copies);

        fill();
        assert_eq!(covered(), Some(1));
        Connection::open(&path)
            .unwrap()
            .pragma_update(None, "user_version", FORMAT + 1)
            .unwrap();
        assert_eq!(covered(), None);
        assert_eq!(
            Catalogue::open(&places, "number")
                .unwrap()
                .coverage()
                .copies,
            0
        );

        // Cut in the middle, as after a full disk.
        fill();
        let size = fs::metadata(&path).unwrap().len();
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(size / 2)
            .unwrap();
        let read = Catalogue::read(&places, "number");
        assert!(read.is_none_or(|one| one.search("file 4999", 10).is_err()));
        assert_eq!(covered(), None, "it was removed");

        fill();
        fs::write(&path, "not a database, whatever its name says").unwrap();
        assert_eq!(covered(), None);
        assert_eq!(
            Catalogue::open(&places, "number")
                .unwrap()
                .coverage()
                .copies,
            0
        );
    }
}
