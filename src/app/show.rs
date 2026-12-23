//! `providence show FILE`: the window opens on the versions of a file, or says why it
//! has none.

use super::home::HomeMessage;
use super::{App, Message, Notice, Page};
use crate::background;
use crate::engine::messages::Snapshot;
use crate::engine::repository::path_in_copy;
use crate::engine::restic::Cancel;
use crate::engine::settings::Settings;
use crate::engine::versions::{Kept, Version};
use crate::engine::{Failure, caches::Scan, files};
use crate::i18n::{t, t_with};
use crate::wording::state::{last_name, lower_first};
use crate::wording::{about, explain_here};
use iced::Task;
use std::path::{Path, PathBuf};

/// Where the copies have it.
#[derive(Debug, Clone)]
pub enum Place {
    File {
        destination: String,
        versions: Vec<Version>,
    },
    Folder {
        destination: String,
        snapshot: String,
    },
    /// The copies of these destinations could not be read, each with the reason. With
    /// none, no copy has it.
    Nowhere(Vec<Unread>),
}

/// A destination whose copies were not looked at.
#[derive(Debug, Clone)]
pub struct Unread {
    name: String,
    /// `None` when it was not there.
    failure: Option<Failure>,
}

#[derive(Debug, Clone)]
pub enum ShowMessage {
    Found(PathBuf, Place),
}

impl App {
    /// Looks for the file someone asked to see, once the copies are listed.
    pub(super) fn show_file(&mut self) -> Task<Message> {
        let is_ready = matches!(self.page, Page::Home)
            && self.settings().is_some()
            && self.home.reading == 0
            && !self.home.is_rescuing();
        let Some(path) = self.to_show.take_if(|_| is_ready) else {
            return Task::none();
        };
        let path = plain(&path);
        let status = self.status();
        let destinations = status.into_iter().flat_map(|status| &status.destinations);
        let (mut here, mut unread) = (Vec::new(), Vec::new());
        for one in destinations.map(|one| &one.destination) {
            let copies = self.home.listed(&one.id).to_vec();
            match self.access(&one.id).filter(|_| self.is_here(&one.id)) {
                Some(access) if !copies.is_empty() => here.push((access, copies, one.clone())),
                Some(_) if self.home.has_list(&one.id) => {}
                _ => unread.push(Unread {
                    name: one.name.clone(),
                    failure: None,
                }),
            }
        }
        if here.is_empty() && !unread.is_empty() {
            self.notice = Some(Notice {
                todo: Some(t("show_no_disk").to_string()),
                ..Notice::warning(&t_with("show_not_now", &[("name", &name(&path))]))
            });
            return Task::none();
        }
        let wanted = path_in_copy(&path);
        let cancel = Cancel::default();
        if let Some(before) = self.home.showing.replace(cancel.clone()) {
            before.stop();
        }
        background::once(move || {
            for (access, copies, destination) in here {
                let reading = access.reading();
                let opened = reading.and_then(|reading| Ok((reading, access.open(&cancel)?)));
                let kept = opened.and_then(|(_reading, repository)| {
                    let copies: Vec<&Snapshot> = copies.iter().collect();
                    repository.kept(&wanted, &copies, &cancel)
                });
                let (destination, name) = (destination.id, destination.name);
                match kept {
                    Ok(Kept::File(versions)) => {
                        return Some(Place::File {
                            destination,
                            versions,
                        });
                    }
                    Ok(Kept::Folder(snapshot)) => {
                        return Some(Place::Folder {
                            destination,
                            snapshot,
                        });
                    }
                    Ok(Kept::Nothing) => {}
                    Err(Failure::Stopped) => return None,
                    Err(failure) => {
                        tracing::warn!("cannot look for a file: {failure:?}");
                        unread.push(Unread {
                            name,
                            failure: Some(failure),
                        });
                    }
                }
            }
            Some(Place::Nowhere(unread))
        })
        .and_then(move |place| Task::done(ShowMessage::Found(path.clone(), place).into()))
    }

    pub(super) fn update_show(&mut self, message: ShowMessage) -> Task<Message> {
        let ShowMessage::Found(path, place) = message;
        self.home.showing = None;
        self.preferences_open = false;
        self.sheet = None;
        self.practice = None;
        let wanted = path_in_copy(&path);
        match place {
            Place::File {
                destination,
                versions,
            } => self.show_versions(destination, wanted, versions),
            Place::Folder {
                destination,
                snapshot,
            } => self.update(
                HomeMessage::See {
                    destination,
                    snapshot,
                    folder: wanted,
                }
                .into(),
            ),
            Place::Nowhere(unread) if !unread.is_empty() => {
                let why: Vec<_> = unread.iter().map(why_unread).collect();
                self.notice = Some(Notice {
                    todo: Some(why.join(" ")),
                    ..Notice::warning(&t_with("show_not_in_these", &[("name", &name(&path))]))
                });
                Task::none()
            }
            Place::Nowhere(_) => {
                let settings = self.settings();
                let why = settings.map(|settings| why_not(&path, settings, &self.around.scan));
                self.notice = Some(Notice {
                    todo: why,
                    ..Notice::warning(&t_with("show_nowhere", &[("name", &name(&path))]))
                });
                Task::none()
            }
        }
    }
}

/// The real address of a file, which may be gone.
fn plain(path: &Path) -> PathBuf {
    if let Some((folder, name)) = path.parent().zip(path.file_name())
        && let Ok(folder) = files::real_path(folder)
    {
        // A link is copied as a link: its own address, not what is behind it.
        return folder.join(name);
    }
    path.to_path_buf()
}

fn name(path: &Path) -> String {
    last_name(&path_in_copy(path)).to_string()
}

/// Why the copies of a destination say nothing, and what to do.
fn why_unread(unread: &Unread) -> String {
    let Some(failure) = &unread.failure else {
        return t_with("show_away", &[("disk", &unread.name)]);
    };
    let explained = explain_here(failure);
    let what = about(&unread.name, &lower_first(&explained.what));
    format!("{what} {}", explained.todo)
}

/// Why no copy has this file.
fn why_not(path: &Path, settings: &Settings, scan: &Scan) -> String {
    let around = || path.ancestors();
    let is_chosen = around().any(|one| settings.folders.iter().any(|folder| folder == one));
    if !is_chosen {
        return t("show_not_chosen").to_string();
    }
    let mut rules = settings.exclusions.iter();
    if let Some(rule) = rules.find(|rule| around().any(|one| rule.covers(one))) {
        return t_with("show_left_out", &[("rule", rule.as_str())]);
    }
    let mut caches = scan.caches.iter();
    let cache = caches.find(|cache| settings.skip_caches && path.starts_with(&cache.path));
    if let Some(cache) = cache.filter(|cache| !settings.kept_caches.contains(&cache.path)) {
        return t_with(
            "show_in_cache",
            &[("folder", &cache.path.display().to_string())],
        );
    }
    t("show_too_new").to_string()
}

impl From<ShowMessage> for Message {
    fn from(message: ShowMessage) -> Self {
        Self::Show(message)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::app::driver::with_globals;
    use crate::app::sample::of_the_design;
    use crate::engine::caches::SkippedCache;
    use crate::engine::exclusion::Exclusion;

    #[test]
    fn copies_nobody_read_are_not_called_empty() {
        with_globals(|| {
            let mut app = of_the_design();
            let mut said = |unread| {
                let place = Place::Nowhere(unread);
                let found = ShowMessage::Found("/home/ada/Documents/old".into(), place);
                drop(app.update_show(found));
                let notice = app.notice.take().unwrap();
                (notice.what, notice.todo.unwrap())
            };
            let unread = |name: &str, failure| Unread {
                name: name.into(),
                failure,
            };
            let (what, why) = said(vec![
                unread("Archive", None),
                unread("Safe", Some(Failure::WrongPassword)),
            ]);
            assert_eq!(what, "old is not in the copies that could be read");
            assert!(why.contains("Archive") && why.contains("Safe: "), "{why}");
            assert_eq!(said(Vec::new()).0, "No copy has old");
        });
    }

    #[test]
    fn the_reason_is_the_one_the_user_can_change() {
        with_globals(|| {
            let settings = Settings {
                folders: vec!["/home/ada/Docs".into()],
                exclusions: vec![Exclusion::parse("*.iso").unwrap()],
                ..Settings::default()
            };
            let scan = Scan {
                caches: vec![SkippedCache {
                    path: "/home/ada/Docs/target".into(),
                    files: 1,
                    bytes: 1,
                }],
                ..Scan::default()
            };
            let why = |path: &str| why_not(Path::new(path), &settings, &scan);
            assert_eq!(why("/home/ada/x"), t("show_not_chosen"));
            assert!(why("/home/ada/Docs/a.iso").contains("*.iso"));
            assert!(why("/home/ada/Docs/target/x").contains("Docs/target"));
            assert_eq!(why("/home/ada/Docs/new"), t("show_too_new"));
        });
    }
}
