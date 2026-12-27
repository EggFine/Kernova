//! Page-relative positioning. The preview follows the pointer without an
//! edit. A drop replaces one occurrence, including its anchor if necessary.
use super::*;
use crate::layout::{PX_PER_PT, PageGeometry, pt};
use kernova_document::{
    PictureOffset, PicturePlacement, PictureReference, PictureWrap, Range, WrapSide,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PictureMove {
    source: usize,
    selection: Selection,
    picture: InlineImage,
    /// Pointer offset from the image origin at 100% zoom.
    grab: Point<Pixels>,
    dimensions: gpui_kit::Size<Pixels>,
    pub(in crate::editor) at: Point<Pixels>,
    pub(in crate::editor) copies: bool,
    pub(in crate::editor) snap: bool,
}

/// One independent nearest match on each axis. The tolerance is measured
/// on screen, while the stored position stays in page coordinates.
#[derive(Default)]
struct Snap {
    x: Option<(Pixels, Pixels)>,
    y: Option<(Pixels, Pixels)>,
}

impl Snap {
    fn consider(
        &mut self,
        rect: Bounds<Pixels>,
        target: Bounds<Pixels>,
        tolerance: Pixels,
        page: PageGeometry,
    ) {
        let align = |best: &mut Option<(Pixels, Pixels)>,
                     (a, b): (Pixels, Pixels),
                     (l, r): (Pixels, Pixels),
                     limit: Pixels| {
            for (at, guide) in [((a + b) / 2., (l + r) / 2.), (a, l), (b, r), (a, r), (b, l)] {
                let delta = guide - at;
                if delta.abs() <= tolerance
                    && a + delta >= px(0.)
                    && b + delta <= limit
                    && best.is_none_or(|(prev, _)| delta.abs() < prev.abs())
                {
                    *best = Some((delta, guide));
                }
            }
        };
        align(
            &mut self.x,
            (rect.left(), rect.right()),
            (target.left(), target.right()),
            page.width,
        );
        align(
            &mut self.y,
            (rect.top(), rect.bottom()),
            (target.top(), target.bottom()),
            page.height,
        );
    }
}

pub(super) struct MovePreview {
    pub image: ImageId,
    pub bounds: Bounds<Pixels>,
    pub guides: [Option<Bounds<Pixels>>; 2],
}

fn points(px: Pixels) -> f32 {
    f32::from(px) / PX_PER_PT
}

fn on_paper(rect: Bounds<Pixels>, page: PageGeometry) -> Bounds<Pixels> {
    let scale = (page.width / rect.size.width)
        .min(page.height / rect.size.height)
        .min(1.);
    let dimensions = rect.size.map(|side| side * scale);
    let x = rect
        .left()
        .clamp(px(0.), (page.width - dimensions.width).max(px(0.)));
    let y = rect
        .top()
        .clamp(px(0.), (page.height - dimensions.height).max(px(0.)));
    Bounds::new(point(x, y), dimensions)
}

fn placed(mut picture: InlineImage, rect: Bounds<Pixels>) -> InlineImage {
    let wrap = picture.placement.map_or(PictureWrap::Square, |p| p.wrap);
    let mut pos = PicturePlacement::on_page(points(rect.left()), points(rect.top()), wrap);
    if let Some(old) = picture.placement {
        pos.distances = old.distances;
        pos.layer = old.layer;
        pos.side = old.side;
        pos.group = old.group;
    }
    picture.width = points(rect.size.width);
    picture.height = points(rect.size.height);
    picture.placement = Some(pos);
    picture
}

impl Editor {
    fn place_picture(
        &self,
        picture: InlineImage,
        page: usize,
        rect: Bounds<Pixels>,
        follow: bool,
    ) -> InlineImage {
        let mut result = placed(picture, rect);
        let selection = self.ordered_selection().0;
        if (follow || (picture.placement.is_none() && self.picture_in_cell()))
            && let Some(text) = self.text_view()
            && let Some(sheet) = text.sheet(page)
            && let Some(anchor) = sheet
                .floating
                .iter()
                .find(|pic| text.layout().position_of(pic.block, pic.offset) == selection)
                .map(|pic| pic.anchor)
                .or_else(|| {
                    sheet
                        .lines
                        .iter()
                        .find(|l| l.block == selection.block)
                        .map(|line| point(line.at.x + line.paragraph.column_x, line.at.y))
                })
            && let Some(pos) = &mut result.placement
        {
            let delta = rect.origin - text.corner() - anchor;
            pos.horizontal = (
                PictureReference::Column,
                PictureOffset::Points(points(delta.x)),
            );
            pos.vertical = (
                PictureReference::Paragraph,
                PictureOffset::Points(points(delta.y)),
            );
        }
        result
    }

    pub fn move_picture_with_text(
        &mut self,
        follow: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picture) = self.selected_picture() else {
            return;
        };
        if !self.can_float_picture()
            || picture
                .placement
                .is_none_or(|p| p.moves_with_text() == follow)
        {
            return;
        }
        self.lay_out(window);
        if let Some((page, rect)) = self.picture_rect() {
            let next = self.place_picture(picture, page, rect, follow);
            self.update_picture(next, None, window, cx);
        }
    }

    pub(super) fn resize_floating(
        &mut self,
        rect: Bounds<Pixels>,
        picture: InlineImage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((page, _)) = self.picture_rect() else {
            return;
        };
        let Some(layout) = &self.layout else {
            return;
        };
        let origin = (rect.origin - self.page_in_window(layout, page)) * (1. / self.zoom);
        let rect = Bounds::new(origin, rect.size.map(|side| side / self.zoom));
        let rect = on_paper(rect, layout.pages[page].geometry);
        let follow = picture.placement.is_some_and(|p| p.moves_with_text());
        self.update_picture(
            self.place_picture(picture, page, rect, follow),
            None,
            window,
            cx,
        );
    }

    /// Only the actual story on a visible sheet can own a floating picture.
    pub fn can_float_picture(&self) -> bool {
        self.page_text
            .as_ref()
            .is_none_or(|edit| edit.shown.is_some())
            && self.selected_picture().is_some()
    }

    fn picture_in_cell(&self) -> bool {
        self.doc
            .paragraph(self.ordered_selection().0.block)
            .is_some_and(|p| p.cell.is_some())
    }

    pub(super) fn picture_rect(&self) -> Option<(usize, Bounds<Pixels>)> {
        let text = self.text_view()?;
        let pos = self.ordered_selection().0;
        let find = |page| {
            text.pictures_on(page)
                .find(|(at, _)| *at == pos)
                .map(|(_, rect)| (page, rect))
        };
        text.page_of(pos).and_then(find).or_else(|| {
            // A full-width exclusion may have pushed the anchor to the
            // next page while the picture stayed where it was dropped.
            (0..text.layout().page_count()).find_map(find)
        })
    }

    /// Resolve the drawing after any pending edits, before the ribbon reads it.
    pub fn picture_position_in(&mut self, window: &Window) -> Option<(f32, f32)> {
        self.lay_out(window);
        self.picture_position()
    }

    /// Current top-left corner in points, measured from the paper edges.
    pub fn picture_position(&self) -> Option<(f32, f32)> {
        if !self.can_float_picture() {
            return None;
        }
        let (_, rect) = self.picture_rect()?;
        Some((points(rect.left()), points(rect.top())))
    }

    pub fn set_picture_wrap(
        &mut self,
        wrap: Option<PictureWrap>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut picture) = self.selected_picture() else {
            return;
        };
        if picture.placement.map(|p| p.wrap) == wrap {
            return;
        }
        if let Some(wrap) = wrap {
            if !self.can_float_picture() {
                return;
            }
            if picture.placement.is_none() {
                self.lay_out(window);
                let Some((page, rect)) = self.picture_rect() else {
                    return;
                };
                picture = self.place_picture(picture, page, rect, false);
            }
            if let Some(pos) = &mut picture.placement {
                pos.wrap = wrap;
                if !wrap.wraps_text() || wrap == PictureWrap::TopBottom {
                    pos.side = WrapSide::Both;
                }
            }
        } else {
            picture.placement = None;
        }
        self.update_picture(picture, None, window, cx);
    }

    pub fn set_picture_wrap_side(
        &mut self,
        side: WrapSide,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.can_float_picture()
            && let Some(mut picture) = self.selected_picture()
            && let Some(pos) = &mut picture.placement
            && pos.wrap.wraps_text()
            && pos.wrap != PictureWrap::TopBottom
            && pos.side != side
        {
            pos.side = side;
            self.update_picture(picture, None, window, cx);
        }
    }

    /// A position preset follows the margins even if the paper size changes.
    pub fn align_picture(
        &mut self,
        x: PictureOffset,
        y: PictureOffset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_float_picture() {
            return;
        }
        self.lay_out(window);
        let Some((picture, (_, rect))) = self.selected_picture().zip(self.picture_rect()) else {
            return;
        };
        let mut picture = placed(picture, rect);
        if let Some(pos) = &mut picture.placement {
            pos.horizontal = (PictureReference::Margin, x);
            pos.vertical = (PictureReference::Margin, y);
        }
        self.update_picture(picture, None, window, cx);
    }

    pub fn position_picture(
        &mut self,
        x: f32,
        y: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_float_picture() || !x.is_finite() || !y.is_finite() {
            return;
        }
        let layout = self.lay_out(window);
        let Some((picture, (page, rect))) = self.selected_picture().zip(self.picture_rect()) else {
            return;
        };
        let at = Bounds::new(point(pt(x), pt(y)), rect.size);
        if self.translate_set(at.origin - rect.origin, window, cx) {
            return;
        }
        let follow = picture.placement.is_some_and(|p| p.moves_with_text());
        let picture = self.place_picture(
            picture,
            page,
            on_paper(at, layout.pages[page].geometry),
            follow,
        );
        self.update_picture(picture, None, window, cx);
    }

    pub(in crate::editor) fn nudge_picture(
        &mut self,
        dx: f32,
        dy: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.selected_picture().and_then(|p| p.placement).is_none() || self.cropping {
            return false;
        }
        self.lay_out(window);
        let Some((x, y)) = self.picture_position() else {
            return false;
        };
        self.position_picture(x + dx, y + dy, window, cx);
        true
    }

    pub(in crate::editor) fn start_picture_move(&self, at: Point<Pixels>) -> Option<PictureMove> {
        if self.cropping || !self.can_float_picture() {
            return None;
        }
        let (source, rect) = self.picture_rect()?;
        let (_, cursor) = self.on_page(self.layout.as_ref()?, self.to_content(at));
        if !rect.contains(&cursor) {
            return None;
        }
        Some(PictureMove {
            source,
            selection: self.selection,
            picture: self.selected_picture()?,
            grab: cursor - rect.origin,
            dimensions: rect.size,
            at,
            copies: false,
            snap: true,
        })
    }

    pub(in crate::editor) fn move_picture_preview(
        &mut self,
        mut drag: PictureMove,
        at: Point<Pixels>,
        modifiers: gpui_kit::Modifiers,
        cx: &mut Context<Self>,
    ) {
        if let Some(layout) = self.layout.clone() {
            let dy = (at.y - self.viewport.top()).min(px(0.))
                + (at.y - self.viewport.bottom()).max(px(0.));
            let dx = (at.x - self.viewport.left()).min(px(0.))
                + (at.x - self.viewport.right()).max(px(0.));
            self.scroll += point(dx.clamp(px(-32.), px(32.)), dy.clamp(px(-32.), px(32.)));
            self.clamp_scroll(&layout);
        }
        drag.at = at;
        drag.copies = modifiers.secondary(cx);
        drag.snap = !modifiers.alt;
        self.drag = Some(Drag::MovePicture(drag));
        cx.notify();
    }
}

impl PictureMove {
    fn destination(self, editor: &Editor) -> Option<(usize, Bounds<Pixels>, Snap)> {
        let layout = editor.layout.as_ref()?;
        let (page, at) = editor.on_page(layout, editor.to_content(self.at));
        if page != self.source && (editor.page_text.is_some() || editor.picture_in_cell()) {
            return None;
        }
        let sheet = layout.pages.get(page)?;
        let paper = sheet.geometry;
        let mut rect = on_paper(Bounds::new(at - self.grab, self.dimensions), paper);
        let mut snap = Snap::default();
        if self.snap {
            let mut align = |target| snap.consider(rect, target, px(5.) / editor.zoom, paper);
            align(paper.body());
            align(Bounds::new(
                Point::default(),
                size(paper.width, paper.height),
            ));
            for region in &sheet.regions {
                align(region.bounds);
            }
            if let Some(text) = editor.text_view() {
                let source = editor.ordered_selection().0;
                for (at, other) in text.pictures_on(page) {
                    if at != source || self.copies {
                        align(other);
                    }
                }
            }
            if let Some((dx, _)) = snap.x {
                rect.origin.x += dx;
            }
            if let Some((dy, _)) = snap.y {
                rect.origin.y += dy;
            }
        }
        Some((page, rect, snap))
    }

    pub(super) fn preview(self, editor: &Editor) -> Option<MovePreview> {
        let (page, rect, snap) = self.destination(editor)?;
        let layout = editor.layout.as_ref()?;
        let paper = layout.pages[page].geometry;
        let origin = editor.page_in_window(layout, page);
        let z = editor.zoom;
        let guides = [
            snap.x.map(|(_, x)| {
                Bounds::new(
                    origin + point(x * z, px(0.)),
                    size(px(1.5), paper.height * z),
                )
            }),
            snap.y.map(|(_, y)| {
                Bounds::new(
                    origin + point(px(0.), y * z),
                    size(paper.width * z, px(1.5)),
                )
            }),
        ];
        Some(MovePreview {
            image: self.picture.image,
            bounds: Bounds::new(origin + rect.origin * z, rect.size.map(|n| n * z)),
            guides,
        })
    }

    pub(in crate::editor) fn finish(
        self,
        editor: &mut Editor,
        window: &mut Window,
        cx: &mut Context<Editor>,
    ) {
        if self.selection != editor.selection || editor.selected_picture() != Some(self.picture) {
            return;
        }
        let Some((page, rect, _)) = self.destination(editor) else {
            return;
        };
        if !self.copies
            && let Some((_, start)) = editor.picture_rect()
            && editor.picture_count() > 1
        {
            if page == self.source {
                editor.translate_set(rect.origin - start.origin, window, cx);
            }
            return;
        }
        let follow = page == self.source
            && self
                .picture
                .placement
                .is_some_and(|pos| pos.moves_with_text());
        let mut picture = editor.place_picture(self.picture, page, rect, follow);
        if self.copies
            && let Some(p) = picture.placement.as_mut()
        {
            p.group = 0
        }
        if page == self.source && !self.copies {
            editor.update_picture(picture, None, window, cx);
            return;
        }
        let (start, end) = editor.ordered_selection();
        let mut to = end;
        if page != self.source {
            let Some(layout) = &editor.layout else {
                return;
            };
            let target = layout.pages[page]
                .lines
                .iter()
                .filter(|line| line.cell.is_none())
                .min_by(|a, b| {
                    let distance = |line: &crate::layout::PlacedLine| {
                        let row = line.layout();
                        (line.at + point(row.left + row.end_x() / 2., row.height / 2.)
                            - rect.center())
                        .magnitude()
                    };
                    distance(a).total_cmp(&distance(b))
                });
            let Some(line) = target else {
                return;
            };
            to = layout.position_of(line.block, line.layout().range.start);
        }
        let range = Range::new(start, end);
        let Ok(mut fragment) = editor.doc.copy_fragment(range) else {
            return;
        };
        let comments = editor.doc.copy_comments(&fragment);
        for run in fragment.iter_mut().flat_map(|p| &mut p.runs) {
            if run.props.image.is_some() {
                run.props.image = Some(Box::new(picture));
            }
        }
        editor.edit(EditKind::Other, window, cx, |tx, _| {
            if !self.copies {
                let len = |tx: &kernova_document::Tx<'_>| {
                    tx.doc().paragraph(to.block).map_or(0, |p| p.len())
                };
                let before = len(tx);
                tx.delete(range)?;
                if to.block == start.block && to.offset >= end.offset {
                    to.offset = to.offset.saturating_sub(before.saturating_sub(len(tx)));
                }
            }
            let after = tx.insert_fragment_with_comments(to, fragment, comments)?;
            Ok(Selection::from_range(Range::new(to, after)))
        });
        editor.autoscroll = false;
    }
}
