//! The Coach's memory: which kinds of problem its notes named, read by read, and which notes the
//! writer kept. It is one small file in the profile folder on this computer. It holds no writing,
//! no quotes and no notes, only kinds, days and whether each note was kept, and only counts of
//! those are ever sent, so the coach can say whether a problem keeps coming back.

use std::path::{Path, PathBuf};

/// The file's name inside the profile folder.
pub const FILE: &str = "coach-memory.json";

/// The most reads kept. Older ones drop off the front.
pub const MAX_READS: usize = 200;

/// Days counted as "recent" in a trend, and the same length again before that.
pub const WINDOW_DAYS: i64 = 30;

/// The kind of problem a Coach note names. A fixed list, so the counts mean the same thing from
/// one read to the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Area {
    Purpose,
    Structure,
    Evidence,
    Clarity,
    LongSentences,
    WordChoice,
    Audience,
    Grammar,
    #[serde(other)]
    Other,
}

impl Area {
    pub const ALL: [Self; 9] = [
        Self::Purpose,
        Self::Structure,
        Self::Evidence,
        Self::Clarity,
        Self::LongSentences,
        Self::WordChoice,
        Self::Audience,
        Self::Grammar,
        Self::Other,
    ];

    /// The word used in the prompt and the file.
    pub fn id(self) -> &'static str {
        match self {
            Self::Purpose => "purpose",
            Self::Structure => "structure",
            Self::Evidence => "evidence",
            Self::Clarity => "clarity",
            Self::LongSentences => "long-sentences",
            Self::WordChoice => "word-choice",
            Self::Audience => "audience",
            Self::Grammar => "grammar",
            Self::Other => "other",
        }
    }

    /// The kind named in a reply. Anything not on the list is Other.
    pub fn parse(kind: &str) -> Self {
        let kind = kind.trim().to_lowercase().replace([' ', '_'], "-");
        Self::ALL.into_iter().find(|a| a.id() == kind).unwrap_or(Self::Other)
    }

    /// What the writer sees.
    pub fn label(self) -> &'static str {
        match self {
            Self::Purpose => "What the piece is for",
            Self::Structure => "Structure",
            Self::Evidence => "Evidence",
            Self::Clarity => "Clarity",
            Self::LongSentences => "Long sentences",
            Self::WordChoice => "Word choice",
            Self::Audience => "The reader",
            Self::Grammar => "Grammar and spelling",
            Self::Other => "Other",
        }
    }

    /// Something the writer can try before the next read. Advice about their own process, never
    /// wording for them to use.
    pub fn tip(self) -> &'static str {
        match self {
            Self::Purpose => "Before you revise, write one line for yourself: what should the reader know or do at the end?",
            Self::Structure => "List each paragraph's point in a few words. If the list reads out of order, move the paragraphs, not the sentences.",
            Self::Evidence => "Under each claim, ask what a doubtful reader would want to see. Add the example, figure or source.",
            Self::Clarity => "Read each paragraph aloud. Wherever you stumble or have to re-read, the reader will too.",
            Self::LongSentences => "Find sentences with more than one \"and\" or \"which\". Check each still holds one idea.",
            Self::WordChoice => "Circle words you would not say out loud to the reader. Ask whether a plainer word is the honest one.",
            Self::Audience => "Picture one real reader. Note what they already know and cut what they don't need.",
            Self::Grammar => "Read the last draft backwards, sentence by sentence, so you see each one on its own.",
            Self::Other => "Keep the notes you accept on the page and tick them off as you revise.",
        }
    }
}

/// One Feedback read: the day it came, the kind of each note, and whether the writer kept it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Read {
    pub id: u64,
    /// Days since 1970, from the caller's clock.
    pub day: i64,
    pub areas: Vec<Area>,
    pub kept: Vec<bool>,
}

/// How often a kind came up lately and in the window before.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trend {
    pub area: Area,
    /// Notes of this kind in the last [`WINDOW_DAYS`].
    pub recent: u32,
    /// Notes of this kind in the [`WINDOW_DAYS`] before that.
    pub before: u32,
}

impl Trend {
    /// Fewer than before, after at least two earlier notes: worth telling the writer.
    pub fn easing(&self) -> bool {
        self.before >= 2 && self.recent < self.before
    }
}

/// The writer's reads, oldest first. Without a folder it lives in memory only (tests, the browser).
#[derive(Debug, Clone, Default)]
pub struct Memory {
    path: Option<PathBuf>,
    reads: Vec<Read>,
}

impl Memory {
    /// Opens the memory in `folder`. A missing file is an empty memory; an unreadable one is an
    /// error, so a damaged file is never silently replaced by the next save.
    pub fn open(folder: &Path) -> Result<Self, String> {
        let path = folder.join(FILE);
        let reads = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        Ok(Self { path: Some(path), reads })
    }

    pub fn reads(&self) -> &[Read] {
        &self.reads
    }

    /// Adds a read with these kinds on `day` and saves. Returns its id.
    pub fn record(&mut self, day: i64, areas: &[Area]) -> Result<u64, String> {
        let id = self.reads.iter().map(|r| r.id).max().unwrap_or(0) + 1;
        self.reads.push(Read { id, day, areas: areas.to_vec(), kept: vec![false; areas.len()] });
        if self.reads.len() > MAX_READS {
            let extra = self.reads.len() - MAX_READS;
            self.reads.drain(..extra);
        }
        self.save()?;
        Ok(id)
    }

    /// Marks note `at` of read `id` as kept and saves. A read that has dropped off is ignored.
    pub fn keep(&mut self, id: u64, at: usize) -> Result<(), String> {
        let Some(slot) = self.reads.iter_mut().find(|r| r.id == id).and_then(|r| r.kept.get_mut(at)) else { return Ok(()) };
        if *slot {
            return Ok(());
        }
        *slot = true;
        self.save()
    }

    /// Notes kept and notes given, over every read remembered.
    pub fn kept(&self) -> (usize, usize) {
        let given = self.reads.iter().map(|r| r.areas.len()).sum();
        let kept = self.reads.iter().flat_map(|r| &r.kept).filter(|k| **k).count();
        (kept, given)
    }

    /// Each kind that came up in the last two windows, most frequent lately first.
    pub fn trends(&self, today: i64) -> Vec<Trend> {
        let mut out: Vec<Trend> = Vec::new();
        for read in &self.reads {
            let age = today - read.day;
            if !(0..WINDOW_DAYS * 2).contains(&age) {
                continue;
            }
            for area in &read.areas {
                let at = match out.iter().position(|t| t.area == *area) {
                    Some(at) => at,
                    None => {
                        out.push(Trend { area: *area, recent: 0, before: 0 });
                        out.len() - 1
                    }
                };
                if age < WINDOW_DAYS {
                    out[at].recent += 1;
                } else {
                    out[at].before += 1;
                }
            }
        }
        out.sort_by(|a, b| b.recent.cmp(&a.recent).then(b.before.cmp(&a.before)).then(a.area.cmp(&b.area)));
        out
    }

    /// Forgets every read and removes the file.
    pub fn forget(&mut self) -> Result<(), String> {
        self.reads.clear();
        let Some(path) = &self.path else { return Ok(()) };
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }

    /// Writes beside the file and renames over it, so a crash leaves the old memory or the new one.
    fn save(&self) -> Result<(), String> {
        let Some(path) = &self.path else { return Ok(()) };
        let err = |e: std::io::Error| format!("{}: {e}", path.display());
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).map_err(err)?;
        }
        let bytes = serde_json::to_vec_pretty(&self.reads).map_err(|e| e.to_string())?;
        let temp = path.with_extension("json.tmp");
        std::fs::write(&temp, bytes).map_err(err)?;
        std::fs::rename(&temp, path).map_err(err)
    }
}

/// Days since 1970 for `seconds` since 1970.
pub fn day_of(seconds: i64) -> i64 {
    seconds.div_euclid(86_400)
}
