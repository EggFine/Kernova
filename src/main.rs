use gpui_kit::component::{ActiveTheme as _, button::*, label::Label, v_flex};
use gpui_kit::*;

/// Kernova 的主视图。
struct Kernova {
    clicks: usize,
}

impl Render for Kernova {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_4()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(Label::new("Hello, Kernova!").text_xl())
            .child(Label::new(format!("Clicked {} times", self.clicks)))
            .child(
                Button::new("click")
                    .primary()
                    .label("Click me")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.clicks += 1;
                        cx.notify();
                    })),
            )
    }
}

fn main() {
    // `Assets` 打包了组件绘制所需的图标，缺少时图标会显示为空白。
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);

            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(None, size(px(800.), px(600.)), cx)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Kernova".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };

            gpui_kit::open_window(options, cx, |_, cx| cx.new(|_| Kernova { clicks: 0 }))
                .detach_and_log_err(cx);
        });
}
