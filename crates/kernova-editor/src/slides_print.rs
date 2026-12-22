//! A presentation laid out on printed pages, as PowerPoint's 打印 lays it
//! out: 整页幻灯片 (a page the slide's size for each slide), 备注页 (the
//! slide over its speaker notes, on paper) and 讲义 (1, 2, 3, 4, 6 or 9
//! slides a page, left to right and then down; three with lines to write
//! on beside them).
//!
//! [`print_pages`] gives each page's size, where its slides go, and what the
//! page adds over them: frames, the notes, the lines and the page number,
//! as shapes on a slide of their own, so that the PDF and the 打印 page's
//! preview draw them as they draw any slide.

use kernova_slides::{
    Alignment, Color, Frame, Geometry, Layout, Outline, Presentation, RunFormat, Shape, ShapeId,
    ShapeKind, Slide, SlideId, TextBody, TextParagraph, VerticalAnchor,
};

/// What each printed page holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrintLayout {
    /// 整页幻灯片: one slide a page, the page the slide's size.
    Slides,
    /// 备注页: the slide, and its notes under it.
    Notes,
    /// 讲义: this many slides a page, one of [`HANDOUTS`].
    Handouts(u8),
}

/// How many slides a page 讲义 can hold, as PowerPoint offers them.
pub const HANDOUTS: [u8; 6] = [1, 2, 3, 4, 6, 9];

/// What to print, and how.
#[derive(Clone, Debug, PartialEq)]
pub struct PrintSettings {
    /// The slides to print, by place, in the order printed.
    pub slides: Vec<usize>,
    pub layout: PrintLayout,
    /// 幻灯片加框 for 整页幻灯片; notes pages and handouts always frame
    /// their slides, as PowerPoint's masters do.
    pub frame: bool,
    /// The paper for notes pages and handouts, upright, in points;
    /// 整页幻灯片 prints at the slide's size.
    pub paper: (f32, f32),
    /// Notes pages and handouts across the paper rather than up it.
    pub landscape: bool,
}

impl PrintSettings {
    /// Every slide shown, one a page, as the slide show shows them.
    pub fn slides_shown(presentation: &Presentation) -> Self {
        PrintSettings {
            slides: presentation
                .slides()
                .iter()
                .enumerate()
                .filter(|(_, slide)| !slide.hidden)
                .map(|(index, _)| index)
                .collect(),
            layout: PrintLayout::Slides,
            frame: false,
            paper: A4,
            landscape: false,
        }
    }
}

/// A4 upright, in points.
pub const A4: (f32, f32) = (595.28, 841.89);

/// A box on a page, `(x, y, width, height)` in points.
pub type PageRect = (f32, f32, f32, f32);

/// A slide on a printed page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageSlide {
    /// The slide's place in the presentation.
    pub index: usize,
    pub rect: PageRect,
}

/// A printed page.
#[derive(Clone, Debug, PartialEq)]
pub struct PrintPage {
    /// Width and height in points.
    pub size: (f32, f32),
    pub slides: Vec<PageSlide>,
    /// What the page adds over its slides, at the page's points: drawn
    /// after them, without a background.
    pub marks: Slide,
}

const EMU_PER_POINT: f32 = 12_700.0;
/// The grey of the frames, the lines and the page numbers.
const MARK_GREY: Color = Color::rgb(0x7F, 0x7F, 0x7F);
/// A frame's or a line's width: three quarters of a point.
const MARK_WIDTH: i64 = 9_525;

fn emu(points: f32) -> i64 {
    (points * EMU_PER_POINT).round() as i64
}

fn frame_of((x, y, width, height): PageRect) -> Frame {
    Frame::new(emu(x), emu(y), emu(width), emu(height))
}

fn mark(name: &str, rect: PageRect, geometry: Geometry) -> Shape {
    Shape::new(
        ShapeId(0),
        name,
        frame_of(rect),
        ShapeKind::Geometry(geometry),
    )
}

/// A thin grey line round `rect`, drawn inside it.
fn frame_mark(rect: PageRect) -> Shape {
    let half = MARK_WIDTH as f32 / EMU_PER_POINT / 2.0;
    let (x, y, width, height) = rect;
    mark(
        "Frame",
        (x + half, y + half, width - 2.0 * half, height - 2.0 * half),
        Geometry {
            preset: "rect".into(),
            outline: Some(Outline::new(MARK_GREY, MARK_WIDTH)),
            ..Geometry::default()
        },
    )
}

/// A grey line from `(x, y)` across `width`.
fn line_mark(x: f32, y: f32, width: f32) -> Shape {
    mark(
        "Line",
        (x, y, width, 0.0),
        Geometry {
            preset: "line".into(),
            outline: Some(Outline::new(MARK_GREY, MARK_WIDTH)),
            ..Geometry::default()
        },
    )
}

/// Text in `rect`, a paragraph a line, at `size` points.
fn text_mark(
    rect: PageRect,
    text: &str,
    size: f32,
    color: Color,
    alignment: Alignment,
    anchor: VerticalAnchor,
) -> Shape {
    let paragraphs = text
        .split('\n')
        .map(|line| {
            let mut paragraph = TextParagraph::plain(line);
            paragraph.alignment = Some(alignment);
            for run in &mut paragraph.runs {
                run.format = RunFormat {
                    size: Some(size),
                    color: Some(color),
                    ..RunFormat::default()
                };
            }
            paragraph
        })
        .collect();
    mark(
        "Text",
        rect,
        Geometry {
            preset: "rect".into(),
            text: TextBody {
                paragraphs,
                anchor: Some(anchor),
                ..TextBody::default()
            },
            text_box: true,
            ..Geometry::default()
        },
    )
}

/// The page number at the bottom right of a page `(width, height)` points
/// large, `margin` from its sides.
fn page_number(number: usize, (width, height): (f32, f32), margin: f32) -> Shape {
    text_mark(
        (width - margin - 120.0, height - margin + 4.0, 120.0, 18.0),
        &number.to_string(),
        10.0,
        MARK_GREY,
        Alignment::Right,
        VerticalAnchor::Top,
    )
}

/// The largest box of the slide's shape in `rect`, in its middle across and
/// at its top or in its middle up and down.
fn fit(rect: PageRect, (slide_w, slide_h): (f32, f32), top: bool) -> PageRect {
    let (x, y, width, height) = rect;
    if slide_w <= 0.0 || slide_h <= 0.0 {
        return rect;
    }
    let scale = (width / slide_w).min(height / slide_h);
    let (w, h) = (slide_w * scale, slide_h * scale);
    let top_y = if top { y } else { y + (height - h) / 2.0 };
    (x + (width - w) / 2.0, top_y, w, h)
}

fn blank_marks() -> Slide {
    Slide::new(SlideId(0), Layout::Blank)
}

/// The pages `settings` print `presentation` on.
pub fn print_pages(presentation: &Presentation, settings: &PrintSettings) -> Vec<PrintPage> {
    let size = presentation.slide_size().clamped();
    let slide = (
        size.width as f32 / EMU_PER_POINT,
        size.height as f32 / EMU_PER_POINT,
    );
    let chosen: Vec<usize> = settings
        .slides
        .iter()
        .copied()
        .filter(|index| *index < presentation.slides().len())
        .collect();
    let paper = if settings.landscape {
        (settings.paper.1, settings.paper.0)
    } else {
        settings.paper
    };
    match settings.layout {
        PrintLayout::Slides => chosen
            .into_iter()
            .map(|index| {
                let rect = (0.0, 0.0, slide.0, slide.1);
                let mut marks = blank_marks();
                if settings.frame {
                    marks.shapes.push(frame_mark(rect));
                }
                PrintPage {
                    size: slide,
                    slides: vec![PageSlide { index, rect }],
                    marks,
                }
            })
            .collect(),
        PrintLayout::Notes => chosen
            .into_iter()
            .map(|index| notes_page(presentation, index, slide, paper))
            .collect(),
        PrintLayout::Handouts(per_page) => {
            let per_page = usize::from(per_page.clamp(1, 9));
            chosen
                .chunks(per_page)
                .enumerate()
                .map(|(page, slides)| handout_page(slides, page + 1, per_page, slide, paper))
                .collect()
        }
    }
}

/// 备注页: the slide in the top part, its notes under it, its number at the
/// bottom.
fn notes_page(
    presentation: &Presentation,
    index: usize,
    slide: (f32, f32),
    size: (f32, f32),
) -> PrintPage {
    let (mut page, notes) = notes_page_layout(index, slide, size);
    let text = presentation
        .slides()
        .get(index)
        .map_or("", |each| each.notes.as_str());
    if !text.trim().is_empty() {
        page.marks.shapes.insert(
            1,
            text_mark(
                notes,
                text,
                NOTES_SIZE,
                Color::BLACK,
                Alignment::Left,
                VerticalAnchor::Top,
            ),
        );
    }
    page
}

/// How large a notes page's notes are, in points.
pub const NOTES_SIZE: f32 = 12.0;

/// A notes page of the slide at `index` without its notes, for 备注页's
/// view, which types them in place, and where the notes go on it.
/// `slide` is the slide's size and `size` the page's, in points.
pub fn notes_page_layout(
    index: usize,
    slide: (f32, f32),
    size: (f32, f32),
) -> (PrintPage, PageRect) {
    let (width, height) = size;
    let margin = 54.0;
    let room = (margin, margin, width - 2.0 * margin, height * 0.42 - margin);
    let rect = fit(room, slide, true);
    let mut marks = blank_marks();
    marks.shapes.push(frame_mark(rect));
    let top = rect.1 + rect.3 + 24.0;
    let notes = (
        margin,
        top,
        width - 2.0 * margin,
        height - margin - 24.0 - top,
    );
    marks
        .shapes
        .push(page_number(index + 1, (width, height), margin));
    let page = PrintPage {
        size: (width, height),
        slides: vec![PageSlide { index, rect }],
        marks,
    };
    (page, notes)
}

/// How 讲义 places `per_page` slides: columns and rows, upright or across.
fn grid(per_page: usize, landscape: bool) -> (usize, usize) {
    match (per_page, landscape) {
        (1, _) => (1, 1),
        (2, false) => (1, 2),
        (2, true) => (2, 1),
        (3, _) => (1, 3),
        (4, _) => (2, 2),
        (6, false) => (2, 3),
        (6, true) => (3, 2),
        _ => (3, 3),
    }
}

/// 讲义: the slides in a grid, left to right and then down; three a page
/// leave the right half for lines to write on.
fn handout_page(
    slides: &[usize],
    number: usize,
    per_page: usize,
    slide: (f32, f32),
    (width, height): (f32, f32),
) -> PrintPage {
    let margin = 36.0;
    let gap = 18.0;
    let (left, top) = (margin, margin + 18.0);
    let (room_w, room_h) = (width - 2.0 * margin, height - 2.0 * margin - 36.0);
    let (columns, rows) = grid(per_page, width > height);
    let with_lines = per_page == 3;
    let slides_w = if with_lines {
        (room_w - gap) / 2.0
    } else {
        room_w
    };
    let cell_w = (slides_w - gap * (columns - 1) as f32) / columns as f32;
    let cell_h = (room_h - gap * (rows - 1) as f32) / rows as f32;
    let mut marks = blank_marks();
    let placed = slides
        .iter()
        .enumerate()
        .map(|(at, index)| {
            let (column, row) = (at % columns, at / columns);
            let cell = (
                left + column as f32 * (cell_w + gap),
                top + row as f32 * (cell_h + gap),
                cell_w,
                cell_h,
            );
            let rect = fit(cell, slide, false);
            marks.shapes.push(frame_mark(rect));
            if with_lines {
                let x = left + slides_w + gap;
                let line_w = left + room_w - x;
                let lines = 5;
                let step = rect.3 / lines as f32;
                for line in 1..=lines {
                    marks
                        .shapes
                        .push(line_mark(x, rect.1 + step * line as f32, line_w));
                }
            }
            PageSlide {
                index: *index,
                rect,
            }
        })
        .collect();
    marks
        .shapes
        .push(page_number(number, (width, height), margin));
    PrintPage {
        size: (width, height),
        slides: placed,
        marks,
    }
}

/// The slides a 打印 page's 幻灯片 box names, typed as PowerPoint takes
/// them: numbers and ranges such as `1,3,5-8`, counted from one. `None`
/// when a part is not a number of a slide there, or names none.
pub fn parse_slide_range(typed: &str, count: usize) -> Option<Vec<usize>> {
    let mut slides = Vec::new();
    for part in typed.split([',', '，', ';', '；', ' ']) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let number = |text: &str| -> Option<usize> {
            let value: usize = text.trim().parse().ok()?;
            (1..=count).contains(&value).then_some(value)
        };
        match part.split_once(['-', '–', '—', '~']) {
            Some((from, to)) => {
                let (from, to) = (number(from)?, number(to)?);
                if from <= to {
                    slides.extend(from - 1..to);
                } else {
                    slides.extend((to - 1..from).rev());
                }
            }
            None => slides.push(number(part)? - 1),
        }
    }
    (!slides.is_empty()).then_some(slides)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_slides::{Origin, SlideSize};

    fn presentation(count: usize, size: SlideSize) -> Presentation {
        let mut presentation = Presentation::new();
        presentation
            .edit(Origin::User, |tx| {
                tx.set_slide_size(size)?;
                for at in 0..count {
                    let id = tx.add_slide(at, Layout::Blank)?;
                    tx.set_notes(id, &format!("第 {} 张的备注", at + 1))?;
                }
                Ok(())
            })
            .expect("the presentation");
        presentation
    }

    fn settings(slides: Vec<usize>, layout: PrintLayout) -> PrintSettings {
        PrintSettings {
            slides,
            layout,
            frame: false,
            paper: A4,
            landscape: false,
        }
    }

    fn inside(inner: PageRect, (width, height): (f32, f32)) -> bool {
        inner.0 >= 0.0
            && inner.1 >= 0.0
            && inner.0 + inner.2 <= width + 0.01
            && inner.1 + inner.3 <= height + 0.01
    }

    #[test]
    fn full_slides_print_at_the_slides_size() {
        let presentation = presentation(3, SlideSize::STANDARD);
        let pages = print_pages(&presentation, &settings(vec![0, 2], PrintLayout::Slides));
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[1].size, (720.0, 540.0));
        assert_eq!(
            pages[1].slides,
            vec![PageSlide {
                index: 2,
                rect: (0.0, 0.0, 720.0, 540.0)
            }]
        );
        assert!(pages[0].marks.shapes.is_empty(), "no frame unless asked");
        let framed = PrintSettings {
            frame: true,
            ..settings(vec![0], PrintLayout::Slides)
        };
        assert_eq!(print_pages(&presentation, &framed)[0].marks.shapes.len(), 1);
    }

    #[test]
    fn a_notes_page_has_the_slide_its_notes_and_its_number() {
        let presentation = presentation(2, SlideSize::WIDESCREEN);
        let pages = print_pages(&presentation, &settings(vec![1], PrintLayout::Notes));
        assert_eq!(pages.len(), 1);
        let page = &pages[0];
        assert_eq!(page.size, A4);
        let rect = page.slides[0].rect;
        assert!(
            (rect.2 / rect.3 - 16.0 / 9.0).abs() < 0.01,
            "the slide keeps its shape"
        );
        assert!(rect.1 + rect.3 < A4.1 / 2.0, "in the top half");
        let texts: Vec<String> = page
            .marks
            .shapes
            .iter()
            .map(|shape| shape.plain_text())
            .filter(|text| !text.is_empty())
            .collect();
        assert_eq!(texts, vec!["第 2 张的备注".to_owned(), "2".to_owned()]);
        for shape in &page.marks.shapes {
            let frame = shape.frame;
            let to_points = |v: i64| v as f32 / EMU_PER_POINT;
            assert!(inside(
                (
                    to_points(frame.x),
                    to_points(frame.y),
                    to_points(frame.width),
                    to_points(frame.height)
                ),
                A4
            ));
        }
    }

    #[test]
    fn handouts_fill_the_paper_left_to_right_then_down() {
        let presentation = presentation(7, SlideSize::WIDESCREEN);
        let all: Vec<usize> = (0..7).collect();
        let pages = print_pages(
            &presentation,
            &settings(all.clone(), PrintLayout::Handouts(6)),
        );
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0].slides.len(), 6);
        assert_eq!(pages[1].slides.len(), 1);
        let rects: Vec<PageRect> = pages[0].slides.iter().map(|each| each.rect).collect();
        assert!(
            rects[0].0 < rects[1].0 && (rects[0].1 - rects[1].1).abs() < 0.01,
            "across first"
        );
        assert!(rects[2].1 > rects[0].1, "then down");
        for rect in &rects {
            assert!(inside(*rect, A4));
            assert!((rect.2 / rect.3 - 16.0 / 9.0).abs() < 0.01);
        }
        // Three a page: lines beside each slide.
        let three = print_pages(
            &presentation,
            &settings(all.clone(), PrintLayout::Handouts(3)),
        );
        assert_eq!(three.len(), 3);
        let lines = three[0]
            .marks
            .shapes
            .iter()
            .filter(|shape| shape.name == "Line")
            .count();
        assert_eq!(lines, 15);
        // Across the paper, nine a page fit too.
        let across = PrintSettings {
            landscape: true,
            ..settings(all, PrintLayout::Handouts(9))
        };
        let pages = print_pages(&presentation, &across);
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].size, (A4.1, A4.0));
        for each in &pages[0].slides {
            assert!(inside(each.rect, pages[0].size));
        }
    }

    #[test]
    fn slide_ranges_are_read_as_powerpoint_takes_them() {
        assert_eq!(parse_slide_range("1,3,5-7", 9), Some(vec![0, 2, 4, 5, 6]));
        assert_eq!(parse_slide_range(" 2 ， 4 ", 9), Some(vec![1, 3]));
        assert_eq!(parse_slide_range("3-1", 9), Some(vec![2, 1, 0]));
        assert_eq!(parse_slide_range("0", 9), None);
        assert_eq!(parse_slide_range("10", 9), None);
        assert_eq!(parse_slide_range("一", 9), None);
        assert_eq!(parse_slide_range("", 9), None);
    }
}
