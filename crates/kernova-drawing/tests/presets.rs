//! Every preset shape is there and draws something sensible.

use kernova_drawing::presets::{preset, preset_names};

#[test]
fn all_187_presets_are_defined() {
    assert_eq!(preset_names().count(), 187);
}

#[test]
fn every_preset_draws_at_any_size() {
    for name in preset_names() {
        let shape = preset(name).unwrap();
        for (w, h) in [
            (120.0, 80.0),
            (40.0, 200.0),
            (300.0, 20.0),
            (0.0, 50.0),
            (50.0, 0.0),
            (0.0, 0.0),
        ] {
            let drawn = shape.draw(w, h, []);
            assert!(!drawn.paths.is_empty(), "{name} at {w} by {h}");
            for site in &drawn.sites {
                assert!(site.x.is_finite() && site.y.is_finite(), "{name}");
            }
        }
    }
}

/// How far `(x, y)` is from the nearest line of what is drawn.
fn off_the_outline(drawn: &kernova_drawing::geometry::Drawn, (x, y): (f32, f32)) -> f32 {
    let mut nearest = f32::INFINITY;
    for path in &drawn.paths {
        for (mut points, closed) in path.path.flatten(0.05) {
            if closed {
                points.push(points[0]);
            }
            for pair in points.windows(2) {
                let ((ax, ay), (bx, by)) = (pair[0], pair[1]);
                let (dx, dy) = (bx - ax, by - ay);
                let length = dx * dx + dy * dy;
                let t = if length > 0.0 {
                    (((x - ax) * dx + (y - ay) * dy) / length).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                nearest = nearest.min((ax + t * dx - x).hypot(ay + t * dy - y));
            }
        }
    }
    nearest
}

#[test]
fn connections_are_on_the_shape() {
    let mut off_shape = Vec::new();
    for name in preset_names() {
        let drawn = preset(name).unwrap().draw(120.0, 80.0, []);
        for (i, site) in drawn.sites.iter().enumerate() {
            let off = off_the_outline(&drawn, (site.x, site.y));
            // A quarter of a pie has them on its box, and a cloud's callout
            // one on its first bubble's middle.
            if off > 0.6 && !matches!(name, "pieWedge" | "cloudCallout") {
                off_shape.push(format!("{name} {i}: {off:.1}"));
            }
        }
    }
    off_shape.sort();
    assert!(off_shape.is_empty(), "{off_shape:#?}");
}

#[test]
fn dragging_a_handle_to_where_it_is_changes_nothing() {
    for name in preset_names() {
        let shape = preset(name).unwrap();
        for (i, handle) in shape.handles(120.0, 80.0, []).into_iter().enumerate() {
            let adjusted = shape.drag_handle(120.0, 80.0, [], i, (handle.x, handle.y));
            let moved = shape.handles(
                120.0,
                80.0,
                adjusted.iter().map(|a| (a.name.as_str(), a.value)),
            )[i];
            let off = (moved.x - handle.x).hypot(moved.y - handle.y);
            assert!(off < 0.05, "{name}'s handle {i} moved {off}: {adjusted:?}");
        }
    }
}

#[test]
fn a_handle_follows_the_pointer() {
    // The corner of a rounded rectangle: 20 points of 80 is 25000.
    let shape = preset("roundRect").unwrap();
    let adjusted = shape.drag_handle(120.0, 80.0, [], 0, (20.0, 5.0));
    assert_eq!(adjusted[0].value, 25_000);
    // It stops at the range's end.
    let adjusted = shape.drag_handle(120.0, 80.0, [], 0, (90.0, 0.0));
    assert_eq!(adjusted[0].value, 50_000);
    // A callout's tail goes anywhere, both ways at once.
    let shape = preset("wedgeRectCallout").unwrap();
    let adjusted = shape.drag_handle(120.0, 80.0, [], 0, (180.0, -40.0));
    assert_eq!((adjusted[0].value, adjusted[1].value), (100_000, -100_000));
    // An arc's end turns with the pointer.
    let shape = preset("pie").unwrap();
    let adjusted = shape.drag_handle(100.0, 100.0, [], 1, (0.0, 50.0));
    assert!((adjusted[1].value - 10_800_000).abs() < 2_000);
}

#[test]
fn every_handle_moves_with_its_adjustments() {
    for name in preset_names() {
        let shape = preset(name).unwrap();
        let before = shape.handles(120.0, 80.0, []);
        for (i, handle) in before.iter().enumerate() {
            let moved = [(6.0, 5.0), (-6.0, -5.0), (6.0, -5.0), (-6.0, 5.0)].map(|(dx, dy)| {
                let near = shape.drag_handle(120.0, 80.0, [], i, (handle.x + dx, handle.y + dy));
                let near = near.iter().map(|a| (a.name.as_str(), a.value));
                let after = shape.handles(120.0, 80.0, near)[i];
                (after.x - handle.x).hypot(after.y - handle.y)
            });
            assert!(
                moved.into_iter().fold(0.0, f32::max) > 2.0,
                "{name}'s handle {i} is stuck: {moved:?}"
            );
        }
    }
}
