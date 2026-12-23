//! The search over all dates: what is typed, what was found, and the one result
//! that is chosen.

use super::home::Panel;
use super::{App, Message};
use crate::background;
use crate::engine::Places;
use crate::engine::catalogue::{Catalogue, Found, Results};
use crate::engine::repository::{NodeKind, parent};
use crate::engine::request::Request;
use crate::ui::focus;
use iced::Task;
use iced::widget::operation;
use jiff::Timestamp;
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

/// The field where the search is typed.
pub const FIELD: &str = "search";
/// How many names are read. A shorter list is found by typing more.
const LIMIT: usize = 400;

#[derive(Debug, Default)]
pub struct Search {
    pub text: String,
    /// `None` until the first answer.
    pub answer: Option<Answer>,
    /// The path of the result that is chosen.
    pub chosen: Option<String>,
    /// The rank of the last question. An answer to an older one is of no use.
    asked: Arc<AtomicU64>,
}

/// What the lists of names said.
#[derive(Debug, Clone, Default)]
pub struct Answer {
    pub results: Vec<Hit>,
    pub is_cut: bool,
    /// The destinations with copies this search knows nothing about.
    pub gaps: Vec<Gap>,
    /// There is no list at all.
    pub is_empty_handed: bool,
}

/// A destination whose list of names does not hold all its copies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gap {
    /// The number of the destination.
    pub id: String,
    pub name: String,
    /// The last copy in the list. `None` when there is no list.
    pub until: Option<Timestamp>,
}

/// A name that was found, in the copies of one disk or of several.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub path: String,
    pub kind: NodeKind,
    pub is_gone: bool,
    pub last_seen: Timestamp,
    /// The copies that have it: the disk, the date, and the number.
    pub copies: Vec<(String, Timestamp, String)>,
}

#[derive(Debug, Clone)]
pub enum SearchMessage {
    /// A letter typed on the main screen, or nothing for a click on "Search".
    Begin(String),
    Typed(String),
    Answered(u64, Option<Answer>),
    /// A click on a result.
    Choose(String),
    /// Opens the folder of a result.
    Open(String),
    /// From the field to the first result.
    Results,
    /// Makes the missing lists now.
    Prepare,
    Close,
}

impl App {
    pub(super) fn update_search(&mut self, message: SearchMessage) -> Task<Message> {
        match message {
            SearchMessage::Begin(text) => {
                if self.home.is_rescuing() {
                    return self.wait_for_rescue();
                }
                if self.home.past.copy().is_none() || !self.is_home() {
                    return Task::none();
                }
                let closed = self.close_trace();
                self.home.day.filter = None;
                self.home.ticks.clear();
                self.forget_rescue();
                self.home.limit = super::home::PAGE;
                let search = self.home.search.get_or_insert_default();
                // The word that led to a result is over. A new one begins.
                if !text.is_empty() && search.chosen.take().is_some() {
                    search.text.clear();
                }
                search.text.push_str(&text);
                let field = operation::focus(FIELD).chain(operation::move_cursor_to_end(FIELD));
                Task::batch([closed, field, self.look_for()])
            }
            SearchMessage::Typed(text) => {
                let Some(search) = &mut self.home.search else {
                    return Task::none();
                };
                search.text = text;
                self.look_for()
            }
            SearchMessage::Answered(rank, answer) => {
                let Some(search) = &mut self.home.search else {
                    return Task::none();
                };
                if let Some(answer) = answer
                    && search.asked.load(Ordering::Relaxed) == rank
                {
                    // What is chosen stays, as long as it is among the results.
                    let is_there =
                        |path: &String| answer.results.iter().any(|one| one.path == *path);
                    if !search.chosen.as_ref().is_some_and(is_there) {
                        search.chosen = None;
                        self.home.ticks.clear();
                    }
                    search.answer = Some(answer);
                }
                Task::none()
            }
            SearchMessage::Choose(path) => self.choose_result(&path),
            SearchMessage::Open(path) => {
                let chosen = self.choose_result(&path);
                let Some(hit) = self.chosen_result().cloned() else {
                    return chosen;
                };
                let Some(copy) = self.home.past.copy().cloned() else {
                    return chosen;
                };
                self.home.search = None;
                let folder = match hit.kind {
                    NodeKind::Folder => {
                        self.home.ticks.clear();
                        Some(hit.path)
                    }
                    _ => parent(&hit.path).map(str::to_string),
                };
                self.home.focus_cards = true;
                Task::batch([chosen, self.see(copy.destination, &copy.snapshot, folder)])
            }
            SearchMessage::Results if self.search().is_some() => {
                focus::on(crate::view::folders::FIRST_CARD)
            }
            SearchMessage::Results => Task::none(),
            SearchMessage::Prepare => {
                let ids = self.gaps_here();
                self.ask(ids, Request::Names)
            }
            SearchMessage::Close => {
                self.close_search();
                Task::none()
            }
        }
    }

    pub(super) fn close_search(&mut self) {
        if self.home.search.take().is_some() {
            self.home.ticks.clear();
            self.home.limit = super::home::PAGE;
        }
    }

    /// The lists of names changed: what was found may be more, or nothing.
    pub(super) fn search_again(&mut self) {
        if let Some(search) = &mut self.home.search {
            search.answer = None;
            search.asked.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Is a search on the screen?
    pub fn search(&self) -> Option<&Search> {
        let search = self.home.search.as_ref()?;
        (self.home.trace.is_none() && self.home.panel == Panel::None).then_some(search)
    }

    /// The destinations with a gap that a pass can fill now.
    pub fn gaps_here(&self) -> Vec<String> {
        let answer = self.search().and_then(|search| search.answer.as_ref());
        let gaps = answer.into_iter().flat_map(|answer| &answer.gaps);
        let ids = gaps.map(|gap| gap.id.clone());
        ids.filter(|id| self.is_here(id)).collect()
    }

    /// The names found for what is typed.
    pub fn results(&self) -> &[Hit] {
        let answer = self.search().and_then(|search| search.answer.as_ref());
        answer.map_or(&[], |answer| &answer.results)
    }

    pub fn chosen_result(&self) -> Option<&Hit> {
        let chosen = self.search()?.chosen.as_ref()?;
        self.results().iter().find(|one| one.path == *chosen)
    }

    /// Reads the lists of names for the search that is open, a moment after the last
    /// letter.
    pub(super) fn look_for(&mut self) -> Task<Message> {
        let (Some(places), Some(status), Some(search)) =
            (self.places.clone(), self.status(), &self.home.search)
        else {
            return Task::none();
        };
        let only = self.home.only.as_ref();
        let shown = status.destinations.iter();
        let repositories: Vec<Wanted> = shown
            .filter(|one| only.is_none_or(|only| one.destination.id == *only))
            .filter_map(|one| {
                let of = &one.destination;
                Some(Wanted {
                    id: of.id.clone(),
                    name: of.name.clone(),
                    repository: of.repository.clone()?,
                    has_copies: one.had_copies || !self.home.listed(&of.id).is_empty(),
                    newest: one.last_copy.as_ref().map(|(made, _)| *made),
                })
            })
            .collect();
        let asked = search.asked.clone();
        let rank = asked.fetch_add(1, Ordering::Relaxed) + 1;
        let text = search.text.clone();
        background::once(move || {
            thread::sleep(Duration::from_millis(120));
            if asked.load(Ordering::Relaxed) != rank {
                return None;
            }
            let lists = repositories.into_iter();
            let lists = lists.map(|wanted| wanted.search(&places, &text));
            Some(together(lists.collect()))
        })
        .map(move |answer| SearchMessage::Answered(rank, answer).into())
    }

    /// Chooses a result: the handle goes to the last copy that has it, unless the
    /// one it is on does.
    fn choose_result(&mut self, path: &str) -> Task<Message> {
        if self.home.is_rescuing() {
            return self.wait_for_rescue();
        }
        let Some(hit) = self.results().iter().find(|one| one.path == path).cloned() else {
            return Task::none();
        };
        let is_chosen = self.search().and_then(|search| search.chosen.as_deref()) == Some(path);
        self.home.ticks.clear();
        self.forget_rescue();
        if is_chosen {
            if let Some(search) = &mut self.home.search {
                search.chosen = None;
            }
            return Task::none();
        }
        let current = self.home.past.copy().map(|copy| copy.recorded.clone());
        let has_it = |copy: &(String, Timestamp, String)| Some(&copy.2) == current.as_ref();
        if !hit.copies.iter().any(has_it) {
            // A copy on a disk that is there can be opened.
            let copies = || hit.copies.iter().rev();
            let best = copies()
                .find(|(id, ..)| self.is_here(id))
                .or_else(|| copies().next());
            if let Some((_, _, number)) = best {
                self.home.past.choose_copy(number);
            }
        }
        if let Some(search) = &mut self.home.search {
            search.chosen = Some(hit.path.clone());
        }
        self.tick(&hit.path, hit.kind);
        Task::none()
    }

    /// The bars of the days when the chosen result existed. `None` when nothing is
    /// chosen: all days are alike then.
    pub fn lit_days(&self) -> Option<Vec<bool>> {
        let hit = self.chosen_result()?;
        let numbers: HashSet<&str> = hit.copies.iter().map(|copy| copy.2.as_str()).collect();
        Some(self.home.past.bars_with(&numbers))
    }
}

/// A destination whose names are searched.
struct Wanted {
    id: String,
    name: String,
    /// The number of its repository.
    repository: String,
    has_copies: bool,
    /// When this computer made its last copy there.
    newest: Option<Timestamp>,
}

/// What one list said. No results when there is no list.
struct List {
    id: String,
    results: Option<Results>,
    gap: Option<Gap>,
}

impl Wanted {
    fn search(self, places: &Places, text: &str) -> List {
        let catalogue = Catalogue::read(places, &self.repository).map(|one| one.hurried(true));
        let results = catalogue.as_ref().and_then(|catalogue| {
            let results = catalogue.search(text, LIMIT);
            let results = results.inspect_err(|failure| {
                tracing::warn!("cannot search: {failure:?}");
            });
            results.ok()
        });
        // A list that is behind on purpose, because the repository is slow, is behind.
        let list = catalogue.filter(|_| results.is_some());
        let is_behind = list
            .as_ref()
            .is_none_or(|list| list.is_behind(self.newest, Timestamp::now()));
        let gap = (self.has_copies && is_behind).then(|| Gap {
            id: self.id.clone(),
            name: self.name,
            until: list.and_then(|list| list.coverage().newest),
        });
        List {
            id: self.id,
            results,
            gap,
        }
    }
}

/// The lists of several disks as one.
fn together(lists: Vec<List>) -> Answer {
    let mut answer = Answer {
        is_empty_handed: lists.iter().all(|list| list.results.is_none()),
        ..Answer::default()
    };
    for list in lists {
        answer.gaps.extend(list.gap);
        let Some(results) = list.results else {
            continue;
        };
        answer.is_cut |= results.is_cut;
        for found in results.found {
            add(&mut answer.results, &list.id, found);
        }
    }
    // Each list has its best first. Together, what is gone stays first.
    answer.results.sort_by_key(|one| !one.is_gone);
    answer
}

fn add(hits: &mut Vec<Hit>, disk: &str, found: Found) {
    let last_seen = found.last().map_or(Timestamp::MIN, |last| last.0);
    let copies = found.copies.into_iter();
    let copies = copies.map(|(made, number)| (disk.to_string(), made, number));
    match hits.iter_mut().find(|one| one.path == found.path) {
        Some(hit) => {
            hit.copies.extend(copies);
            hit.copies.sort_by_key(|copy| copy.1);
            hit.last_seen = hit.last_seen.max(last_seen);
        }
        None => hits.push(Hit {
            path: found.path,
            kind: found.kind,
            is_gone: found.is_gone,
            last_seen,
            copies: copies.collect(),
        }),
    }
}

/// The results in the order of the cards, for a test or a picture.
#[cfg(test)]
pub fn made_up(text: &str, results: Vec<Hit>) -> Search {
    Search {
        text: text.into(),
        answer: Some(Answer {
            results,
            ..Answer::default()
        }),
        ..Search::default()
    }
}

impl From<SearchMessage> for Message {
    fn from(message: SearchMessage) -> Self {
        Self::Search(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_disks_give_one_list() {
        let at = |day: u32| -> Timestamp { format!("2026-12-{day:02}T10:00:00Z").parse().unwrap() };
        let found = |path: &str, is_gone, copies: &[(u32, &str)]| Found {
            path: path.into(),
            kind: NodeKind::File,
            copies: copies
                .iter()
                .map(|(day, number)| (at(*day), number.to_string()))
                .collect(),
            is_removed: is_gone,
            is_gone,
        };
        let list = |found: Vec<Found>| Results {
            found,
            is_cut: false,
        };
        let of = |id: &str, results, until: Option<Option<u32>>| List {
            id: id.into(),
            results,
            gap: until.map(|until| Gap {
                id: id.into(),
                name: id.into(),
                until: until.map(at),
            }),
        };
        let one = list(vec![found("/a", false, &[(1, "x1"), (3, "x3")])]);
        let two = list(vec![
            found("/b", true, &[(2, "y2")]),
            found("/a", false, &[(2, "y2")]),
        ]);
        let answer = together(vec![
            of("x", Some(one.clone()), None),
            of("y", Some(two), Some(Some(2))),
        ]);
        let paths: Vec<_> = answer.results.iter().map(|one| one.path.as_str()).collect();
        assert_eq!(paths, ["/b", "/a"], "what is gone comes first");
        let numbers: Vec<_> = answer.results[1]
            .copies
            .iter()
            .map(|one| one.2.as_str())
            .collect();
        assert_eq!(numbers, ["x1", "y2", "x3"]);
        let gaps: Vec<_> = answer.gaps.iter().map(|gap| gap.until).collect();
        assert_eq!(gaps, [Some(at(2))], "the first list is whole");

        let answer = together(vec![of("x", Some(one), None), of("y", None, Some(None))]);
        assert_eq!((answer.gaps.len(), answer.is_empty_handed), (1, false));
        assert!(together(vec![of("y", None, Some(None))]).is_empty_handed);
    }
}
