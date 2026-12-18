//! What a handwriting is: a name and, per character, the pen strokes the person drew.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The ruled lines of the writing pad, as fractions of its height from the top. The pad is a
/// square: a point's `x` and `y` are both in pad heights, `y` growing downwards.
pub mod pad {
    /// Where capitals and tall letters reach.
    pub const TOP: f32 = 0.22;
    /// Where small letters reach.
    pub const MIDDLE: f32 = 0.42;
    /// The line the writing sits on.
    pub const BASELINE: f32 = 0.71;
    /// Where tails (g, j, p, q, y) reach.
    pub const TAIL: f32 = 0.88;
}

/// A pen position on the pad.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

/// One pen-down to pen-up movement.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    pub points: Vec<Point>,
}

/// One character as the person wrote it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub strokes: Vec<Stroke>,
}

impl Sample {
    /// Whether nothing usable was drawn.
    pub fn is_blank(&self) -> bool {
        !self.strokes.iter().any(|s| s.points.iter().any(|p| p.x.is_finite() && p.y.is_finite()))
    }
}

/// A person's handwriting: the source every weight is built from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Handwriting {
    /// Stable identifier, used for file names. Letters, digits and hyphens only.
    pub id: String,
    /// The name shown in the font list, such as "John's Hand".
    pub name: String,
    /// The characters written so far.
    pub glyphs: BTreeMap<char, Sample>,
}

impl Handwriting {
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self { id: id.into(), name: name.into(), glyphs: BTreeMap::new() }
    }

    /// How many of the setup's characters have been written.
    pub fn written(&self) -> usize {
        charset().filter(|c| self.glyphs.get(c).is_some_and(|s| !s.is_blank())).count()
    }

    /// The first character of the setup not yet written, in setup order.
    pub fn next_missing(&self) -> Option<char> {
        charset().find(|c| !self.glyphs.get(c).is_some_and(|s| !s.is_blank()))
    }
}

/// The four weights built from one handwriting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Weight {
    Thin,
    Regular,
    Bold,
    Marker,
}

impl Weight {
    pub const ALL: [Weight; 4] = [Weight::Thin, Weight::Regular, Weight::Bold, Weight::Marker];

    /// The name shown to the person.
    pub fn label(self) -> &'static str {
        match self {
            Weight::Thin => "Thin",
            Weight::Regular => "Regular",
            Weight::Bold => "Bold",
            Weight::Marker => "Marker",
        }
    }

    /// The pen width in font units (1000 to the em).
    pub fn pen_width(self) -> f64 {
        match self {
            Weight::Thin => 34.0,
            Weight::Regular => 58.0,
            Weight::Bold => 96.0,
            Weight::Marker => 146.0,
        }
    }

    /// The weight class recorded in the font. Thin and Marker are families of their own (see
    /// [`crate::family_name`]) and each is the normal weight of its family: recorded as 100 or
    /// 900, some programs would thicken or thin them artificially to reach "normal".
    pub fn class(self) -> u16 {
        match self {
            Weight::Bold => 700,
            Weight::Thin | Weight::Regular | Weight::Marker => 400,
        }
    }
}

/// The steps of the setup, in the order they are asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CharGroup {
    Capitals,
    Lowercase,
    Numbers,
    Symbols,
}

impl CharGroup {
    pub const ALL: [CharGroup; 4] = [CharGroup::Capitals, CharGroup::Lowercase, CharGroup::Numbers, CharGroup::Symbols];

    pub fn label(self) -> &'static str {
        match self {
            CharGroup::Capitals => "Capitals",
            CharGroup::Lowercase => "Lowercase",
            CharGroup::Numbers => "Numbers",
            CharGroup::Symbols => "Symbols",
        }
    }

    /// The characters of this step, in the order they are asked.
    pub fn chars(self) -> Vec<char> {
        match self {
            CharGroup::Capitals => ('A'..='Z').collect(),
            CharGroup::Lowercase => ('a'..='z').collect(),
            CharGroup::Numbers => ('0'..='9').collect(),
            CharGroup::Symbols => ('!'..='~').filter(|c| !c.is_ascii_alphanumeric()).collect(),
        }
    }

    /// The step a character belongs to, if the setup asks for it.
    pub fn of(c: char) -> Option<CharGroup> {
        CharGroup::ALL.into_iter().find(|g| g.chars().contains(&c))
    }
}

/// Every character the setup asks for (94: the printable ASCII characters except the space), in
/// setup order.
pub fn charset() -> impl Iterator<Item = char> {
    CharGroup::ALL.into_iter().flat_map(CharGroup::chars)
}
