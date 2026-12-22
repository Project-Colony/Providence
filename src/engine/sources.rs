//! What a copy made now would take: the chosen folders that are there, and the
//! saves of the games found at this moment.

use super::files;
use super::repository::path_in_copy;
use super::settings::Settings;
use super::steam::{self, Steam};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// Its real address: restic would copy a symbolic link and nothing behind
    /// it.
    pub path: PathBuf,
    /// The name of the game whose saves these are.
    pub game: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sources {
    pub present: Vec<Source>,
    /// The chosen folders that are not there.
    pub missing: Vec<PathBuf>,
    /// The Steam libraries that are not there, when the saves are to be copied.
    pub missing_libraries: Vec<PathBuf>,
}

impl Sources {
    pub fn of(settings: &Settings) -> Self {
        let steam = if settings.game_saves {
            Steam::of_user()
        } else {
            Steam::default()
        };
        Self::with(settings, steam)
    }

    /// Saves inside a chosen folder are copied with it.
    fn with(settings: &Settings, steam: Steam) -> Self {
        let (there, missing): (Vec<_>, Vec<_>) =
            settings.folders.iter().partition(|folder| folder.is_dir());
        let mut present: Vec<Source> = there
            .into_iter()
            .map(|folder| Source {
                path: files::real_path(folder).unwrap_or_else(|_| folder.clone()),
                game: None,
            })
            .collect();
        for saves in steam.saves {
            if !present.iter().any(|one| saves.path.starts_with(&one.path)) {
                present.push(Source {
                    path: saves.path,
                    game: Some(saves.game),
                });
            }
        }
        Self {
            present,
            missing: missing.into_iter().cloned().collect(),
            missing_libraries: steam.missing,
        }
    }

    pub fn paths(&self) -> Vec<PathBuf> {
        self.present.iter().map(|one| one.path.clone()).collect()
    }
}

/// What a copy made now should hold, as paths inside it. All the saves together
/// are [`steam::ALL`]: a new game waits for the copy of the next day like any
/// other new file, and calls for no copy of its own.
pub fn expected(settings: &Settings) -> Vec<String> {
    let sources = Sources::of(settings);
    let games = sources.present.iter().any(|one| one.game.is_some());
    sources
        .present
        .iter()
        .filter(|one| one.game.is_none())
        .map(|one| path_in_copy(&one.path))
        .chain(games.then(|| steam::ALL.to_string()))
        .collect()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::engine::steam::tests::install;
    use std::fs;

    #[test]
    fn saves_inside_a_chosen_folder_are_not_taken_twice() {
        let folder = tempfile::tempdir().unwrap();
        let root = files::real_path(folder.path()).unwrap();
        let (home, games) = (root.join("home"), root.join("games"));
        fs::create_dir_all(home.join("Docs")).unwrap();
        install(&home, &games);
        let steam = || Steam::below(&home);
        let mut settings = Settings {
            folders: vec![home.join("Docs"), root.join("gone")],
            game_saves: true,
            ..Settings::default()
        };
        let sources = Sources::with(&settings, steam());
        let names: Vec<_> = sources
            .present
            .iter()
            .map(|one| one.game.as_deref())
            .collect();
        assert_eq!(
            names,
            [None, Some("Steam"), Some("3405691582"), Some("Half-Life")]
        );
        assert_eq!(sources.missing, [root.join("gone")]);
        assert_eq!(sources.missing_libraries.len(), 1);

        settings.folders.push(games);
        assert_eq!(Sources::with(&settings, steam()).present.len(), 3);
        settings.folders.push(home.join(".local"));
        assert_eq!(Sources::with(&settings, steam()).present.len(), 3);
    }
}
