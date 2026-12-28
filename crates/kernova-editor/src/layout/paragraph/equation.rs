//! Inline Office Math. Every box is measured before line breaking, then
//! positioned on the chosen baseline. The PDF and editor consume the same
//! glyphs and offsets, including deeply nested limits and matrix cells.
use super::{Context, Segment, TextPiece, TextStyle};
use gpui_kit::{Pixels, SharedString, WindowTextSystem, px};
use kernova_document::scholar::{Delimiters, Equation, Operator};
use std::ops::Range;

#[derive(Default)]
pub(super) struct Formula {
    pub width: Pixels,
    up: Pixels,
    down: Pixels,
    pub parts: Vec<TextPiece>,
}

impl Formula {
    fn add(&mut self, mut other: Self, x: Pixels, raise: Pixels) {
        self.width = self.width.max(x + other.width);
        self.up = self.up.max(other.up + raise);
        self.down = self.down.max(other.down - raise);
        for part in &mut other.parts {
            part.x += x;
            part.baseline_shift += raise;
        }
        self.parts.append(&mut other.parts);
    }
    fn centre(&mut self, other: Self, x: Pixels, raise: Pixels) {
        let left = x - other.width / 2.;
        self.add(other, left, raise);
    }
}

struct Typesetter<'a> {
    text: &'a WindowTextSystem,
    style: &'a TextStyle,
    range: Range<usize>,
}

impl Context<'_> {
    pub(super) fn equation(
        &self,
        segment: &Segment,
        label: &str,
        width: Pixels,
    ) -> Option<Formula> {
        let style = &segment.last_style;
        let content = style.typography.as_ref()?.content.as_ref()?;
        let expr = content.equation()?;
        if label != content.label(0) || !expr.valid() {
            return None;
        }
        let setter = Typesetter {
            text: self.text_system,
            style,
            range: segment.range.clone(),
        };
        let mut formula = setter.typeset(&expr, style.size);
        let ratio = (width / formula.width.max(px(1.)))
            .min(self.height / (formula.up + formula.down).max(px(1.)));
        if ratio < 1. {
            formula = setter.typeset(&expr, (style.size * ratio).max(px(2.)));
        }
        Some(formula)
    }
}

impl Typesetter<'_> {
    fn glyphs(&self, text: &str, size: Pixels) -> Formula {
        let runs = vec![self.style.run(&self.style.latin, text.len())];
        let shown = SharedString::from(text.to_owned());
        let line = self.text.shape_line(shown.clone(), size, &runs, None);
        let part = TextPiece {
            range: self.range.clone(),
            shown: Some(shown),
            ..TextPiece::new(px(0.), &line, runs)
        };
        Formula {
            width: line.width(),
            up: line.ascent,
            down: line.descent,
            parts: vec![part],
        }
    }

    fn stretched(&self, symbol: &str, em: Pixels, width: Pixels) -> Formula {
        let mut ink = self.glyphs(symbol, em);
        let part = &mut ink.parts[0];
        part.width_scale = width / ink.width.max(px(0.5));
        part.glyphs.width = width;
        ink.width = width;
        ink
    }

    fn typeset(&self, expr: &Equation, em: Pixels) -> Formula {
        let small = (em * 0.7).max(px(2.));
        let mut out = Formula::default();
        let axis = em * 0.29;
        let gap = em * 0.09;
        match expr {
            Equation::Text(text) => return self.glyphs(text, em),
            Equation::Row(terms) => {
                for term in terms {
                    out.add(self.typeset(term, em), out.width, px(0.));
                }
            }
            Equation::Fraction(a, b) => {
                let next = (em * 0.87).max(px(2.));
                let top = self.typeset(a, next);
                let bottom = self.typeset(b, next);
                let width = top.width.max(bottom.width) + em * 0.24;
                let up = axis + gap + top.down;
                let down = axis - gap - bottom.up;
                out.centre(top, width / 2., up);
                out.add(self.stretched("─", em, width), px(0.), px(0.));
                out.centre(bottom, width / 2., down);
            }
            Equation::Root(body) => {
                let radicand = self.typeset(body, em);
                let radical = self.stretched(
                    "√",
                    (radicand.up + radicand.down).max(em).min(em * 5.),
                    em * 0.77,
                );
                let rise = radical.down - radicand.down;
                let over = self.stretched("─", em, radicand.width + gap);
                out.add(radical, px(0.), rise);
                out.add(over, em * 0.74, radicand.up - axis);
                out.add(radicand, em * 0.77, px(0.));
            }
            Equation::Scripts { base, sub, sup } => {
                let base = self.typeset(base, em);
                let x = base.width + em * 0.04;
                let up = (base.up - em * 0.42).max(em * 0.44);
                let down = (base.down + em * 0.12).max(em * 0.28);
                out.add(base, px(0.), px(0.));
                let mut bottom = -down;
                if let Some(expr) = sup {
                    let raised = self.typeset(expr, small);
                    bottom = up - raised.down - gap;
                    out.add(raised, x, up);
                }
                if let Some(expr) = sub {
                    let lowered = self.typeset(expr, small);
                    let shift = if sup.is_some() {
                        (-down).min(bottom - lowered.up)
                    } else {
                        -down
                    };
                    out.add(lowered, x, shift);
                }
            }
            Equation::Nary {
                op,
                lower,
                upper,
                body,
            } => {
                let low = self.typeset(lower, small);
                let high = self.typeset(upper, small);
                if *op == Operator::Sum {
                    let glyph = self.glyphs("∑", em * 1.28);
                    let mid = glyph.width.max(low.width).max(high.width) / 2.;
                    let raise = axis - (glyph.up - glyph.down) / 2.;
                    let top = raise + glyph.up + high.down;
                    let bottom = raise - glyph.down - low.up;
                    out.centre(high, mid, top);
                    out.centre(glyph, mid, raise);
                    out.centre(low, mid, bottom);
                } else {
                    let glyph = self.glyphs("∫", em * 1.55);
                    let x = glyph.width;
                    out.add(glyph, px(0.), px(0.));
                    let base = (-(low.up + high.down + gap) / 2.).min(-em * 0.48);
                    out.add(high, x, -base);
                    out.add(low, x - gap, base);
                }
                out.add(self.typeset(body, em), out.width + gap, px(0.));
            }
            Equation::Matrix(kind, rows) => {
                let mut widths = vec![px(0.); rows[0].len()];
                let mut height = px(0.);
                let mut grid = vec![];
                for row in rows {
                    let mut cells = vec![];
                    let (mut up, mut down) = (px(0.), px(0.));
                    for (cell, width) in row.iter().zip(&mut widths) {
                        let item = self.typeset(cell, em);
                        *width = (*width).max(item.width);
                        up = up.max(item.up);
                        down = down.max(item.down);
                        cells.push(item);
                    }
                    height += up + down + gap;
                    grid.push((up, down, cells));
                }
                height -= gap;
                let framed = *kind != Delimiters::None;
                let pad = if framed { em * 0.54 } else { px(0.) };
                let mut top = axis + height / 2.;
                for (up, down, cells) in grid {
                    top -= up;
                    let mut x = pad;
                    for (item, width) in cells.into_iter().zip(&widths) {
                        out.centre(item, x + *width / 2., top);
                        x += *width + em * 0.62;
                    }
                    top -= down + gap;
                }
                if framed {
                    let (open, close) = if *kind == Delimiters::Square {
                        ("[", "]")
                    } else {
                        ("(", ")")
                    };
                    let right = out.width + gap;
                    for (glyph, x) in [(open, px(0.)), (close, right)] {
                        let bracket = self.stretched(glyph, height.min(px(512.)), pad - gap);
                        let shift = axis - (bracket.up - bracket.down) / 2.;
                        out.add(bracket, x, shift);
                    }
                }
            }
        }
        out
    }
}
