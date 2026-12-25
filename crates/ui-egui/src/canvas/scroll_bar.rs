//! The scroll bars beside the page, drawn slim: a thin line at rest, wider on a track while the pointer is on the bar,
//! and in the accent while it is dragged.
//!
//! The page view shows the framework's own bars and works them: where they lie, presses, paging, the page tip. Only
//! their painted shapes change here, so what is drawn is always where a press takes it.

use craft::ui::runtime::env::Env;
use craft::ui::style::rgba_color;
use egui::{Color32, CornerRadius, Rect, Shape, Ui, vec2};

/// The line's thickness at rest and under the pointer, in points.
const THIN: f32 = 6.0;
const WIDE: f32 = 10.0;
/// The room kept at each end of the line.
const END: f32 = 3.0;
/// The edge kept around the line where a page runs under it, so it shows on white paper in the dark theme.
const EDGE: f32 = 2.0;
/// How long the line takes to widen, in seconds.
const GROW: f32 = 0.12;

/// Which way a bar runs.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Down,
    Across,
}

/// The line inside `full`, the framework's thumb: `thick` wide in the middle of the bar, rounded at its ends.
fn line(full: Rect, way: Way, thick: f32) -> Rect {
    let size = match way {
        Way::Down => vec2(thick, (full.height() - 2.0 * END).max(thick)),
        Way::Across => vec2((full.width() - 2.0 * END).max(thick), thick),
    };
    Rect::from_center_size(full.center(), size)
}

/// Redraws the bars the page view painted in `view` this pass, over the `pages` shown. When none are found (full
/// screen has none) nothing changes.
pub(super) fn slim(ui: &Ui, view: Rect, pages: &[Rect], animate: bool) {
    let env = Env::of(ui);
    let t = &env.tokens;
    let (thickness, margin) = (t.size.icon.md, t.space.gap.tight);
    let c = &t.color;
    let (resting, near, held) = (rgba_color(c.text.faint), rgba_color(c.text.muted), rgba_color(c.accent.solid));
    let (track_near, thumb_held, edge) = (rgba_color(c.state.hover), rgba_color(c.text.muted), rgba_color(c.surface.chrome));
    let close = |a: f32, b: f32| (a - b).abs() < 0.6;
    let way_of = |r: Rect| {
        if close(r.width(), thickness) && close(r.right(), view.right() - margin) && r.top() > view.top() - 1.0 {
            Some(Way::Down)
        } else if close(r.height(), thickness) && close(r.bottom(), view.bottom() - margin) && r.left() > view.left() - 1.0 {
            Some(Way::Across)
        } else {
            None
        }
    };
    let layer = ui.layer_id();
    let ctx = ui.ctx().clone();
    // The framework paints its bars as one shape: each bar's track, then its thumb.
    let bars_of = |shape: &Shape| {
        let Shape::Vec(parts) = shape else { return false };
        !parts.is_empty()
            && parts.len().is_multiple_of(2)
            && parts.iter().all(|part| matches!(part, Shape::Rect(_)))
            && parts.iter().step_by(2).all(|part| matches!(part, Shape::Rect(track) if way_of(track.rect).is_some()))
    };
    let mut found: Vec<(usize, Shape)> = Vec::new();
    ctx.graphics(|g| {
        if let Some(list) = g.get(layer) {
            found.extend(list.all_entries().enumerate().filter(|(_, entry)| bars_of(&entry.shape)).map(|(at, entry)| (at, entry.shape.clone())));
        }
    });
    for (at, mut shape) in found {
        let Shape::Vec(parts) = &mut shape else { continue };
        for bar in parts.chunks_exact_mut(2) {
            let [Shape::Rect(track), Shape::Rect(thumb)] = bar else { continue };
            let Some(way) = way_of(track.rect) else { continue };
            let over = track.fill == track_near;
            let dragged = over && thumb.fill == thumb_held;
            let id = ui.scope_id().with(("gs-page-scroll-bar", way == Way::Down));
            let grown = ctx.animate_bool_with_time(id, over, if animate { GROW } else { 0.0 });
            let rect = line(thumb.rect, way, THIN + (WIDE - THIN) * grown);
            // At rest the track is gone, or over a page only an edge around the line; under the pointer it is whole.
            let on_page = pages.iter().any(|page| page.intersects(rect));
            let (small, quiet) = if on_page { (rect.expand(EDGE), edge) } else { (track.rect, Color32::TRANSPARENT) };
            track.rect = small.lerp_towards(&track.rect, grown);
            track.fill = quiet.lerp_to_gamma(track_near, grown);
            track.corner_radius = round(track.rect);
            thumb.fill = if dragged { held } else { resting.lerp_to_gamma(near, grown) };
            thumb.corner_radius = round(rect);
            thumb.rect = rect;
        }
        ctx.graphics_mut(|g| g.entry(layer).mutate_shape(egui::layers::ShapeIdx(at), |entry| entry.shape = shape));
    }
}

/// Corners that make `rect`'s short ends half circles.
fn round(rect: Rect) -> CornerRadius {
    CornerRadius::same((rect.width().min(rect.height()) / 2.0).round() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_is_thin_in_the_middle_of_the_bar_and_never_shorter_than_it_is_thick() {
        let full = Rect::from_min_size(egui::pos2(100.0, 20.0), vec2(16.0, 80.0));
        let thin = line(full, Way::Down, THIN);
        assert_eq!((thin.width(), thin.height(), thin.center()), (6.0, 74.0, full.center()));
        let short = Rect::from_min_size(egui::pos2(0.0, 0.0), vec2(8.0, 16.0));
        assert_eq!(line(short, Way::Across, WIDE).width(), 10.0);
    }
}
