//! The handwritings a person keeps: at most [`MAX_HANDWRITINGS`], one JSON file each.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::model::Handwriting;

/// How many handwritings one person may keep.
pub const MAX_HANDWRITINGS: usize = 5;

#[derive(Debug)]
pub enum LibraryError {
    /// The person already has [`MAX_HANDWRITINGS`]; one must be removed first.
    Full,
    /// The identifier has characters other than ASCII letters, digits and hyphens, or is empty.
    BadId(String),
    Io(io::Error),
    /// A stored handwriting could not be read back.
    Corrupt(PathBuf, String),
}

impl std::fmt::Display for LibraryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LibraryError::Full => write!(f, "You can keep up to {MAX_HANDWRITINGS} handwritings. Remove one to add another."),
            LibraryError::BadId(id) => write!(f, "\"{id}\" is not a valid handwriting identifier"),
            LibraryError::Io(e) => write!(f, "{e}"),
            LibraryError::Corrupt(p, e) => write!(f, "{} could not be read: {e}", p.display()),
        }
    }
}

impl std::error::Error for LibraryError {}

impl From<io::Error> for LibraryError {
    fn from(e: io::Error) -> Self {
        LibraryError::Io(e)
    }
}

/// A folder of handwritings.
#[derive(Clone, Debug)]
pub struct Library {
    dir: PathBuf,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

impl Library {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    /// The stored identifiers, sorted. A missing folder is an empty library.
    pub fn ids(&self) -> Result<Vec<String>, LibraryError> {
        let entries = match fs::read_dir(&self.dir) {
            Ok(e) => e,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let mut ids = Vec::new();
        for entry in entries {
            let path = entry?.path();
            if path.extension().is_some_and(|e| e == "json")
                && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
                && valid_id(stem)
            {
                ids.push(stem.to_string());
            }
        }
        ids.sort();
        Ok(ids)
    }

    /// Every stored handwriting, sorted by identifier. One unreadable file fails the call, so a
    /// damaged handwriting is never silently dropped from the list.
    pub fn list(&self) -> Result<Vec<Handwriting>, LibraryError> {
        self.ids()?.iter().map(|id| self.load(id)).collect()
    }

    /// Every handwriting that can be read, and a line for each file that cannot, so one damaged
    /// file does not hide the others. A damaged file is left as it is.
    pub fn list_readable(&self) -> Result<(Vec<Handwriting>, Vec<String>), LibraryError> {
        let (mut good, mut damaged) = (Vec::new(), Vec::new());
        for id in self.ids()? {
            match self.load(&id) {
                Ok(hw) => good.push(hw),
                Err(LibraryError::Corrupt(path, why)) => damaged.push(format!("{}: {why}", path.display())),
                Err(e) => return Err(e),
            }
        }
        Ok((good, damaged))
    }

    pub fn load(&self, id: &str) -> Result<Handwriting, LibraryError> {
        if !valid_id(id) {
            return Err(LibraryError::BadId(id.to_string()));
        }
        let path = self.path(id);
        let text = fs::read_to_string(&path)?;
        serde_json::from_str(&text).map_err(|e| LibraryError::Corrupt(path, e.to_string()))
    }

    /// Saves a handwriting, replacing the stored one with the same identifier. A new identifier
    /// is refused once the library is full. The file is written beside its final place and
    /// renamed, so an interrupted save leaves the previous version intact.
    pub fn save(&self, hw: &Handwriting) -> Result<(), LibraryError> {
        if !valid_id(&hw.id) {
            return Err(LibraryError::BadId(hw.id.clone()));
        }
        let ids = self.ids()?;
        if !ids.contains(&hw.id) && ids.len() >= MAX_HANDWRITINGS {
            return Err(LibraryError::Full);
        }
        fs::create_dir_all(&self.dir)?;
        let text = serde_json::to_string(hw).map_err(|e| LibraryError::Io(io::Error::other(e)))?;
        let tmp = self.dir.join(format!("{}.json.part", hw.id));
        fs::write(&tmp, text)?;
        fs::rename(&tmp, self.path(&hw.id))?;
        Ok(())
    }

    /// Removes a handwriting. Removing one that is not there is not an error.
    pub fn remove(&self, id: &str) -> Result<(), LibraryError> {
        if !valid_id(id) {
            return Err(LibraryError::BadId(id.to_string()));
        }
        match fs::remove_file(self.path(id)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
}
