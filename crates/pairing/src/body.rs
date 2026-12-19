//! A character sent by the tablet: `{"ch": "A", "strokes": [[[x, y], [x, y, pressure], …], …]}`,
//! checked number by number before anything is handed on.

use std::collections::HashSet;

use serde::Deserialize;

use crate::PenPoint;

/// The largest body accepted for one character.
pub const MAX_BODY_BYTES: usize = 256 * 1024;
/// The most strokes in one character.
pub const MAX_STROKES: usize = 64;
/// The most pen positions in one stroke.
pub const MAX_POINTS_PER_STROKE: usize = 2_000;
/// The most pen positions in one character.
pub const MAX_TOTAL_POINTS: usize = 8_000;
/// How far outside the pad a pen position may lie (the Mac's pad allows the same margin).
const MARGIN: f64 = 0.02;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wire {
    ch: String,
    strokes: Vec<Vec<Vec<f64>>>,
}

/// Why a body was refused. The words go back to the tablet as they are.
pub(crate) type Refusal = &'static str;

/// The character and its strokes, if every part of `bytes` is acceptable and the character is one
/// of `allowed`.
pub(crate) fn parse(bytes: &[u8], allowed: &HashSet<char>) -> Result<(char, Vec<Vec<PenPoint>>), Refusal> {
    if bytes.len() > MAX_BODY_BYTES {
        return Err("too large");
    }
    let wire: Wire = serde_json::from_slice(bytes).map_err(|_| "not a character")?;
    let mut chars = wire.ch.chars();
    let (Some(ch), None) = (chars.next(), chars.next()) else { return Err("not one character") };
    if !allowed.contains(&ch) {
        return Err("not a character of the setup");
    }
    if wire.strokes.is_empty() || wire.strokes.len() > MAX_STROKES {
        return Err("wrong number of strokes");
    }
    let total: usize = wire.strokes.iter().map(Vec::len).sum();
    if total > MAX_TOTAL_POINTS {
        return Err("too many points");
    }
    let strokes = wire.strokes.iter().map(|s| stroke(s)).collect::<Result<Vec<_>, _>>()?;
    Ok((ch, strokes))
}

fn stroke(points: &[Vec<f64>]) -> Result<Vec<PenPoint>, Refusal> {
    if points.is_empty() || points.len() > MAX_POINTS_PER_STROKE {
        return Err("too many points");
    }
    points.iter().map(|p| point(p)).collect()
}

fn on_pad(v: f64) -> bool {
    v.is_finite() && (-MARGIN..=1.0 + MARGIN).contains(&v)
}

fn point(p: &[f64]) -> Result<PenPoint, Refusal> {
    let (x, y, pressure) = match *p {
        [x, y] => (x, y, None),
        [x, y, pressure] => (x, y, Some(pressure)),
        _ => return Err("a point is two or three numbers"),
    };
    if !on_pad(x) || !on_pad(y) {
        return Err("a point is off the pad");
    }
    if pressure.is_some_and(|p| !p.is_finite() || !(0.0..=1.0).contains(&p)) {
        return Err("a pressure is out of range");
    }
    Ok(PenPoint { x: x as f32, y: y as f32, pressure: pressure.map(|p| p as f32) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn letters() -> HashSet<char> {
        ('A'..='Z').chain('a'..='z').chain(['!', '"', '\\']).collect()
    }

    #[test]
    fn a_well_formed_character_is_taken() {
        let (ch, strokes) = parse(br#"{"ch":"A","strokes":[[[0.5,0.22],[0.3,0.71,0.4]],[[0.4,0.5]]]}"#, &letters()).unwrap();
        assert_eq!(ch, 'A');
        assert_eq!(strokes.len(), 2);
        assert_eq!(strokes[0][1], PenPoint { x: 0.3, y: 0.71, pressure: Some(0.4) });
        assert_eq!(strokes[1][0].pressure, None);
        assert!(parse(br#"{"ch":"\"","strokes":[[[0.5,0.3]]]}"#, &letters()).is_ok(), "an escaped quote is a character too");
    }

    #[test]
    fn anything_else_is_refused() {
        let refused = |body: &str| parse(body.as_bytes(), &letters()).is_err();
        assert!(refused(r#"{"ch":"é","strokes":[[[0.5,0.5]]]}"#), "not in the setup");
        assert!(refused(r#"{"ch":"AB","strokes":[[[0.5,0.5]]]}"#), "two characters");
        assert!(refused(r#"{"ch":"","strokes":[[[0.5,0.5]]]}"#), "no character");
        assert!(refused(r#"{"ch":"A","strokes":[]}"#), "nothing drawn");
        assert!(refused(r#"{"ch":"A","strokes":[[]]}"#), "an empty stroke");
        assert!(refused(r#"{"ch":"A","strokes":[[[NaN,0.5]]]}"#), "NaN is not JSON");
        assert!(refused(r#"{"ch":"A","strokes":[[[1e300,0.5]]]}"#), "far off the pad");
        assert!(refused(r#"{"ch":"A","strokes":[[[1e999,0.5]]]}"#), "infinite");
        assert!(refused(r#"{"ch":"A","strokes":[[[0.5,-0.5]]]}"#), "above the pad");
        assert!(refused(r#"{"ch":"A","strokes":[[[0.5,0.5,2]]]}"#), "pressure over 1");
        assert!(refused(r#"{"ch":"A","strokes":[[[0.5]]]}"#), "one number");
        assert!(refused(r#"{"ch":"A","strokes":[[[0.5,0.5,0.5,0.5]]]}"#), "four numbers");
        assert!(refused(r#"{"ch":"A","strokes":[[[0.5,0.5]]],"extra":1}"#), "unknown fields");
        assert!(refused(r#"{"ch":"A","strokes":[[["0.5",0.5]]]}"#), "a string for a number");
        assert!(refused("not json"));
        let long = format!(r#"{{"ch":"A","strokes":[[{}]]}}"#, vec!["[0.5,0.5]"; MAX_POINTS_PER_STROKE + 1].join(","));
        assert!(refused(&long), "too many points in a stroke");
        let many = format!(r#"{{"ch":"A","strokes":[{}]}}"#, vec!["[[0.5,0.5]]"; MAX_STROKES + 1].join(","));
        assert!(refused(&many), "too many strokes");
        let stroke = format!("[{}]", vec!["[0.5,0.5]"; MAX_POINTS_PER_STROKE].join(","));
        let heavy = format!(r#"{{"ch":"A","strokes":[{}]}}"#, [stroke.as_str(); MAX_TOTAL_POINTS / MAX_POINTS_PER_STROKE + 1].join(","));
        assert!(refused(&heavy), "too many points in all");
        assert!(parse(&vec![b' '; MAX_BODY_BYTES + 1], &letters()).is_err(), "too large");
    }
}
