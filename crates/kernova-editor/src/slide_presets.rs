//! More of DrawingML's preset geometries, for 插入's 形状: the rectangles
//! with cut and rounded corners, the basic shapes, the block arrows, the
//! equation shapes, the flowchart shapes, the stars and the callouts, each
//! drawn from its default adjustments as PowerPoint draws it, near enough
//! to tell them apart at any size. [`crate::slide_draw`] keeps the shapes
//! it drew before; any preset neither knows is a rectangle.

use crate::slide_draw::{PresetOutline, ShapePath, ShapePathBuilder, adjustment};
use kernova_slides::Geometry;
use std::f32::consts::PI;

type P = (f32, f32);

/// The preset's outline in a box `w` by `h`, or `None` for one this module
/// does not draw.
pub(crate) fn outline(geometry: &Geometry, w: f32, h: f32) -> Option<PresetOutline> {
    let ss = w.min(h);
    let adj = |name: &str, default: i32| adjustment(geometry, name, default);
    let (hc, vc) = (w / 2.0, h / 2.0);
    let whole = (0.0, 0.0, w, h);
    let closed = |path: Option<ShapePath>| PresetOutline {
        path,
        open: false,
        ends: None,
        text_rect: whole,
    };
    let inside = |path: Option<ShapePath>, text_rect: (f32, f32, f32, f32)| PresetOutline {
        path,
        open: false,
        ends: None,
        text_rect,
    };
    let shape = match geometry.preset.as_str() {
        // ----- Rectangles -------------------------------------------------
        "snip1Rect" => {
            let a = adj("adj", 16_667).clamp(0.0, 0.5) * ss;
            closed(polygon(&[
                (0.0, 0.0),
                (w - a, 0.0),
                (w, a),
                (w, h),
                (0.0, h),
            ]))
        }
        "snip2SameRect" => {
            let a = adj("adj1", 16_667).clamp(0.0, 0.5) * ss;
            let b = adj("adj2", 0).clamp(0.0, 0.5) * ss;
            closed(polygon(&[
                (a, 0.0),
                (w - a, 0.0),
                (w, a),
                (w, h - b),
                (w - b, h),
                (b, h),
                (0.0, h - b),
                (0.0, a),
            ]))
        }
        "round1Rect" => {
            let r = adj("adj", 16_667).clamp(0.0, 0.5) * ss;
            let mut pen = Pen::at(0.0, 0.0);
            pen.line(w - r, 0.0);
            pen.arc(w - r, r, r, r, -90.0, 90.0);
            pen.line(w, h);
            pen.line(0.0, h);
            closed(pen.close())
        }
        "round2SameRect" => {
            let r1 = adj("adj1", 16_667).clamp(0.0, 0.5) * ss;
            let r2 = adj("adj2", 0).clamp(0.0, 0.5) * ss;
            let mut pen = Pen::at(r1, 0.0);
            pen.line(w - r1, 0.0);
            pen.arc(w - r1, r1, r1, r1, -90.0, 90.0);
            pen.line(w, h - r2);
            pen.arc(w - r2, h - r2, r2, r2, 0.0, 90.0);
            pen.line(r2, h);
            pen.arc(r2, h - r2, r2, r2, 90.0, 90.0);
            pen.line(0.0, r1);
            pen.arc(r1, r1, r1, r1, 180.0, 90.0);
            closed(pen.close())
        }
        "foldedCorner" => {
            let a = adj("adj", 16_667).clamp(0.0, 0.5) * ss;
            closed(polygons(&[
                vec![(0.0, 0.0), (w, 0.0), (w, h - a), (w - a, h), (0.0, h)],
                vec![(w, h - a), (w - a, h), (w - a * 0.8, h - a * 0.8)],
            ]))
        }
        "frame" => {
            let a = adj("adj1", 12_500).clamp(0.0, 0.5) * ss;
            closed(polygons(&[
                vec![(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)],
                vec![(a, a), (a, h - a), (w - a, h - a), (w - a, a)],
            ]))
        }
        "corner" => {
            let dy = adj("adj1", 50_000).clamp(0.0, 1.0) * ss;
            let dx = adj("adj2", 50_000).clamp(0.0, 1.0) * ss;
            closed(polygon(&[
                (0.0, 0.0),
                (dx, 0.0),
                (dx, h - dy),
                (w, h - dy),
                (w, h),
                (0.0, h),
            ]))
        }

        // ----- Basic shapes -------------------------------------------------
        "parallelogram" => {
            let x = adj("adj", 25_000).clamp(0.0, 1.0) * ss;
            inside(
                polygon(&[(x, 0.0), (w, 0.0), (w - x, h), (0.0, h)]),
                (x / 2.0, 0.0, w - x, h),
            )
        }
        "trapezoid" => {
            let x = adj("adj", 25_000).clamp(0.0, 0.5) * ss;
            inside(
                polygon(&[(0.0, h), (x, 0.0), (w - x, 0.0), (w, h)]),
                (x * 0.66, h / 3.0, w - x * 1.33, h * 2.0 / 3.0),
            )
        }
        "pentagon" => closed(polygon(&fit(&regular(5, 1.0, 1.0), w, h))),
        "hexagon" => {
            let x = adj("adj", 25_000).clamp(0.0, 0.5) * ss;
            closed(polygon(&[
                (x, 0.0),
                (w - x, 0.0),
                (w, vc),
                (w - x, h),
                (x, h),
                (0.0, vc),
            ]))
        }
        "heptagon" => closed(polygon(&fit(&regular(7, 1.0, 1.0), w, h))),
        "octagon" => {
            let a = adj("adj", 29_289).clamp(0.0, 0.5) * ss;
            closed(polygon(&[
                (a, 0.0),
                (w - a, 0.0),
                (w, a),
                (w, h - a),
                (w - a, h),
                (a, h),
                (0.0, h - a),
                (0.0, a),
            ]))
        }
        "decagon" => closed(polygon(&fit(&regular(10, 1.0, 1.0), w, h))),
        "dodecagon" => closed(polygon(&fit(&regular(12, 1.0, 1.0), w, h))),
        "plus" => {
            let a = adj("adj", 25_000).clamp(0.0, 0.5) * ss;
            closed(polygon(&[
                (a, 0.0),
                (w - a, 0.0),
                (w - a, a),
                (w, a),
                (w, h - a),
                (w - a, h - a),
                (w - a, h),
                (a, h),
                (a, h - a),
                (0.0, h - a),
                (0.0, a),
                (a, a),
            ]))
        }
        "donut" => {
            let t = adj("adj", 25_000).clamp(0.0, 0.5) * ss;
            let mut pen = Pen::at(w, vc);
            pen.arc(hc, vc, hc, vc, 0.0, 360.0);
            pen.end();
            pen.start(w - t, vc);
            pen.arc(hc, vc, hc - t, vc - t, 0.0, -360.0);
            closed(pen.close())
        }
        "can" => {
            let ry = adj("adj", 25_000).clamp(0.0, 1.0) * ss / 2.0;
            let mut pen = Pen::at(0.0, ry);
            pen.line(0.0, h - ry);
            pen.arc(hc, h - ry, hc, ry, 180.0, -180.0);
            pen.line(w, ry);
            pen.arc(hc, ry, hc, ry, 0.0, -180.0);
            pen.end();
            pen.start(w, ry);
            pen.arc(hc, ry, hc, ry, 0.0, 180.0);
            inside(pen.close(), (0.0, ry * 2.0, w, h - ry * 3.0))
        }
        "cube" => {
            let d = adj("adj", 25_000).clamp(0.0, 1.0) * ss;
            inside(
                polygons(&[
                    vec![(0.0, d), (w - d, d), (w - d, h), (0.0, h)],
                    vec![(0.0, d), (d, 0.0), (w, 0.0), (w - d, d)],
                    vec![(w - d, d), (w, 0.0), (w, h - d), (w - d, h)],
                ]),
                (0.0, d, w - d, h - d),
            )
        }
        "heart" => {
            // DrawingML's own curves.
            let (x1, x2) = (hc - w * 49.0 / 48.0, hc - w * 10.0 / 48.0);
            let (x3, x4) = (hc + w * 10.0 / 48.0, hc + w * 49.0 / 48.0);
            let y1 = -h / 3.0;
            let mut pen = Pen::at(hc, h / 4.0);
            pen.curve((x3, y1), (x4, h / 4.0), (hc, h));
            pen.curve((x1, h / 4.0), (x2, y1), (hc, h / 4.0));
            inside(pen.close(), (w / 6.0, h / 4.0, w * 2.0 / 3.0, h / 2.0))
        }
        "lightningBolt" => {
            let points: Vec<P> = [
                (8458.0, 0.0),
                (12860.0, 6080.0),
                (11143.0, 6797.0),
                (16722.0, 11080.0),
                (15376.0, 11726.0),
                (21600.0, 21600.0),
                (10012.0, 14522.0),
                (11876.0, 13737.0),
                (5444.0, 9466.0),
                (7195.0, 8693.0),
                (0.0, 3952.0),
            ]
            .iter()
            .map(|(x, y)| (x / 21600.0 * w, y / 21600.0 * h))
            .collect();
            closed(polygon(&points))
        }
        "moon" => {
            let g = adj("adj", 50_000).clamp(0.0, 0.875) * ss;
            let mut pen = Pen::at(w, 0.0);
            pen.arc(w, vc, w, vc, -90.0, -180.0);
            pen.arc(w, vc, w - g, vc, 90.0, 180.0);
            inside(pen.close(), (g / 2.0, h / 4.0, (w - g) / 2.0, h / 2.0))
        }
        "teardrop" => {
            let a = adj("adj", 100_000).clamp(0.0, 2.0);
            let corner = (hc + hc * a.min(1.0), vc - vc * a.min(1.0));
            let mut pen = Pen::at(0.0, vc);
            pen.arc(hc, vc, hc, vc, 180.0, 90.0);
            pen.line(corner.0, corner.1);
            pen.line(w, vc);
            pen.arc(hc, vc, hc, vc, 0.0, 180.0);
            inside(pen.close(), ellipse_text(w, h))
        }
        "cloud" => inside(cloud(w, h), ellipse_text(w, h)),

        // ----- Block arrows ---------------------------------------------------
        "rightArrow" => closed(polygon(&right_arrow(geometry, w, h))),
        "leftArrow" => closed(polygon(
            &right_arrow(geometry, w, h)
                .into_iter()
                .map(|(x, y)| (w - x, y))
                .collect::<Vec<_>>(),
        )),
        "downArrow" => closed(polygon(
            &right_arrow(geometry, h, w)
                .into_iter()
                .map(|(x, y)| (y, x))
                .collect::<Vec<_>>(),
        )),
        "upArrow" => closed(polygon(
            &right_arrow(geometry, h, w)
                .into_iter()
                .map(|(x, y)| (y, h - x))
                .collect::<Vec<_>>(),
        )),
        "leftRightArrow" => closed(polygon(&left_right_arrow(geometry, w, h))),
        "upDownArrow" => closed(polygon(
            &left_right_arrow(geometry, h, w)
                .into_iter()
                .map(|(x, y)| (y, x))
                .collect::<Vec<_>>(),
        )),
        "quadArrow" => {
            let t = adj("adj1", 22_500).clamp(0.0, 1.0) * ss / 2.0;
            let hw = adj("adj2", 22_500).clamp(0.0, 1.0) * ss;
            let hl = adj("adj3", 22_500).clamp(0.0, 0.5) * ss;
            let hw = hw.max(t);
            closed(polygon(&[
                (hc, 0.0),
                (hc + hw, hl),
                (hc + t, hl),
                (hc + t, vc - t),
                (w - hl, vc - t),
                (w - hl, vc - hw),
                (w, vc),
                (w - hl, vc + hw),
                (w - hl, vc + t),
                (hc + t, vc + t),
                (hc + t, h - hl),
                (hc + hw, h - hl),
                (hc, h),
                (hc - hw, h - hl),
                (hc - t, h - hl),
                (hc - t, vc + t),
                (hl, vc + t),
                (hl, vc + hw),
                (0.0, vc),
                (hl, vc - hw),
                (hl, vc - t),
                (hc - t, vc - t),
                (hc - t, hl),
                (hc - hw, hl),
            ]))
        }
        "notchedRightArrow" => {
            let mut points = right_arrow(geometry, w, h);
            let (y1, x1) = (points[0].1, points[1].0);
            let notch = (vc - y1) * (w - x1) / vc.max(0.01);
            points.push((notch, vc));
            closed(polygon(&points))
        }
        "homePlate" => {
            let x = w - adj("adj", 50_000).clamp(0.0, 1.0) * ss;
            let x = x.max(0.0);
            closed(polygon(&[(0.0, 0.0), (x, 0.0), (w, vc), (x, h), (0.0, h)]))
        }
        "chevron" => {
            let x2 = (adj("adj", 50_000).clamp(0.0, 1.0) * ss).min(w);
            let x1 = (w - x2).max(0.0);
            closed(polygon(&[
                (0.0, 0.0),
                (x1, 0.0),
                (w, vc),
                (x1, h),
                (0.0, h),
                (x2.min(x1), vc),
            ]))
        }

        // ----- Equation shapes ------------------------------------------------
        "mathPlus" => {
            let (dx1, dy1) = (w * 0.367_45, h * 0.367_45);
            let t = adj("adj1", 23_520).clamp(0.0, 0.73) * ss / 2.0;
            let (x1, x2, x3, x4) = (hc - dx1, hc - t, hc + t, hc + dx1);
            let (y1, y2, y3, y4) = (vc - dy1, vc - t, vc + t, vc + dy1);
            closed(polygon(&[
                (x1, y2),
                (x2, y2),
                (x2, y1),
                (x3, y1),
                (x3, y2),
                (x4, y2),
                (x4, y3),
                (x3, y3),
                (x3, y4),
                (x2, y4),
                (x2, y3),
                (x1, y3),
            ]))
        }
        "mathMinus" => {
            let dy = adj("adj1", 23_520).clamp(0.0, 1.0) * h / 2.0;
            let dx = w * 0.367_45;
            closed(polygon(&rect(hc - dx, vc - dy, dx * 2.0, dy * 2.0)))
        }
        "mathMultiply" => closed(polygon(&fit(
            &multiply(adj("adj1", 23_520).clamp(0.0, 0.5), w, h),
            w,
            h,
        ))),
        "mathDivide" => {
            let dy = adj("adj1", 23_520).clamp(0.0, 0.3) * h / 2.0;
            let gap = adj("adj2", 5_880).clamp(0.0, 0.3) * h;
            let r = adj("adj3", 11_760).clamp(0.0, 0.3) * ss;
            let dx = w * 0.367_45;
            let mut pen = Pen::at(hc - dx, vc - dy);
            for corner in &rect(hc - dx, vc - dy, dx * 2.0, dy * 2.0)[1..] {
                pen.line(corner.0, corner.1);
            }
            pen.end();
            for cy in [vc - dy - gap - r, vc + dy + gap + r] {
                pen.start(hc + r, cy);
                pen.arc(hc, cy, r, r, 0.0, 360.0);
                pen.end();
            }
            closed(pen.close())
        }
        "mathEqual" => {
            let t = adj("adj1", 23_520).clamp(0.0, 0.36) * h;
            let gap = adj("adj2", 11_760).clamp(0.0, 0.5) * h / 2.0;
            let dx = w * 0.367_45;
            closed(polygons(&[
                rect(hc - dx, vc - gap - t, dx * 2.0, t).to_vec(),
                rect(hc - dx, vc + gap, dx * 2.0, t).to_vec(),
            ]))
        }
        "mathNotEqual" => {
            let t = adj("adj1", 23_520).clamp(0.0, 0.36) * h;
            let gap = adj("adj2", 11_760).clamp(0.0, 0.5) * h / 2.0;
            let dx = w * 0.367_45;
            let s = t * 0.45;
            let (top, bottom) = ((hc + w * 0.16, h * 0.08), (hc - w * 0.16, h * 0.92));
            closed(polygons(&[
                rect(hc - dx, vc - gap - t, dx * 2.0, t).to_vec(),
                rect(hc - dx, vc + gap, dx * 2.0, t).to_vec(),
                vec![
                    (top.0 - s, top.1),
                    (top.0 + s, top.1),
                    (bottom.0 + s, bottom.1),
                    (bottom.0 - s, bottom.1),
                ],
            ]))
        }

        // ----- Flowchart ------------------------------------------------------
        "flowChartPredefinedProcess" => {
            let mut pen = Pen::at(0.0, 0.0);
            for corner in &rect(0.0, 0.0, w, h)[1..] {
                pen.line(corner.0, corner.1);
            }
            pen.end();
            for x in [w / 8.0, w * 7.0 / 8.0] {
                pen.start(x, 0.0);
                pen.line(x, h);
            }
            inside(pen.finish(), (w / 8.0, 0.0, w * 0.75, h))
        }
        "flowChartInputOutput" => inside(
            polygon(&[(w / 5.0, 0.0), (w, 0.0), (w * 0.8, h), (0.0, h)]),
            (w / 5.0, 0.0, w * 0.6, h),
        ),
        "flowChartDocument" => {
            let y = |v: f32| v / 21_600.0 * h;
            let mut pen = Pen::at(0.0, 0.0);
            pen.line(w, 0.0);
            pen.line(w, y(17_322.0));
            pen.curve((hc, y(17_322.0)), (hc, y(23_922.0)), (0.0, y(20_172.0)));
            inside(pen.close(), (0.0, 0.0, w, y(17_322.0)))
        }
        "flowChartTerminator" => {
            let rx = w * 3_475.0 / 21_600.0;
            let mut pen = Pen::at(rx, 0.0);
            pen.line(w - rx, 0.0);
            pen.arc(w - rx, vc, rx, vc, -90.0, 180.0);
            pen.line(rx, h);
            pen.arc(rx, vc, rx, vc, 90.0, 180.0);
            inside(pen.close(), (rx * 0.3, h * 0.15, w - rx * 0.6, h * 0.7))
        }
        "flowChartPreparation" => inside(
            polygon(&[
                (w / 5.0, 0.0),
                (w * 0.8, 0.0),
                (w, vc),
                (w * 0.8, h),
                (w / 5.0, h),
                (0.0, vc),
            ]),
            (w / 5.0, 0.0, w * 0.6, h),
        ),
        "flowChartManualInput" => inside(
            polygon(&[(0.0, h / 5.0), (w, 0.0), (w, h), (0.0, h)]),
            (0.0, h / 5.0, w, h * 0.8),
        ),
        "flowChartManualOperation" => inside(
            polygon(&[(0.0, 0.0), (w, 0.0), (w * 0.8, h), (w / 5.0, h)]),
            (w / 5.0, 0.0, w * 0.6, h),
        ),
        "flowChartOffpageConnector" => inside(
            polygon(&[(0.0, 0.0), (w, 0.0), (w, h * 0.8), (hc, h), (0.0, h * 0.8)]),
            (0.0, 0.0, w, h * 0.8),
        ),
        "flowChartPunchedCard" => closed(polygon(&[
            (w / 5.0, 0.0),
            (w, 0.0),
            (w, h),
            (0.0, h),
            (0.0, h / 5.0),
        ])),
        "flowChartMerge" => inside(
            polygon(&[(0.0, 0.0), (w, 0.0), (hc, h)]),
            (w / 4.0, 0.0, w / 2.0, h / 2.0),
        ),
        "flowChartDelay" => {
            let mut pen = Pen::at(0.0, 0.0);
            pen.line(hc, 0.0);
            pen.arc(hc, vc, hc, vc, -90.0, 180.0);
            pen.line(0.0, h);
            inside(pen.close(), (0.0, h * 0.15, w * 0.85, h * 0.7))
        }
        "flowChartMagneticDisk" => {
            let ry = h / 6.0;
            let mut pen = Pen::at(0.0, ry);
            pen.line(0.0, h - ry);
            pen.arc(hc, h - ry, hc, ry, 180.0, -180.0);
            pen.line(w, ry);
            pen.arc(hc, ry, hc, ry, 0.0, -180.0);
            pen.end();
            pen.start(w, ry);
            pen.arc(hc, ry, hc, ry, 0.0, 180.0);
            inside(pen.close(), (0.0, ry * 2.0, w, h - ry * 3.0))
        }

        // ----- Stars ----------------------------------------------------------
        "star4" => star(4, adj("adj", 12_500), w, h),
        "star5" => star(5, adj("adj", 19_098), w, h),
        "star6" => star(6, adj("adj", 28_868), w, h),
        "star7" => star(7, adj("adj", 34_601), w, h),
        "star8" => star(8, adj("adj", 38_268), w, h),
        "star10" => star(10, adj("adj", 42_533), w, h),
        "star12" => star(12, adj("adj", 37_500), w, h),
        "star16" => star(16, adj("adj", 37_500), w, h),
        "star24" => star(24, adj("adj", 37_500), w, h),
        "star32" => star(32, adj("adj", 37_500), w, h),
        "irregularSeal1" => {
            let points: Vec<P> = [
                (10800.0, 5800.0),
                (14522.0, 0.0),
                (14155.0, 5325.0),
                (18380.0, 4457.0),
                (16702.0, 7315.0),
                (21097.0, 8137.0),
                (17607.0, 10475.0),
                (21600.0, 13290.0),
                (16837.0, 12942.0),
                (18145.0, 18095.0),
                (14020.0, 14457.0),
                (13247.0, 19737.0),
                (10532.0, 14935.0),
                (8485.0, 21600.0),
                (7715.0, 15627.0),
                (4762.0, 17617.0),
                (5667.0, 13937.0),
                (135.0, 14587.0),
                (3722.0, 11775.0),
                (0.0, 8615.0),
                (4627.0, 7617.0),
                (370.0, 2295.0),
                (7312.0, 6320.0),
                (8352.0, 2295.0),
            ]
            .iter()
            .map(|(x, y)| (x / 21600.0 * w, y / 21600.0 * h))
            .collect();
            inside(polygon(&points), (w * 0.22, h * 0.3, w * 0.55, h * 0.4))
        }

        // ----- Callouts -------------------------------------------------------
        "wedgeRectCallout" => {
            let tail = callout_tail(geometry, w, h);
            inside(callout_box(w, h, 0.0, tail), whole)
        }
        "wedgeRoundRectCallout" => {
            let tail = callout_tail(geometry, w, h);
            let r = adj("adj3", 16_667).clamp(0.0, 0.5) * ss;
            inside(callout_box(w, h, r, tail), whole)
        }
        "wedgeEllipseCallout" => {
            let tail = callout_tail(geometry, w, h);
            let angle = ((tail.1 - vc) / vc.max(0.01))
                .atan2((tail.0 - hc) / hc.max(0.01))
                .to_degrees();
            let inside_box = (tail.0 - hc).powi(2) / (hc * hc).max(0.01)
                + (tail.1 - vc).powi(2) / (vc * vc).max(0.01)
                <= 1.0;
            let gap = if inside_box { 0.0 } else { 11.0 };
            let start = angle + gap;
            let (x, y) = on_ellipse(hc, vc, hc, vc, start);
            let mut pen = Pen::at(x, y);
            pen.arc(hc, vc, hc, vc, start, 360.0 - 2.0 * gap);
            if !inside_box {
                pen.line(tail.0, tail.1);
            }
            inside(pen.close(), ellipse_text(w, h))
        }
        "cloudCallout" => {
            let tail = callout_tail(geometry, w, h);
            let mut pen = Pen::from_path(cloud(w, h));
            // Two bubbles on the way from the cloud to the tail.
            let from = (hc + (tail.0 - hc) * 0.55, vc + (tail.1 - vc) * 0.55);
            for (share, size) in [(0.45, 0.055), (0.85, 0.035)] {
                let (cx, cy) = (
                    from.0 + (tail.0 - from.0) * share,
                    from.1 + (tail.1 - from.1) * share,
                );
                let r = ss * size;
                pen.start(cx + r, cy);
                pen.arc(cx, cy, r, r, 0.0, 360.0);
                pen.end();
            }
            inside(pen.finish(), ellipse_text(w, h))
        }

        // ----- Lines -----------------------------------------------------------
        "curvedConnector3" => {
            let mut pen = Pen::at(0.0, 0.0);
            pen.curve((hc, 0.0), (hc, h), (w, h));
            PresetOutline {
                path: pen.finish(),
                open: true,
                ends: Some([(0.0, 0.0), (hc, 0.0), (w, h), (hc, h)]),
                text_rect: whole,
            }
        }
        _ => return None,
    };
    Some(shape)
}

/// Draws a path with straight lines, curves and arcs of ellipses.
struct Pen {
    builder: ShapePathBuilder,
}

impl Pen {
    fn at(x: f32, y: f32) -> Self {
        let mut builder = ShapePath::builder();
        builder.move_to(x, y);
        Pen { builder }
    }

    /// Carries on from a path that is already drawn.
    fn from_path(path: Option<ShapePath>) -> Self {
        let mut builder = ShapePath::builder();
        for segment in path.map(|path| path.segments).unwrap_or_default() {
            builder.push(segment);
        }
        Pen { builder }
    }

    fn start(&mut self, x: f32, y: f32) {
        self.builder.move_to(x, y);
    }

    fn line(&mut self, x: f32, y: f32) {
        self.builder.line_to(x, y);
    }

    fn curve(&mut self, c1: P, c2: P, to: P) {
        self.builder.cubic_to(c1.0, c1.1, c2.0, c2.1, to.0, to.1);
    }

    /// An arc of the ellipse around `(cx, cy)`, from `start` degrees
    /// (clockwise from three o'clock, as the screen's y goes down) on by
    /// `sweep` degrees, from the point the pen is at.
    fn arc(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, start: f32, sweep: f32) {
        if rx.abs() < 1e-3 || ry.abs() < 1e-3 {
            let (x, y) = on_ellipse(cx, cy, rx, ry, start + sweep);
            self.line(x, y);
            return;
        }
        let pieces = (sweep.abs() / 90.0).ceil().max(1.0) as usize;
        let step = sweep / pieces as f32;
        let k = 4.0 / 3.0 * (step.to_radians() / 4.0).tan();
        for piece in 0..pieces {
            let a0 = (start + step * piece as f32).to_radians();
            let a1 = (start + step * (piece + 1) as f32).to_radians();
            let (x0, y0) = (cx + rx * a0.cos(), cy + ry * a0.sin());
            let (x1, y1) = (cx + rx * a1.cos(), cy + ry * a1.sin());
            self.curve(
                (x0 - k * rx * a0.sin(), y0 + k * ry * a0.cos()),
                (x1 + k * rx * a1.sin(), y1 - k * ry * a1.cos()),
                (x1, y1),
            );
        }
    }

    fn end(&mut self) {
        self.builder.close();
    }

    fn close(mut self) -> Option<ShapePath> {
        self.builder.close();
        self.builder.finish()
    }

    fn finish(self) -> Option<ShapePath> {
        self.builder.finish()
    }
}

fn on_ellipse(cx: f32, cy: f32, rx: f32, ry: f32, degrees: f32) -> P {
    let a = degrees.to_radians();
    (cx + rx * a.cos(), cy + ry * a.sin())
}

fn polygon(points: &[P]) -> Option<ShapePath> {
    polygons(&[points.to_vec()])
}

fn polygons(parts: &[Vec<P>]) -> Option<ShapePath> {
    let mut builder = ShapePath::builder();
    for part in parts {
        let Some(first) = part.first() else {
            continue;
        };
        builder.move_to(first.0, first.1);
        for point in &part[1..] {
            builder.line_to(point.0, point.1);
        }
        builder.close();
    }
    builder.finish()
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> [P; 4] {
    [(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
}

/// Where text goes in an ellipse: the rectangle inside it.
fn ellipse_text(w: f32, h: f32) -> (f32, f32, f32, f32) {
    let inset = (1.0 - std::f32::consts::FRAC_1_SQRT_2) / 2.0;
    (
        inset * w,
        inset * h,
        w * (1.0 - 2.0 * inset),
        h * (1.0 - 2.0 * inset),
    )
}

/// A regular polygon of `n` corners, its first at the top, `rx` by `ry`
/// around the origin.
fn regular(n: usize, rx: f32, ry: f32) -> Vec<P> {
    (0..n)
        .map(|k| {
            let a = -PI / 2.0 + 2.0 * PI * k as f32 / n as f32;
            (rx * a.cos(), ry * a.sin())
        })
        .collect()
}

/// A point along a cubic Bézier curve.
fn bezier(p0: P, p1: P, p2: P, p3: P, t: f32) -> P {
    let u = 1.0 - t;
    let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
    (
        a * p0.0 + b * p1.0 + c * p2.0 + d * p3.0,
        a * p0.1 + b * p1.1 + c * p2.1 + d * p3.1,
    )
}

/// The box around points.
fn bounds(points: &[P]) -> (f32, f32, f32, f32) {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for (x, y) in points {
        x0 = x0.min(*x);
        y0 = y0.min(*y);
        x1 = x1.max(*x);
        y1 = y1.max(*y);
    }
    (x0, y0, x1.max(x0 + 1e-6), y1.max(y0 + 1e-6))
}

/// The points stretched to fill the box `w` by `h`, as DrawingML's odd
/// polygons and stars do.
fn fit(points: &[P], w: f32, h: f32) -> Vec<P> {
    let (x0, y0, x1, y1) = bounds(points);
    let (sx, sy) = (x1 - x0, y1 - y0);
    points
        .iter()
        .map(|(x, y)| ((x - x0) / sx * w, (y - y0) / sy * h))
        .collect()
}

/// A star of `n` points, its inner corners `adj / 50000` of the way out.
fn star(n: usize, adj: f32, w: f32, h: f32) -> PresetOutline {
    let inner = (adj * 2.0).clamp(0.0, 1.0);
    let points: Vec<P> = (0..n * 2)
        .map(|k| {
            let a = -PI / 2.0 + PI * k as f32 / n as f32;
            let r = if k % 2 == 0 { 1.0 } else { inner };
            (r * a.cos(), r * a.sin())
        })
        .collect();
    let points = if n % 2 == 1 {
        fit(&points, w, h)
    } else {
        points
            .iter()
            .map(|(x, y)| ((x + 1.0) * w / 2.0, (y + 1.0) * h / 2.0))
            .collect()
    };
    let text = inner * std::f32::consts::FRAC_1_SQRT_2;
    PresetOutline {
        path: polygon(&points),
        open: false,
        ends: None,
        text_rect: (
            w / 2.0 * (1.0 - text),
            h / 2.0 * (1.0 - text),
            w * text,
            h * text,
        ),
    }
}

/// A block arrow pointing right: its shaft `adj1` of the height, its head
/// `adj2` of the shorter side long.
fn right_arrow(geometry: &Geometry, w: f32, h: f32) -> Vec<P> {
    let ss = w.min(h);
    let dy = adjustment(geometry, "adj1", 50_000).clamp(0.0, 1.0) * h / 2.0;
    let head = adjustment(geometry, "adj2", 50_000).clamp(0.0, 1.0) * ss;
    let x1 = (w - head).max(0.0);
    let (y1, y2) = (h / 2.0 - dy, h / 2.0 + dy);
    vec![
        (0.0, y1),
        (x1, y1),
        (x1, 0.0),
        (w, h / 2.0),
        (x1, h),
        (x1, y2),
        (0.0, y2),
    ]
}

/// A block arrow pointing left and right.
fn left_right_arrow(geometry: &Geometry, w: f32, h: f32) -> Vec<P> {
    let ss = w.min(h);
    let dy = adjustment(geometry, "adj1", 50_000).clamp(0.0, 1.0) * h / 2.0;
    let head = (adjustment(geometry, "adj2", 50_000).clamp(0.0, 1.0) * ss).min(w / 2.0);
    let (x2, x3) = (head, w - head);
    let (y1, y2) = (h / 2.0 - dy, h / 2.0 + dy);
    vec![
        (0.0, h / 2.0),
        (x2, 0.0),
        (x2, y1),
        (x3, y1),
        (x3, 0.0),
        (w, h / 2.0),
        (x3, h),
        (x3, y2),
        (x2, y2),
        (x2, h),
    ]
}

/// The two bars of a multiplication sign along the box's diagonals, each
/// `thickness` of the shorter side thick: twelve corners, around the
/// middle.
fn multiply(thickness: f32, w: f32, h: f32) -> Vec<P> {
    let t = thickness * w.min(h) / 2.0;
    let length = (w * w + h * h).sqrt() / 2.0;
    let d1 = (w / (2.0 * length), h / (2.0 * length));
    let d2 = (w / (2.0 * length), -h / (2.0 * length));
    let n1 = (-d1.1, d1.0);
    let n2 = (-d2.1, d2.0);
    let reach = length * 0.72;
    let mut points = Vec::with_capacity(12);
    for (d, n) in [(d1, n1), (d2, n2)] {
        for along in [reach, -reach] {
            for side in [t, -t] {
                points.push((d.0 * along + n.0 * side, d.1 * along + n.1 * side));
            }
        }
    }
    // Where the bars' edges meet: a * d1 + s1 * n1 = b * d2 + s2 * n2.
    let det = d1.0 * (-d2.1) - d1.1 * (-d2.0);
    for s1 in [t, -t] {
        for s2 in [t, -t] {
            let rhs = (s2 * n2.0 - s1 * n1.0, s2 * n2.1 - s1 * n1.1);
            if det.abs() < 1e-6 {
                continue;
            }
            let a = (rhs.0 * (-d2.1) - rhs.1 * (-d2.0)) / det;
            points.push((a * d1.0 + s1 * n1.0, a * d1.1 + s1 * n1.1));
        }
    }
    points.sort_by(|p, q| p.1.atan2(p.0).total_cmp(&q.1.atan2(q.0)));
    points
}

/// A cloud: bumps around an ellipse, filling the box.
fn cloud(w: f32, h: f32) -> Option<ShapePath> {
    const BUMPS: [f32; 11] = [
        -100.0, -62.0, -28.0, 4.0, 38.0, 72.0, 104.0, 140.0, 176.0, 212.0, 238.0,
    ];
    let around = |degrees: f32, r: f32| {
        let a = degrees.to_radians();
        (r * a.cos(), r * 0.78 * a.sin())
    };
    let mut points = Vec::new();
    for (i, start) in BUMPS.iter().enumerate() {
        let end = BUMPS.get(i + 1).copied().unwrap_or(BUMPS[0] + 360.0);
        let swell = 1.34 + 0.06 * (i % 3) as f32;
        points.push(around(*start, 1.0));
        points.push(around(start + (end - start) * 0.1, swell));
        points.push(around(end - (end - start) * 0.1, swell));
    }
    // Fitted by the curves themselves, which stop short of their control
    // points.
    let mut drawn = Vec::new();
    for i in 0..BUMPS.len() {
        let next = points[(3 * (i + 1)) % points.len()];
        let (from, c1, c2) = (points[3 * i], points[3 * i + 1], points[3 * i + 2]);
        drawn.extend((0..=8).map(|step| bezier(from, c1, c2, next, step as f32 / 8.0)));
    }
    let (x0, y0, x1, y1) = bounds(&drawn);
    let all: Vec<P> = points
        .iter()
        .map(|(x, y)| ((x - x0) / (x1 - x0) * w, (y - y0) / (y1 - y0) * h))
        .collect();
    let mut builder = ShapePath::builder();
    builder.move_to(all[0].0, all[0].1);
    for i in 0..BUMPS.len() {
        let next = all[(3 * (i + 1)) % all.len()];
        let (c1, c2) = (all[3 * i + 1], all[3 * i + 2]);
        builder.cubic_to(c1.0, c1.1, c2.0, c2.1, next.0, next.1);
    }
    builder.close();
    builder.finish()
}

/// Where a callout's tail points: `adj1` and `adj2` of the box from its
/// middle.
fn callout_tail(geometry: &Geometry, w: f32, h: f32) -> P {
    (
        w / 2.0 + adjustment(geometry, "adj1", -20_833) * w,
        h / 2.0 + adjustment(geometry, "adj2", 62_500) * h,
    )
}

/// A rectangle with corners `r` round and a wedge out of the side the
/// tail is past, going round clockwise from the top left.
fn callout_box(w: f32, h: f32, r: f32, tail: P) -> Option<ShapePath> {
    let r = r.min(w / 2.0).min(h / 2.0);
    let side = if tail.1 > h {
        Some(2)
    } else if tail.1 < 0.0 {
        Some(0)
    } else if tail.0 > w {
        Some(1)
    } else if tail.0 < 0.0 {
        Some(3)
    } else {
        None
    };
    // The wedge's base: a sixth of the side, in the quarter nearest the
    // tail.
    let base = |length: f32, at: f32| {
        let middle = if at < length / 2.0 {
            length / 4.0
        } else {
            length * 3.0 / 4.0
        };
        (middle - length / 12.0, middle + length / 12.0)
    };
    let mut pen = Pen::at(r, 0.0);
    if side == Some(0) {
        let (a, b) = base(w, tail.0);
        pen.line(a, 0.0);
        pen.line(tail.0, tail.1);
        pen.line(b, 0.0);
    }
    pen.line(w - r, 0.0);
    pen.arc(w - r, r, r, r, -90.0, 90.0);
    if side == Some(1) {
        let (a, b) = base(h, tail.1);
        pen.line(w, a);
        pen.line(tail.0, tail.1);
        pen.line(w, b);
    }
    pen.line(w, h - r);
    pen.arc(w - r, h - r, r, r, 0.0, 90.0);
    if side == Some(2) {
        let (a, b) = base(w, tail.0);
        pen.line(b, h);
        pen.line(tail.0, tail.1);
        pen.line(a, h);
    }
    pen.line(r, h);
    pen.arc(r, h - r, r, r, 90.0, 90.0);
    if side == Some(3) {
        let (a, b) = base(h, tail.1);
        pen.line(0.0, b);
        pen.line(tail.0, tail.1);
        pen.line(0.0, a);
    }
    pen.line(0.0, r);
    pen.arc(r, r, r, r, 180.0, 90.0);
    pen.close()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geometry(preset: &str) -> Geometry {
        Geometry {
            preset: preset.into(),
            ..Geometry::default()
        }
    }

    /// The box around everything a path draws.
    fn extent(path: &ShapePath) -> (f32, f32, f32, f32) {
        use crate::slide_draw::Segment;
        let mut drawn = Vec::new();
        let mut at = (0.0, 0.0);
        for segment in &path.segments {
            match *segment {
                Segment::MoveTo(x, y) | Segment::LineTo(x, y) => {
                    at = (x, y);
                    drawn.push(at);
                }
                Segment::CubicTo(a, b, c, d, x, y) => {
                    let from = at;
                    drawn.extend(
                        (1..=8).map(|step| bezier(from, (a, b), (c, d), (x, y), step as f32 / 8.0)),
                    );
                    at = (x, y);
                }
                Segment::Close => {}
            }
        }
        bounds(&drawn)
    }

    #[test]
    fn every_gallery_shape_fills_its_box() {
        for preset in [
            "snip1Rect",
            "snip2SameRect",
            "round1Rect",
            "round2SameRect",
            "parallelogram",
            "trapezoid",
            "pentagon",
            "hexagon",
            "heptagon",
            "octagon",
            "decagon",
            "dodecagon",
            "plus",
            "donut",
            "can",
            "cube",
            "lightningBolt",
            "moon",
            "teardrop",
            "cloud",
            "rightArrow",
            "leftArrow",
            "upArrow",
            "downArrow",
            "leftRightArrow",
            "upDownArrow",
            "quadArrow",
            "notchedRightArrow",
            "homePlate",
            "chevron",
            "mathMultiply",
            "flowChartDocument",
            "flowChartTerminator",
            "flowChartDelay",
            "star4",
            "star5",
            "star6",
            "star8",
            "star12",
            "star24",
            "irregularSeal1",
        ] {
            let shape = outline(&geometry(preset), 200.0, 100.0)
                .unwrap_or_else(|| panic!("{preset} is drawn"));
            let path = shape.path.unwrap_or_else(|| panic!("{preset} has a path"));
            let (x0, y0, x1, y1) = extent(&path);
            assert!(
                x0 > -1.0 && y0 > -1.0 && x1 < 201.0 && y1 < 101.0,
                "{preset} stays in its box: {x0} {y0} {x1} {y1}"
            );
            assert!(
                x1 - x0 > 150.0 && y1 - y0 > 70.0,
                "{preset} fills its box: {x0} {y0} {x1} {y1}"
            );
        }
    }

    #[test]
    fn arrows_point_the_way_their_names_say() {
        let tip = |preset: &str| {
            let points = match preset {
                "rightArrow" => right_arrow(&geometry(preset), 200.0, 100.0),
                _ => unreachable!(),
            };
            points
                .into_iter()
                .max_by(|a, b| a.0.total_cmp(&b.0))
                .expect("points")
        };
        assert_eq!(tip("rightArrow"), (200.0, 50.0));
        // The head is as long as half the shorter side, the shaft half as
        // tall as the box.
        let points = right_arrow(&geometry("rightArrow"), 200.0, 100.0);
        assert_eq!(points[1], (150.0, 25.0));
    }

    #[test]
    fn a_callout_wedge_reaches_its_tail() {
        let shape = outline(&geometry("wedgeRectCallout"), 120.0, 80.0).expect("drawn");
        let (_, _, _, bottom) = extent(&shape.path.expect("a path"));
        // The tail goes 62.5% of the height below the middle: 90 of 80.
        assert!((bottom - 90.0).abs() < 0.01, "{bottom}");
    }

    #[test]
    fn the_rest_are_not_drawn_here() {
        assert!(outline(&geometry("rect"), 10.0, 10.0).is_none());
        assert!(outline(&geometry("ellipse"), 10.0, 10.0).is_none());
    }
}
