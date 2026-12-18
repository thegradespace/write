//! The Idea Bank: thoughts the writer jots down, kept in one small file in the profile folder.
//! Nothing here is sent anywhere or written by the assistant.

use std::path::{Path, PathBuf};

/// The file's name inside the profile folder.
pub const FILE: &str = "ideas.json";

/// One jotted thought.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Idea {
    pub id: u64,
    pub text: String,
    /// Seconds since 1970, from the caller's clock.
    pub created: i64,
}

/// The writer's ideas, newest first.
#[derive(Debug, Clone, Default)]
pub struct Bank {
    path: PathBuf,
    ideas: Vec<Idea>,
}

impl Bank {
    /// Opens the bank in `folder`. A missing file is an empty bank; an unreadable one is an error,
    /// so a damaged file is never silently replaced by the next save.
    pub fn open(folder: &Path) -> Result<Self, String> {
        let path = folder.join(FILE);
        let ideas = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        Ok(Self { path, ideas })
    }

    pub fn list(&self) -> &[Idea] {
        &self.ideas
    }

    /// Adds `text` at the top and saves. Blank text is ignored.
    pub fn add(&mut self, text: &str, created: i64) -> Result<Option<u64>, String> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(None);
        }
        let id = self.ideas.iter().map(|i| i.id).max().unwrap_or(0) + 1;
        self.ideas.insert(0, Idea { id, text: text.to_owned(), created });
        self.save()?;
        Ok(Some(id))
    }

    /// Removes the idea with `id` and saves. Returns whether there was one.
    pub fn remove(&mut self, id: u64) -> Result<bool, String> {
        let before = self.ideas.len();
        self.ideas.retain(|i| i.id != id);
        if self.ideas.len() == before {
            return Ok(false);
        }
        self.save()?;
        Ok(true)
    }

    /// Writes beside the file and renames over it, so a crash leaves the old list or the new one.
    fn save(&self) -> Result<(), String> {
        let err = |e: std::io::Error| format!("{}: {e}", self.path.display());
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder).map_err(err)?;
        }
        let bytes = serde_json::to_vec_pretty(&self.ideas).map_err(|e| e.to_string())?;
        let temp = self.path.with_extension("json.tmp");
        std::fs::write(&temp, bytes).map_err(err)?;
        std::fs::rename(&temp, &self.path).map_err(err)
    }
}
