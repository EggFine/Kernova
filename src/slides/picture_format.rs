//! 图片格式, the tab PowerPoint shows while pictures are selected: 调整's
//! 校正, 颜色 and 透明度, 重设图片, 图片样式's 图片边框 and 图片效果, and
//! 排列. Each goes to every picture selected.

use super::PresentationWindow;
use crate::looks::{
    Change, EffectsMenu, LineMenu, OnChange, PictureMenu, PicturePage, line_dashes, line_weights,
    reset_picture,
};
use gpui_kit::assets::IconName;
use gpui_kit::*;
use kernova_slides::{ImageId, PictureLook, ShapeId, ShapeKind};
use neo_ui::ribbon::{RibbonButton, RibbonGroup, ribbon_row, ribbon_rows};
use neo_ui::{Button, Popover};
use std::rc::Rc;

/// The tab's id.
pub(super) const PICTURE_FORMAT: &str = "picture-format";

/// The tab's menus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PictureTool {
    /// 校正, 颜色 or 透明度.
    Adjust(PicturePage),
    Border,
    Effects,
}

impl PresentationWindow {
    /// The pictures selected on the slide shown, from back to front.
    fn selected_pictures(&self) -> Vec<(ShapeId, ImageId, PictureLook)> {
        let shapes = self.selected_on_slide().into_iter();
        let pictures = shapes.filter_map(|shape| match &shape.kind {
            ShapeKind::Picture(picture) => Some((shape.id, picture.image, picture.look.clone())),
            _ => None,
        });
        pictures.collect()
    }

    /// Whether 图片格式 shows: a picture is selected.
    pub(super) fn picture_format_shown(&self) -> bool {
        !self.selected_pictures().is_empty()
    }

    /// Changes how each picture selected looks, as one step.
    pub(super) fn change_pictures(
        &mut self,
        change: Change<PictureLook>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if change.done {
            self.home.picture = None;
        }
        let pictures = self.selected_pictures();
        if pictures.is_empty() {
            return;
        }
        self.mark_setting(change.setting);
        let edit = change.edit;
        self.try_edit(window, cx, move |tx| {
            pictures
                .iter()
                .try_for_each(|(id, ..)| tx.update_picture(*id, |picture| edit(&mut picture.look)))
        });
    }

    /// Whom a menu for a part of a picture's look hands its changes: `part`
    /// is that part.
    fn on_picture_change<T: 'static>(
        cx: &mut Context<Self>,
        part: fn(&mut PictureLook) -> &mut T,
    ) -> OnChange<T> {
        let shown = cx.entity().downgrade();
        Rc::new(move |change: Change<T>, window, cx| {
            let edit = change.edit;
            let change = Change {
                edit: Rc::new(move |look: &mut PictureLook| edit(part(look))),
                done: change.done,
                setting: change.setting,
            };
            let _ = shown.update(cx, |this, cx| this.change_pictures(change, window, cx));
        })
    }

    /// A button of the tab with its menu under it.
    fn picture_tool(
        &self,
        tool: PictureTool,
        button: RibbonButton,
        menu: impl IntoElement,
        cx: &mut Context<Self>,
    ) -> Popover {
        let open = self.home.picture == Some(tool);
        Popover::new(ElementId::Name(format!("{tool:?}-picture-popover").into()))
            .open(open)
            .on_open_change(cx.listener(move |this, open: &bool, _, cx| {
                this.home.picture = open.then_some(tool);
                cx.notify();
            }))
            .trigger(button.caret().selected(open))
            .p_2()
            .child(menu)
    }

    /// 图片格式's groups.
    pub(super) fn picture_format_groups(&self, cx: &mut Context<Self>) -> Vec<RibbonGroup> {
        let pictures = self.selected_pictures();
        // The menus show the first one's look.
        let Some((_, image, look)) = pictures.first().cloned() else {
            return Vec::new();
        };
        let theme = self.looks_theme();
        let mut adjust = RibbonGroup::new("picture-adjust", "调整").icon(IconName::Sun);
        for (page, id, icon, label, tip) in [
            (
                PicturePage::Corrections,
                "picture-corrections",
                IconName::Sun,
                "校正",
                "校正：调亮、调暗所选图片，改它的对比度",
            ),
            (
                PicturePage::Colour,
                "picture-colour",
                IconName::Palette,
                "颜色",
                "颜色：把所选图片换成灰度、黑白，或者主题颜色的深浅",
            ),
            (
                PicturePage::Transparency,
                "picture-transparency",
                IconName::Blend,
                "透明度",
                "透明度：让所选图片后面的东西透出来",
            ),
        ] {
            let of = (self.pictures.clone(), image);
            let menu = PictureMenu::new(id, page, look.clone(), of, theme)
                .on_change(Self::on_picture_change(cx, |look| look));
            let button = RibbonButton::new(id, icon, label).tooltip(tip);
            adjust = adjust.child(self.picture_tool(PictureTool::Adjust(page), button, menu, cx));
        }
        let changed = pictures.iter().any(|(_, _, look)| !look.is_plain());
        let reset = RibbonButton::new("picture-reset", IconName::RotateCcw, "重设图片")
            .tooltip("重设图片：去掉所选图片的边框、效果和颜色变化")
            .disabled(!changed)
            .on_click(cx.listener(|this, _, window, cx| {
                this.change_pictures(Change::new(reset_picture, true), window, cx)
            }));
        let border = LineMenu::new("picture-border", look.outline.clone(), theme)
            .on_change(Self::on_picture_change(cx, |look| &mut look.outline));
        let border = self.picture_tool(
            PictureTool::Border,
            RibbonButton::new("picture-border", IconName::PenLine, "图片边框")
                .tooltip("图片边框：所选图片外面一圈线的颜色和线型"),
            border,
            cx,
        );
        let effects = EffectsMenu::new("picture", look.effects.clone(), theme)
            .on_change(Self::on_picture_change(cx, |look| &mut look.effects));
        let effects = self.picture_tool(
            PictureTool::Effects,
            RibbonButton::new("picture-effects", IconName::Sparkles, "图片效果")
                .tooltip("图片效果：给所选图片加阴影、映像、发光或柔化边缘"),
            effects,
            cx,
        );
        let on_line = Self::on_picture_change(cx, |look| &mut look.outline);
        let weight = Button::new("picture-weight").tooltip("粗细：图片边框的宽度");
        let weight = line_weights(weight, look.outline.as_ref(), on_line.clone());
        let dash = Button::new("picture-dash").tooltip("虚线：图片边框的样式");
        let dash = line_dashes(dash, look.outline.as_ref(), on_line);
        vec![
            adjust.child(reset),
            RibbonGroup::new("picture-styles", "图片样式")
                .icon(IconName::Image)
                .child(border)
                .child(effects)
                .child(
                    ribbon_rows()
                        .child(ribbon_row().child(weight))
                        .child(ribbon_row().child(dash)),
                ),
            self.shape_arrange_group(cx),
        ]
    }
}
