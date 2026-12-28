//! An editable Word drawing and its portable fallback. Photos and figures
//! share the selection, wrapping and positioning machinery. Rasterisation
//! never replaces the source data of a figure.
use crate::{ImageData, ImageFormat};
use kernova_drawing::{
    Affine, Canvas, Paint, Path, Rect, Rgba,
    canvas::{Font, Fonts, Stroke},
    fonts::SystemFonts,
    raster::{RasterCanvas, png},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Geometry {
    TextBox,
    Rectangle,
    Rounded,
    Ellipse,
    Diamond,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Plot {
    Columns,
    Line,
    Pie,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub enum Figure {
    Shape {
        kind: Geometry,
        text: String,
        fill: Option<u32>,
        border: Option<u32>,
        ink: u32,
        points: f32,
    },
    Chart {
        kind: Plot,
        title: String,
        values: Vec<(String, f64)>,
    },
}

fn color(v: u32) -> Rgba {
    Rgba::rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}
const ACCENT: u32 = 0x087F87;

fn font(size: f32, bold: bool) -> Font {
    Font {
        family: "Calibri".into(),
        east_asian: "Microsoft YaHei".into(),
        size,
        bold,
        italic: false,
    }
}

impl Figure {
    pub fn shape(kind: Geometry, text: String) -> Self {
        Self::Shape {
            kind,
            text,
            fill: Some(if kind == Geometry::TextBox {
                0xffffff
            } else {
                0xdef4f4
            }),
            border: Some(ACCENT),
            ink: 0x103f44,
            points: 14.,
        }
    }

    pub fn valid(&self) -> bool {
        let clean = |s: &str, n| s.len() <= n && !s.chars().any(|c| c.is_control() && c != '\n');
        match self {
            Self::Shape { text, points, .. } => clean(text, 4096) && (3.0..=160.).contains(points),
            Self::Chart {
                kind,
                title,
                values,
            } => {
                clean(title, 256)
                    && (1..=64).contains(&values.len())
                    && values.iter().all(|(label, value)| {
                        !label.trim().is_empty()
                            && clean(label, 128)
                            && value.is_finite()
                            && value.abs() < 1e100
                    })
                    && (*kind != Plot::Pie
                        || (values.iter().all(|(_, v)| *v >= 0.)
                            && values.iter().any(|(_, v)| *v > 0.)))
            }
        }
    }

    pub fn parse_values(input: &str) -> Result<Vec<(String, f64)>, &'static str> {
        let split = input
            .split([';', '；', '\n'])
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let mut values = vec![];
        for entry in split {
            let (key, value) = entry
                .rsplit_once(['=', '＝'])
                .ok_or("请按 项目=数值 填写每一项。")?;
            let value: f64 = value.trim().parse().map_err(|_| "数值应为有限的数字。")?;
            if !value.is_finite() || key.trim().is_empty() {
                return Err("项目不能为空，数值应为有限的数字。");
            }
            values.push((key.trim().to_owned(), value));
            if values.len() > 64 {
                return Err("图表最多支持 64 个项目。");
            }
        }
        if values.is_empty() {
            return Err("请填写图表数据。");
        }
        Ok(values)
    }

    pub fn size(&self) -> (f32, f32) {
        match self {
            Self::Shape {
                kind: Geometry::TextBox,
                ..
            } => (216., 66.),
            Self::Shape { .. } => (168., 96.),
            Self::Chart { .. } => (336., 190.),
        }
    }

    /// The same preview is used on screen and in PDF. Bound both axes and
    /// the number of pixels before allocating even for untrusted documents.
    pub fn picture(&self, width: f32, height: f32) -> Option<ImageData> {
        if !self.valid() || ![width, height].into_iter().all(|n| n.is_finite() && n > 0.) {
            return None;
        }
        let scale = 2.5f32.min(1536. / width.max(height));
        let mut c = RasterCanvas::new(
            (width * scale).ceil() as u32,
            (height * scale).ceil() as u32,
            Affine::scale(scale, scale),
        )?
        .with_glyphs(&SystemFonts);
        match self {
            Self::Shape {
                kind,
                text,
                fill,
                border,
                ink,
                points,
            } => {
                let w = width;
                let h = height;
                let rect = Rect::new(0.75, 0.75, (w - 1.5).max(0.), (h - 1.5).max(0.));
                let path = match kind {
                    Geometry::TextBox | Geometry::Rectangle => Path::rect(rect),
                    Geometry::Rounded => Path::round_rect(rect, [w.min(h) / 6.; 4]),
                    Geometry::Ellipse => {
                        Path::ellipse(w / 2., h / 2., rect.width / 2., rect.height / 2.)
                    }
                    Geometry::Diamond => {
                        let mut path = Path::new();
                        path.move_to(w / 2., 1.)
                            .line_to(w - 1., h / 2.)
                            .line_to(w / 2., h - 1.)
                            .line_to(1., h / 2.)
                            .close();
                        path
                    }
                };
                if let Some(fill) = fill {
                    c.fill(&path, &Paint::Solid(color(*fill)));
                }
                if let Some(border) = border {
                    c.stroke(&path, &Stroke::new(1.25), &Paint::Solid(color(*border)));
                }
                c.push_clip(&path);
                let font = font(*points, false);
                let available = (w - 12.).max(1.)
                    * match kind {
                        Geometry::Diamond => 0.57,
                        Geometry::Ellipse => 0.76,
                        _ => 1.,
                    };
                let mut lines = vec![];
                let mut line = String::new();
                let mut len = 0.;
                for ch in text.chars() {
                    let advance = SystemFonts.measure(&ch.to_string(), &font).width;
                    if ch == '\n' || (!line.is_empty() && len + advance > available) {
                        lines.push(std::mem::take(&mut line));
                        len = 0.;
                    }
                    if ch != '\n' {
                        line.push(ch);
                        len += advance;
                    }
                }
                lines.push(line);
                let step = *points * 1.25;
                let mut y = ((h - step * lines.len() as f32) / 2.).max(0.) + *points;
                for line in lines {
                    if y > h + *points {
                        break;
                    }
                    let x = if *kind == Geometry::TextBox {
                        6.
                    } else {
                        (w - SystemFonts.measure(&line, &font).width) / 2.
                    };
                    c.text(&line, &font, color(*ink), x, y);
                    y += step;
                }
                c.pop();
            }
            Self::Chart {
                kind,
                title,
                values,
            } => draw_chart(&mut c, (width, height), *kind, title, values),
        }
        let mut data = ImageData::new(ImageFormat::Png, png(&c.finish()?)?);
        data.figure = Some(std::sync::Arc::new(self.clone()));
        Some(data)
    }
}

fn draw_chart(
    c: &mut RasterCanvas<'_>,
    (w, h): (f32, f32),
    kind: Plot,
    title: &str,
    values: &[(String, f64)],
) {
    let ink = color(0x143239);
    let label = font((w / 34.).clamp(6., 12.), false);
    let heading = font((w / 24.).clamp(8., 16.), true);
    c.clear(Rgba::WHITE);
    c.text(title, &heading, ink, 12., heading.size + 5.);
    let top = heading.size + 18.;
    let bottom = (h - label.size - 12.).max(top + 1.);
    let accent =
        |i: usize| color([ACCENT, 0x4777c6, 0xe89837, 0xb6629f, 0x58a667, 0xdc6054][i % 6]);
    if kind == Plot::Pie {
        let total = values.iter().map(|v| v.1).sum::<f64>();
        let (x, y, r) = (
            w * 0.3,
            (top + bottom) / 2.,
            (w * 0.25).min((bottom - top) / 2.),
        );
        let mut a = -std::f32::consts::FRAC_PI_2;
        for (i, (key, v)) in values.iter().enumerate() {
            let arc = (v / total) as f32 * std::f32::consts::TAU;
            let mut path = Path::new();
            path.move_to(x, y);
            let steps = (arc * 48.).ceil().max(1.) as usize;
            for j in 0..=steps {
                let p = a + arc * j as f32 / steps as f32;
                path.line_to(x + r * p.cos(), y + r * p.sin());
            }
            a += arc;
            path.close();
            c.fill(&path, &Paint::Solid(accent(i)));
            let y = top + label.size + i as f32 * label.size * 1.5;
            c.fill(
                &Path::rect(Rect::new(
                    w * 0.59,
                    y - label.size * 0.8,
                    label.size * 0.8,
                    label.size * 0.8,
                )),
                &Paint::Solid(accent(i)),
            );
            c.text(
                &format!("{key}  {:.1}%", v / total * 100.),
                &label,
                ink,
                w * 0.59 + label.size * 1.3,
                y,
            );
        }
        return;
    }
    let lo = values.iter().map(|v| v.1).fold(0., f64::min);
    let hi = values.iter().map(|v| v.1).fold(0., f64::max);
    let level =
        |v: f64| bottom - ((v - lo) / (hi - lo).max(f64::MIN_POSITIVE)) as f32 * (bottom - top);
    let stride = (w - 24.).max(1.) / values.len() as f32;
    let zero = level(0.);
    let mut path = Path::new();
    c.fill(
        &Path::rect(Rect::new(12., zero, w - 24., 0.6)),
        &Paint::Solid(color(0xb9c7ca)),
    );
    for (i, (key, v)) in values.iter().enumerate() {
        let x = 12. + stride * (i as f32 + 0.5);
        let y = level(*v);
        if kind == Plot::Columns {
            c.fill(
                &Path::rect(Rect::new(
                    x - stride * 0.3,
                    y.min(zero),
                    stride * 0.6,
                    (zero - y).abs(),
                )),
                &Paint::Solid(accent(0)),
            );
        } else {
            if i == 0 {
                path.move_to(x, y);
            } else {
                path.line_to(x, y);
            }
            c.fill(&Path::ellipse(x, y, 2.6, 2.6), &Paint::Solid(accent(0)));
        }
        let every = (label.size * 3. / stride).ceil().max(1.) as usize;
        if i % every == 0 {
            let text = v.to_string();
            c.text(
                &text,
                &label,
                ink,
                x - SystemFonts.measure(&text, &label).width / 2.,
                y - 4.,
            );
            c.text(
                key,
                &label,
                ink,
                x - SystemFonts.measure(key, &label).width / 2.,
                bottom + label.size + 5.,
            );
        }
    }
    if kind == Plot::Line {
        c.stroke(&path, &Stroke::new(1.8), &Paint::Solid(accent(0)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn figures_have_portable_pixels_and_validate_data() {
        let values = Figure::parse_values("一=4；二=3;三=5").unwrap();
        for kind in [Plot::Line, Plot::Columns, Plot::Pie] {
            let f = Figure::Chart {
                kind,
                title: "调查".into(),
                values: values.clone(),
            };
            let img = f.picture(260., 140.).unwrap();
            assert_eq!(img.figure.as_deref(), Some(&f));
            assert_eq!(
                kernova_drawing::raster::read_png(&img.bytes)
                    .unwrap()
                    .width(),
                650
            );
        }
        assert!(Figure::parse_values("a=nan").is_err());
        assert!(Figure::parse_values("=1").is_err());
    }
}
