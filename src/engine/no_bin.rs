//! Stands in for the bin where Providence does not know how to use it: both
//! versions of a file are then kept.

use super::files::ExactPath;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Binned {
    pub file: ExactPath,
}

impl Binned {
    pub fn forget(&self) -> io::Result<()> {
        Ok(())
    }
}

pub fn send(_home: &Path, _file: &Path, _place: &Path) -> io::Result<Binned> {
    Err(io::ErrorKind::Unsupported.into())
}
