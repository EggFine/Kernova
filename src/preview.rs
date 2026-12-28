//! Rasterize only the selected page, from the same PDF that goes to print.
//! Supply only locally generated pages. Uploaded PDFs use the importer's
//! separate parser and its own limits.
use gpui_kit::{
    component::{ActiveTheme as _, h_flex, v_flex},
    *,
};
use kernova_editor::pdf::PdfFile;
use neo_ui::Button;
use std::sync::Arc;

pub(crate) fn raster(bytes: Arc<Vec<u8>>, index: usize, long_side: u32) -> Result<Vec<u8>, String> {
    use hayro::{
        PixmapSettings, RenderCache, hayro_syntax::Pdf, vello_cpu::color::palette::css::WHITE,
    };
    let file = Pdf::new(bytes).map_err(|_| "无法读取生成的 PDF。")?;
    let page = file.pages().get(index).ok_or("没有可预览的页面。")?;
    let (w, h) = page.render_dimensions();
    let scale = long_side.clamp(256, 2400) as f32 / w.max(h);
    if !scale.is_finite() || scale <= 0. || w.min(h) * scale < 1. {
        return Err("页面尺寸超出预览范围。".into());
    }
    let pixmap = hayro::render(
        page,
        &RenderCache::new(),
        &Default::default(),
        &Default::default(),
        &PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: WHITE,
        },
    );
    pixmap.into_png().map_err(|e| e.to_string())
}

#[derive(Default)]
pub struct Preview {
    key: String,
    data: Option<Arc<Vec<u8>>>,
    index: usize,
    count: usize,
    side: u32,
    rendered: Option<Arc<Image>>,
    problem: Option<String>,
    job: Option<Task<()>>,
    generation: u64,
}
impl Preview {
    pub fn start<T: 'static>(
        view: &Entity<Self>,
        key: String,
        w: &mut Window,
        cx: &mut Context<T>,
        make: impl FnOnce(&mut T, &mut Window, &mut Context<T>) -> Result<PdfFile, String> + 'static,
    ) {
        let side = (980. * w.scale_factor()).clamp(640., 2200.) as u32;
        if view.read(cx).key == key && view.read(cx).side == side {
            return;
        }
        let generation = view.update(cx, |this, _| {
            this.key = key;
            this.side = side;
            this.generation += 1;
            this.rendered = None;
            this.job = None;
            this.data = None;
            this.problem = None;
            this.generation
        });
        let view = view.downgrade();
        cx.defer_in(w, move |this, w, cx| {
            let Some(view) = view.upgrade() else {
                return;
            };
            if view.read(cx).generation != generation {
                return;
            }
            let file = make(this, w, cx);
            view.update(cx, |view, cx| view.load(file, side, cx));
        });
    }
    pub fn reset(&mut self) {
        self.key.clear();
        self.generation += 1;
        self.job = None;
        self.data = None;
        self.rendered = None;
        self.index = 0;
    }
    pub fn load(&mut self, file: Result<PdfFile, String>, side: u32, cx: &mut Context<Self>) {
        self.side = side;
        match file {
            Ok(pdf) if pdf.pages > 0 => {
                self.count = pdf.pages;
                self.data = Some(Arc::new(pdf.bytes));
                self.show(self.index.min(self.count - 1), cx);
            }
            file => {
                self.job = None;
                self.rendered = None;
                self.data = None;
                self.count = 0;
                self.problem = Some(file.err().unwrap_or_else(|| "没有可打印的内容。".into()));
                cx.notify();
            }
        }
    }
    fn show(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(data) = self.data.clone() else {
            return;
        };
        self.generation += 1;
        let generation = self.generation;
        self.index = index;
        self.problem = None;
        self.rendered = None;
        let side = self.side;
        let task = cx.background_spawn(async move {
            std::panic::catch_unwind(|| raster(data, index, side))
                .unwrap_or_else(|_| Err("无法绘制这一页。".into()))
        });
        self.job = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if generation != this.generation {
                    return;
                }
                match result {
                    Ok(png) => {
                        this.rendered = Some(Arc::new(Image::from_bytes(ImageFormat::Png, png)))
                    }
                    Err(e) => this.problem = Some(e),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}
impl Render for Preview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = if let Some(img_data) = &self.rendered {
            img(img_data.clone())
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element()
        } else {
            div()
                .text_sm()
                .child(
                    self.problem
                        .clone()
                        .unwrap_or_else(|| "正在生成预览…".into()),
                )
                .into_any_element()
        };
        v_flex()
            .size_full()
            .min_w_0()
            .gap_2()
            .p_2()
            .bg(cx.theme().muted)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .items_center()
                    .justify_center()
                    .child(page),
            )
            .child(
                h_flex()
                    .w_full()
                    .justify_center()
                    .gap_2()
                    .child(
                        Button::new("previous-page")
                            .compact()
                            .ghost()
                            .label("上一页")
                            .disabled(self.index == 0 || self.data.is_none())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show(this.index.saturating_sub(1), cx)
                            })),
                    )
                    .child(div().text_sm().child(format!(
                        "{} / {}",
                        (self.index + 1).min(self.count),
                        self.count
                    )))
                    .child(
                        Button::new("next-page")
                            .compact()
                            .ghost()
                            .label("下一页")
                            .disabled(self.index + 1 >= self.count || self.data.is_none())
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.index + 1 < this.count {
                                    this.show(this.index + 1, cx)
                                }
                            })),
                    ),
            )
    }
}
pub fn with_settings(column: AnyElement, preview: &Entity<Preview>, window: &Window) -> AnyElement {
    let area = window.viewport_size();
    let height = (area.height - px(224.)).clamp(px(328.), px(980.));
    let sheet = div().min_w_0().h(height).child(preview.clone());
    if area.width >= px(1060.) {
        h_flex()
            .items_start()
            .w_full()
            .gap_4()
            .child(div().w(relative(0.44)).min_w_0().child(column))
            .child(sheet.flex_1())
            .into_any_element()
    } else {
        v_flex()
            .w_full()
            .gap_3()
            .child(column)
            .child(sheet.w_full())
            .into_any_element()
    }
}
