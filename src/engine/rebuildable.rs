//! The closed list of folders that a tool can make again, proposed to be left
//! out of the copies. Nothing is left out before the user says so.
//!
//! The same list as in Gigas, which offers to delete these folders. A folder of
//! a project proves what it is by the files around it, never by its name alone;
//! the others are known by their place in the home folder. The build folders of
//! Cargo are not here: they carry the tag of a cache.

use serde::{Deserialize, Serialize};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// What makes the folder again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    NodeModules,
    PythonEnvironment,
    /// A program that downloads its content once more.
    Download,
    /// A program that works it out once more: images in small, shaders, builds.
    Work,
}

/// The file that says that a folder is a Python environment.
const PYTHON: &str = "pyvenv.cfg";
/// Everything `venv`, `virtualenv` and `uv` put in one. `python -m venv .` puts
/// it beside the work itself, and a folder with anything else in it is no
/// environment.
const OF_PYTHON: [&str; 14] = [
    PYTHON,
    "bin",
    "lib",
    "lib64",
    "include",
    "share",
    "etc",
    "man",
    "Scripts",
    "Lib",
    "Include",
    ".gitignore",
    "CACHEDIR.TAG",
    ".lock",
];

/// The folders with one place each, for this user.
#[derive(Debug, Clone, Default)]
pub struct Known(Vec<(PathBuf, Tool)>);

impl Known {
    pub fn of_user() -> Self {
        dirs::home_dir().map_or_else(Self::default, |home| {
            let cache = dirs::cache_dir().unwrap_or_else(|| home.join(".cache"));
            Self::new(&home, &cache)
        })
    }

    pub fn new(home: &Path, cache: &Path) -> Self {
        use Tool::{Download, Work};
        let in_home = [
            (".npm/_cacache", Download),
            (".cargo/registry", Download),
            (".nv", Work),
        ];
        let in_cache = [
            ("uv", Download),
            ("paru/clone", Download),
            ("yay", Download),
            ("go-build", Work),
            ("ccache", Work),
            ("sccache", Work),
            ("Mozilla.sccache", Work),
            ("thumbnails", Work),
            ("mesa_shader_cache", Work),
            ("mesa_shader_cache_db", Work),
            ("nvidia", Work),
        ];
        let in_home = in_home.map(|(path, tool)| (home.join(path), tool));
        let in_cache = in_cache.map(|(path, tool)| (cache.join(path), tool));
        Self(in_home.into_iter().chain(in_cache).collect())
    }

    /// What makes `folder` again, if it is on the list. `names` are the names of
    /// what it holds.
    pub fn tool(&self, folder: &Path, names: &[&OsStr]) -> Option<Tool> {
        if let Some((_, tool)) = self.0.iter().find(|(known, _)| known == folder) {
            return Some(*tool);
        }
        let name = folder.file_name()?;
        if name == "node_modules" {
            return is_from_a_project(folder).then_some(Tool::NodeModules);
        }
        if name == "shadercache" {
            return is_steam_shaders(folder).then_some(Tool::Work);
        }
        let is_of_python = |name: &&OsStr| OF_PYTHON.iter().any(|one| name == one);
        (names.contains(&OsStr::new(PYTHON)) && names.iter().all(is_of_python))
            .then_some(Tool::PythonEnvironment)
    }
}

/// Made again from the lock file of the project, which must be there. A program
/// installed with its `node_modules`, such as an editor extension, has none.
fn is_from_a_project(folder: &Path) -> bool {
    const LOCK_FILES: [&str; 6] = [
        "package-lock.json",
        "npm-shrinkwrap.json",
        "yarn.lock",
        "pnpm-lock.yaml",
        "bun.lock",
        "bun.lockb",
    ];
    let has_one =
        |folder: &Path, names: &[&str]| names.iter().any(|name| folder.join(name).is_file());
    folder.parent().is_some_and(|project| {
        has_one(project, &["package.json", "pnpm-workspace.yaml"])
            // The packages of a workspace share the lock file of its top folder.
            && project.ancestors().any(|folder| has_one(folder, &LOCK_FILES))
    })
}

/// Every Steam library keeps its shaders next to its games.
fn is_steam_shaders(folder: &Path) -> bool {
    folder.parent().is_some_and(|library| {
        library.file_name().is_some_and(|name| name == "steamapps")
            && library.join("common").is_dir()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_name_alone_proves_nothing() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let known = Known::new(root, &root.join(".cache"));
        let write = |path: &str| {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "x").unwrap();
        };
        write("app/package.json");
        write("app/packages/one/package.json");
        write("app/packages/one/node_modules/a");
        write("app/node_modules/a");
        write("extension/package.json");
        write("extension/node_modules/a");
        write("photos/node_modules/a.jpg");
        let tool = |path: &str, names: &[&str]| {
            let names: Vec<_> = names.iter().map(OsStr::new).collect();
            known.tool(&root.join(path), &names)
        };
        assert_eq!(tool("app/node_modules", &["a"]), None, "no lock file yet");
        write("app/yarn.lock");
        for path in ["app/node_modules", "app/packages/one/node_modules"] {
            assert_eq!(tool(path, &["a"]), Some(Tool::NodeModules), "{path}");
        }
        for path in ["extension/node_modules", "photos/node_modules", "app"] {
            assert_eq!(tool(path, &["a"]), None, "{path}");
        }
        assert_eq!(
            tool("lab/env", &["bin", PYTHON]),
            Some(Tool::PythonEnvironment)
        );
        assert_eq!(tool("lab/venv", &["bin"]), None);
        // `python -m venv .` in the folder of a project.
        for mine in ["analysis.py", "data", ".git", "src"] {
            assert_eq!(tool("thesis", &["bin", "lib", PYTHON, mine]), None);
        }
        assert_eq!(tool(".cache/uv", &[]), Some(Tool::Download));
        assert_eq!(tool("backup/.cache/uv", &[]), None);
        assert_eq!(tool("steamapps/shadercache", &[]), None);
        write("steamapps/common/game");
        assert_eq!(tool("steamapps/shadercache", &[]), Some(Tool::Work));
    }
}
