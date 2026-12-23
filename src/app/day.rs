//! What one copy changed next to the copy before it: the line under the axis, and
//! the cards of the files that came, changed or went.

use super::rescue::{Doubt, Rescue};
use super::{App, Message, Notice};
use crate::background::{self, Event};
use crate::engine::Failure;
use crate::engine::difference::{Altered, Change, previous};
use crate::engine::exclusion::Exclusion;
use crate::engine::reach;
use crate::engine::repository::{NodeKind, is_inside, parent, path_on_disk};
use crate::engine::restic::Cancel;
use crate::engine::setup::path_to_leave_out;
use crate::i18n::{t, t_with};
use crate::wording;
use crate::wording::amount::number;
use crate::wording::state::{Mood, last_name};
use iced::Task;
use jiff::civil::Date;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::iter::successors;

/// The answers that are kept. Two copies of a large folder may differ by a
/// hundred thousand names.
const KEPT: usize = 12;

#[derive(Debug, Default)]
pub struct DayView {
    /// By copy: its number is the one of no other copy.
    answers: HashMap<String, Answer>,
    /// The line is on the screen.
    pub is_open: bool,
    /// The cards show only this.
    pub filter: Option<Change>,
    /// The cards of the open folder, worked out from the answer when one of the
    /// two changes.
    pub sifted: Vec<Sifted>,
    asking: Option<Cancel>,
}

#[derive(Debug)]
pub enum Answer {
    Asking,
    /// Nothing came before this copy.
    First,
    Ready(Changes),
    Failed(Failure),
}

#[derive(Debug)]
pub struct Changes {
    /// The copy before, by number, and its day.
    pub before: String,
    pub date: Date,
    /// How many files came, changed and went.
    pub files: [u64; 3],
    /// Their sizes are known too.
    pub is_measured: bool,
    altered: Vec<Altered>,
}

/// A card of a file that changed, or of a folder that holds some.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sifted {
    pub path: String,
    pub kind: NodeKind,
    /// How many of these files are inside.
    pub files: u64,
    pub bytes: Option<u64>,
}

#[derive(Debug, Clone)]
pub enum DayMessage {
    /// What did the copy under the handle change?
    Ask,
    Answered(String, Event<Vec<Altered>, Result<Vec<Altered>, Failure>>),
    /// Shows the files that came, changed or went, or all files again.
    Filter(Change),
    /// Takes the line away.
    Close,
    /// Leaves what is ticked out of the copies to come.
    LeaveOut,
    /// How many files the ticked folders hold in all.
    Weighed(Result<u64, Failure>),
    /// The user knows that whole folders go.
    LeaveOutAll,
    /// Takes rules away again.
    TakeIn(Vec<Exclusion>),
}

/// How many files whole folders hold.
#[derive(Debug)]
pub enum Weight {
    Asking(Cancel),
    Known(u64),
    /// The copy cannot be read.
    Unknown,
}

impl Changes {
    pub fn new(before: String, date: Date, altered: Vec<Altered>, is_measured: bool) -> Self {
        let mut files = [0; 3];
        for one in altered.iter().filter(|one| one.kind != NodeKind::Folder) {
            files[one.change as usize] += 1;
        }
        Self {
            before,
            date,
            files,
            is_measured,
            altered,
        }
    }

    /// What `folder` holds of the files of one kind, the largest first.
    pub fn inside(&self, folder: &str, change: Change) -> Vec<Sifted> {
        let start = folder.trim_end_matches('/').len() + 1;
        let mut cards: HashMap<&str, Sifted> = HashMap::new();
        let of_it = |one: &&Altered| one.change == change && one.kind != NodeKind::Folder;
        for one in self.altered.iter().filter(of_it) {
            if !is_inside(&one.path, folder) || one.path.len() <= start {
                continue;
            }
            let end = one.path[start..].find('/').map(|end| start + end);
            let path = &one.path[..end.unwrap_or(one.path.len())];
            let card = cards.entry(path).or_insert_with(|| Sifted {
                path: path.to_string(),
                kind: end.map_or(one.kind, |_| NodeKind::Folder),
                files: 0,
                bytes: self.is_measured.then_some(0),
            });
            card.files += 1;
            card.bytes = card.bytes.zip(one.size).map(|(all, size)| all + size);
        }
        sorted(cards.into_values().collect())
    }

    /// How many of these files are somewhere in `folder`.
    pub fn files_in(&self, folder: &str, change: Change) -> u64 {
        let all = self.altered.iter();
        let of_it = |one: &&Altered| one.change == change && one.kind != NodeKind::Folder;
        all.filter(of_it)
            .filter(|one| is_inside(&one.path, folder))
            .count() as u64
    }

    /// The fewest paths that stand for these files. A folder that came or went as a whole
    /// holds nothing else, and stands for all of its files.
    pub fn paths_in(&self, folder: &str, change: Change) -> BTreeSet<String> {
        let of_it = |one: &&Altered| one.change == change && is_inside(&one.path, folder);
        let is_whole = |one: &&Altered| {
            one.kind == NodeKind::Folder && matches!(change, Change::Added | Change::Removed)
        };
        let all = || self.altered.iter().filter(of_it);
        let whole: HashSet<&str> = all()
            .filter(is_whole)
            .map(|one| one.path.as_str())
            .collect();
        let files = all().filter(|one| one.kind != NodeKind::Folder);
        let outermost = |one: &Altered| {
            let around = successors(Some(one.path.as_str()), |path| parent(path));
            let around = around.take_while(|path| is_inside(path, folder));
            let last = around.filter(|path| whole.contains(path)).last();
            last.unwrap_or(&one.path).to_string()
        };
        files.map(outermost).collect()
    }

    /// The same for the folders of the first level, without the empty ones.
    fn in_each(&self, folders: impl Iterator<Item = String>, change: Change) -> Vec<Sifted> {
        let of = |path: String| {
            let inside = self.inside(&path, change);
            let card = Sifted {
                kind: NodeKind::Folder,
                files: inside.iter().map(|one| one.files).sum(),
                bytes: inside.iter().map(|one| one.bytes).sum(),
                path,
            };
            (card.files > 0).then_some(card)
        };
        sorted(folders.filter_map(of).collect())
    }
}

/// The largest first, and by name while the sizes are not known.
fn sorted(mut cards: Vec<Sifted>) -> Vec<Sifted> {
    cards.sort_by_cached_key(|one| {
        let is_folder = one.bytes.is_none() && one.kind == NodeKind::Folder;
        (
            std::cmp::Reverse(one.bytes),
            !is_folder,
            one.path.to_lowercase(),
        )
    });
    cards
}

impl DayView {
    pub fn answer(&self, snapshot: &str) -> Option<&Answer> {
        self.answers.get(snapshot)
    }

    pub fn changes(&self, snapshot: &str) -> Option<&Changes> {
        match self.answer(snapshot)? {
            Answer::Ready(changes) => Some(changes),
            _ => None,
        }
    }

    #[cfg(test)]
    pub fn know(&mut self, snapshot: &str, answer: Answer) {
        self.is_open = true;
        self.answers.insert(snapshot.into(), answer);
    }
}

impl App {
    /// The line about the copy under the handle, when it is open.
    pub fn told_day(&self) -> Option<&Answer> {
        let day = &self.home.day;
        let copy = self.home.past.copy()?;
        day.answer(&copy.snapshot)
            .filter(|_| day.is_open && self.home.trace.is_none())
    }

    pub(super) fn update_day(&mut self, message: DayMessage) -> Task<Message> {
        match message {
            DayMessage::Ask => return self.ask_day(),
            DayMessage::Answered(snapshot, event) => return self.hear_day(&snapshot, event),
            DayMessage::Filter(change) => {
                if self.home.is_rescuing() {
                    return self.wait_for_rescue();
                }
                let is_on = self.home.day.filter == Some(change);
                self.home.day.filter = (!is_on).then_some(change);
                self.close_search();
                // What went is in another copy than what came.
                self.home.ticks.clear();
                return self.open(None);
            }
            DayMessage::Close => {
                self.home.day.is_open = false;
                self.stop_asking();
                if self.home.day.filter.take().is_some() {
                    self.home.ticks.clear();
                    return self.open(None);
                }
            }
            DayMessage::LeaveOut => return self.leave_out_ticked(),
            DayMessage::Weighed(result) => {
                if let Rescue::Unsure(Doubt::LeaveOut { files, .. }) = &mut self.home.rescue {
                    *files = result.map_or(Weight::Unknown, Weight::Known);
                }
            }
            DayMessage::LeaveOutAll => {
                if let Rescue::Unsure(Doubt::LeaveOut { rules, .. }) = &self.home.rescue {
                    let rules = rules.clone();
                    self.forget_rescue();
                    return self.leave_out(rules, Mood::Warning);
                }
            }
            DayMessage::TakeIn(rules) => {
                self.notice = None;
                let changed = self.change(move |settings| {
                    settings.exclusions.retain(|rule| !rules.contains(rule));
                });
                if self.notice.is_none() {
                    self.notice = Some(Notice::information(t("taken_in_again")));
                }
                return changed;
            }
        }
        Task::none()
    }

    /// Ends a question whose answer nobody waits for any more.
    pub(super) fn stop_asking(&mut self) {
        let day = &mut self.home.day;
        if let Some(asking) = day.asking.take() {
            asking.stop();
            day.answers.retain(|_, one| !matches!(one, Answer::Asking));
        }
    }

    fn ask_day(&mut self) -> Task<Message> {
        if self.home.trace.is_some() {
            return Task::none();
        }
        let Some(copy) = self.home.past.copy().cloned() else {
            return Task::none();
        };
        self.home.day.is_open = true;
        let known = self.home.day.answer(&copy.snapshot);
        if known.is_some_and(|one| !matches!(one, Answer::Failed(_))) {
            return Task::none();
        }
        self.stop_asking();
        let number = copy.snapshot.clone();
        let (listed, access) = (
            self.home.listed(&copy.destination),
            self.access(&copy.destination),
        );
        let is_there = listed.iter().any(|one| one.id == number);
        let answer = match previous(listed, &number) {
            _ if !copy.here => {
                let destination = access.map(|access| access.destination);
                let why =
                    destination.map_or(Failure::DestinationAbsent, |one| reach::why_absent(&one));
                Err(Answer::Failed(why))
            }
            // The list of copies is still on its way.
            None if !is_there => return Task::none(),
            None => Err(Answer::First),
            Some(before) => access
                .map(|access| (access, before.clone()))
                .ok_or(Answer::First),
        };
        let (access, before) = match answer {
            Ok(both) => both,
            Err(answer) => {
                self.home.day.answers.insert(number, answer);
                return Task::none();
            }
        };

        let cancel = Cancel::default();
        let day = &mut self.home.day;
        if day.answers.len() >= KEPT {
            day.answers.clear();
        }
        day.answers.insert(number.clone(), Answer::Asking);
        day.asking = Some(cancel.clone());
        let after = number.clone();
        background::run(move |progress| {
            let _reading = access.reading()?;
            let repository = access.open(&cancel)?;
            let mut altered = repository.difference(&before.id, &after, &cancel)?;
            // The names are worth showing at once. The sizes need another list.
            progress.send(altered.clone());
            altered.sort_by_key(|one| one.change != Change::Removed);
            let went = altered.partition_point(|one| one.change == Change::Removed);
            let (went, there) = altered.split_at_mut(went);
            repository.measure_altered(&before.id, went, &cancel)?;
            repository.measure_altered(&after, there, &cancel)?;
            Ok(altered)
        })
        .map(move |event| DayMessage::Answered(number.clone(), event).into())
    }

    fn hear_day(
        &mut self,
        snapshot: &str,
        event: Event<Vec<Altered>, Result<Vec<Altered>, Failure>>,
    ) -> Task<Message> {
        let is_done = matches!(event, Event::Done(_));
        let before = previous(self.home.listed_with(snapshot), snapshot)
            .map(|one| (one.id.clone(), one.time));
        let answer = match (event, before) {
            (Event::Done(Err(Failure::Stopped)), _) => return Task::none(),
            (Event::Done(Err(failure)), _) => {
                // The names are there. Only their sizes are missing.
                if self.home.day.changes(snapshot).is_some() {
                    tracing::warn!("cannot measure what changed: {failure:?}");
                    return Task::none();
                }
                Answer::Failed(failure)
            }
            (Event::Progress(altered) | Event::Done(Ok(altered)), Some((before, made))) => {
                let date = made.to_zoned_datetime(self.now.time_zone().clone()).date();
                Answer::Ready(Changes::new(before, date, altered, is_done))
            }
            (_, None) => return Task::none(),
        };
        self.home.day.answers.insert(snapshot.to_string(), answer);
        if is_done {
            self.home.day.asking = None;
        }
        self.sift();
        Task::none()
    }

    /// What the cards show of the copy under the handle, when they show a part of it.
    pub(super) fn sieve(&self) -> Option<(&Changes, Change)> {
        let day = &self.home.day;
        let changes = day.changes(&self.home.past.copy()?.snapshot)?;
        Some((changes, day.filter?))
    }

    /// Works out the cards of the open folder again.
    pub(super) fn sift(&mut self) {
        let snapshot = self.home.past.copy().map(|copy| copy.snapshot.clone());
        let day = &self.home.day;
        let changes = snapshot.and_then(|snapshot| day.changes(&snapshot));
        let sifted = match (day.filter, changes) {
            (Some(filter), Some(changes)) => match &self.home.folder {
                Some(folder) => changes.inside(folder, filter),
                None => {
                    let roots = self.roots().into_iter().filter(|root| !root.missing);
                    let paths = roots.flat_map(|root| match root.games.as_slice() {
                        [] => vec![root.path],
                        games => games.iter().map(|game| game.path.clone()).collect(),
                    });
                    changes.in_each(paths, filter)
                }
            },
            _ => Vec::new(),
        };
        self.home.day.sifted = sifted;
    }

    /// Adds what is ticked to the rules of the user. A folder goes as a whole, and the
    /// cards show a few of its files only: the user hears how many there are first.
    fn leave_out_ticked(&mut self) -> Task<Message> {
        let Some(settings) = self.settings().filter(|_| !self.home.is_rescuing()) else {
            return Task::none();
        };
        let paths = self.home.ticks.paths();
        let rules = paths
            .iter()
            .map(|path| path_to_leave_out(&path_on_disk(path), settings));
        let rules: Vec<Exclusion> = match rules.collect() {
            Ok(rules) => rules,
            Err(refusal) => {
                self.notice = Some(Notice::warning(wording::refusal(&refusal)));
                return Task::none();
            }
        };
        let folders = self.home.ticks.iter();
        let folders = folders.filter(|(_, kind)| *kind == NodeKind::Folder);
        let folders: Vec<String> = folders.map(|(path, _)| self.name_of_card(path)).collect();
        if folders.is_empty() {
            return self.leave_out(rules, Mood::Safe);
        }

        let cancel = Cancel::default();
        let source = self.access_shown().zip(self.source());
        self.notice = None;
        self.home.rescue = Rescue::Unsure(Doubt::LeaveOut {
            rules,
            folders,
            files: match source {
                Some(_) => Weight::Asking(cancel.clone()),
                None => Weight::Unknown,
            },
        });
        let Some((access, (snapshot, _))) = source else {
            return Task::none();
        };
        background::once(move || {
            let _reading = access.reading()?;
            let counts = access.open(&cancel)?.count(&snapshot, &paths, &cancel)?;
            Ok(counts.iter().map(|one| one.files).sum())
        })
        .map(|result| DayMessage::Weighed(result).into())
    }

    fn leave_out(&mut self, mut rules: Vec<Exclusion>, mood: Mood) -> Task<Message> {
        let known = self.settings().map(|settings| &settings.exclusions);
        rules.retain(|rule| known.is_none_or(|known| !known.contains(rule)));
        let what = match rules.as_slice() {
            [rule] => t_with("left_out_later_one", &[("name", last_name(rule.as_str()))]),
            _ => t_with("left_out_later_many", &[("n", &number(rules.len() as u64))]),
        };
        self.home.ticks.clear();
        self.notice = None;
        let new = rules.clone();
        let changed = self.change(move |settings| settings.exclusions.extend(new.iter().cloned()));
        // A failure to save has a notice of its own.
        if self.notice.is_none() {
            self.notice = Some(Notice {
                mood,
                todo: Some(t("left_out_later_todo").to_string()),
                left_out: rules,
                ..Notice::warning(&what)
            });
        }
        changed
    }

    /// The name on the card of a file or a folder that changed.
    pub fn name_of_card(&self, path: &str) -> String {
        let is_first_level = self.home.folder.is_none();
        let games = is_first_level.then(|| self.games()).into_iter().flatten();
        let game = games.into_iter().find(|game| game.path == path);
        game.map_or_else(|| last_name(path).to_string(), |game| game.name)
    }

    /// Is there anything to show for the filter that is on?
    pub fn sifted(&self) -> Option<&[Sifted]> {
        self.home.day.filter?;
        // A folder that was opened from another place is shown whole.
        Some(&self.home.day.sifted)
    }
}

impl From<DayMessage> for Message {
    fn from(message: DayMessage) -> Self {
        Self::Day(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn altered(path: &str, change: Change, size: u64) -> Altered {
        Altered {
            path: path.into(),
            change,
            kind: NodeKind::File,
            size: Some(size),
        }
    }

    #[test]
    fn the_largest_additions_come_first() {
        let mut all = vec![
            altered("/a/small", Change::Added, 5),
            altered("/a/films/one.mkv", Change::Added, 700),
            altered("/a/films/two.mkv", Change::Added, 300),
            altered("/a/large.iso", Change::Added, 900),
            altered("/ab/other", Change::Added, 1),
            altered("/a/old", Change::Removed, 50),
        ];
        all.push(Altered {
            kind: NodeKind::Folder,
            ..altered("/a/films", Change::Added, 0)
        });
        let date = "2026-12-01".parse().unwrap();
        let changes = Changes::new("before".into(), date, all.clone(), true);
        assert_eq!(changes.files, [5, 0, 1]);
        let told = |cards: Vec<Sifted>| {
            cards
                .into_iter()
                .map(|one| (one.path, one.files, one.bytes))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            told(changes.inside("/a", Change::Added)),
            [
                ("/a/films".into(), 2, Some(1000)),
                ("/a/large.iso".into(), 1, Some(900)),
                ("/a/small".into(), 1, Some(5)),
            ]
        );
        let roots = ["/a", "/ab", "/empty"].map(String::from);
        assert_eq!(
            told(changes.in_each(roots.into_iter(), Change::Added)),
            [("/a".into(), 4, Some(1905)), ("/ab".into(), 1, Some(1))]
        );

        // A folder that came as a whole stands for its files, one that was there does not.
        let paths = |folder: &str, change| {
            let paths = changes.paths_in(folder, change).into_iter();
            paths.collect::<Vec<_>>()
        };
        assert_eq!(
            paths("/a", Change::Added),
            ["/a/films", "/a/large.iso", "/a/small"]
        );
        assert_eq!(changes.files_in("/a", Change::Added), 4);
        assert_eq!(paths("/a", Change::Removed), ["/a/old"]);
        assert_eq!(
            paths("/a/films/two.mkv", Change::Added),
            ["/a/films/two.mkv"],
            "never more than what is ticked"
        );

        // Before the sizes: folders first, then the names.
        let names = Changes::new("before".into(), date, all, false);
        let names: Vec<_> = told(names.inside("/a", Change::Added));
        let names: Vec<_> = names.iter().map(|one| one.0.as_str()).collect();
        assert_eq!(names, ["/a/films", "/a/large.iso", "/a/small"]);
    }
}
