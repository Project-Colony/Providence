//! `providence show FILE`: the window opens on the versions of a file, or says why it
//! has none.

use super::home::HomeMessage;
use super::{App, Message, Notice, Page};
use crate::background;
use crate::engine::messages::Snapshot;
use crate::engine::repository::{NodeKind, parent, path_in_copy};
use crate::engine::restic::Cancel;
use crate::engine::settings::Settings;
use crate::engine::versions::Version;
use crate::engine::{Failure, caches::Scan, files};
use crate::i18n::{t, t_with};
use crate::wording::state::last_name;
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
    Nowhere,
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
        let here: Vec<_> = destinations
            .map(|one| one.destination.id.clone())
            .filter(|id| self.is_here(id))
            .filter_map(|id| Some((self.access(&id)?, self.home.listed(&id).to_vec(), id)))
            .filter(|(_, copies, _)| !copies.is_empty())
            .collect();
        if here.is_empty() {
            self.notice = Some(Notice {
                todo: Some(t("show_no_disk").to_string()),
                ..Notice::warning(&t_with("show_nowhere", &[("name", &name(&path))]))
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
                let found = opened.and_then(|(_reading, repository)| {
                    let copies: Vec<&Snapshot> = copies.iter().collect();
                    let versions = repository.versions(&wanted, &copies, &cancel)?;
                    let newest = copies.last().map(|one| one.id.clone());
                    if let (true, Some(snapshot)) = (versions.is_empty(), newest) {
                        let around = parent(&wanted).unwrap_or("/");
                        let nodes = repository.list(&snapshot, around, &cancel)?;
                        let is_it = |kind| {
                            nodes
                                .iter()
                                .any(|one| one.path == wanted && one.kind == kind)
                        };
                        if is_it(NodeKind::Folder) {
                            return Ok(Place::Folder {
                                destination: destination.clone(),
                                snapshot,
                            });
                        }
                        return Ok(Place::Nowhere);
                    }
                    Ok(Place::File {
                        destination: destination.clone(),
                        versions,
                    })
                });
                match found {
                    Ok(Place::Nowhere) => {}
                    Ok(place) => return Some(place),
                    Err(Failure::Stopped) => return None,
                    Err(failure) => tracing::warn!("cannot look for a file: {failure:?}"),
                }
            }
            Some(Place::Nowhere)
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
            Place::Nowhere => {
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
    use crate::engine::caches::SkippedCache;
    use crate::engine::exclusion::Exclusion;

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
