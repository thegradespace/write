//! Handwriting fonts: a person writes each character once on a ruled pad, and the pen strokes
//! become a font in four weights.
//!
//! The strokes are kept as centrelines ([`Handwriting`]), not as filled shapes, so a weight is a
//! pen width: Thin, Regular, Bold and Marker are the same strokes drawn with a wider or narrower
//! pen ([`build_font`]). Nothing is stretched or emboldened after the fact.
//!
//! A person may keep at most [`MAX_HANDWRITINGS`] handwritings ([`Library`]).

mod font;
mod model;
mod specimen;
mod store;

pub use font::{FontError, MAX_NAME_CHARS, build_font, family_name, file_name};
pub use model::{CharGroup, Handwriting, Point, Sample, Stroke, Weight, charset, pad};
pub use specimen::sample_handwriting;
pub use store::{Library, LibraryError, MAX_HANDWRITINGS};

#[cfg(test)]
mod tests;
