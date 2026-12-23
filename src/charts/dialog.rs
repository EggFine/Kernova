//! 插入图表 and 更改图表类型: a page with the charts that suit the data,
//! and one with all the kinds. What they show is the chart itself, of the
//! file's own data.

use super::names::{family_name, kind_name, kind_use};
use super::tiles::ChartTiles;
use super::{
    ChartHost, ChartLook, Choice, MOST_TRIED, Purpose, fitting, lacks, put, series_color, size_of,
};
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use kernova_chart::combo::{PARTS, Part};
use kernova_chart::model::Kind;
use kernova_chart::recommend::recommend;
use kernova_chart::{Chart, ChartKind, Family};
use kernova_editor::chart_view::ChartSketch;
use neo_ui::{
    Button, Checkbox, Dialog, DialogFooter, HoverRow, RowSurface, Segmented, Select, SelectOption,
};
use std::rc::Rc;

/// How wide the dialog is, and what its edges take of that, in pixels.
const WIDTH: f32 = 960.0;
const EDGES: f32 = 48.0;
/// How wide the list beside the preview is.
const ADVISED: f32 = 212.0;
const FAMILIES: f32 = 152.0;
const GAP: f32 = 20.0;
/// The most series that are shown as another way to take the data: more
/// say nothing.
const MOST_TURNED: usize = 40;

/// Where the dialog opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Start {
    Recommended,
    Family(Family),
    /// At what the chart is now, for 更改图表类型.
    Now,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Recommended,
    All,
}

type Make = Rc<dyn Fn(&Choice, &App) -> Option<Chart>>;
/// Puts in what is chosen, and says whether the dialog is done with.
type Accept = Rc<dyn Fn(&mut Window, &mut App) -> bool>;
type EditPart = Rc<dyn Fn(&PartEdit, &mut Window, &mut App)>;

/// The dialog's content.
pub(super) struct ChartForm {
    make: Make,
    look: ChartLook,
    tiles: ChartTiles,
    can_turn: bool,
    /// The data as plain columns.
    plain: Chart,
    /// Whether it can be drawn at once, however many times.
    small: bool,
    recommended: Vec<ChartKind>,
    page: Page,
    advised: Option<ChartKind>,
    family: Family,
    choice: Choice,
    parts: Rc<[SelectOption<ChartKind>]>,
    /// The charts laid out so far.
    sketches: Vec<(Choice, Option<ChartSketch>)>,
    /// What 插入 does, for a double click.
    accept: Option<Accept>,
}

/// Opens the dialog, or says why there is nothing to draw.
pub(crate) fn open<H: ChartHost>(
    host: &mut H,
    purpose: Purpose,
    start: Start,
    window: &mut Window,
    cx: &mut Context<H>,
) {
    let columns = Choice::of(ChartKind::ColumnClustered);
    let Some(plain) = host.make_chart(purpose, &columns, cx) else {
        put(host, purpose, &columns, window, cx);
        return;
    };
    let now = (purpose == Purpose::Change)
        .then(|| host.chart_now(cx))
        .flatten();
    let make: Make = {
        let host = cx.entity().downgrade();
        Rc::new(move |choice, cx| host.upgrade()?.read(cx).make_chart(purpose, choice, cx))
    };
    let recommended = recommend(&plain.table());
    let choice = match (start, now) {
        (Start::Now, Some(now)) => now,
        (Start::Family(family), _) => Choice::of(first_of(family)),
        _ => columns,
    };
    let form = ChartForm {
        make,
        look: host.chart_look(purpose, cx),
        tiles: host.chart_menus().tiles.clone(),
        can_turn: host.can_turn(purpose),
        small: size_of(&plain) <= MOST_TRIED,
        page: match start {
            Start::Recommended if !recommended.is_empty() => Page::Recommended,
            _ => Page::All,
        },
        advised: recommended.first().copied(),
        recommended,
        family: choice.kind.family(),
        choice,
        parts: PARTS
            .iter()
            .map(|kind| SelectOption::new(*kind, kind_name(*kind)))
            .collect(),
        sketches: Vec::new(),
        accept: None,
        plain,
    };
    let form = cx.new(|_| form);
    let host = cx.entity().downgrade();
    let accept = {
        let form = form.clone();
        move |window: &mut Window, cx: &mut App| {
            let choice = form.read(cx).chosen();
            // What a kind still needs is said in place of its preview.
            let Ok(choice) = form.read(cx).fitting(&choice, cx) else {
                return false;
            };
            let _ = host.update(cx, |host, cx| {
                host.put_chart(purpose, &choice, window, cx);
            });
            true
        }
    };
    let accept: Accept = Rc::new(accept);
    form.update(cx, |form, _| form.accept_with(accept.clone()));
    Dialog::open(window, cx, move |dialog, _, cx| {
        let ready = {
            let form = form.read(cx);
            form.fitting(&form.chosen(), cx).is_ok()
        };
        let ok = accept.clone();
        let button = accept.clone();
        let (title, label) = match purpose {
            Purpose::Insert => ("插入图表", "插入"),
            Purpose::Change => ("更改图表类型", "更改"),
        };
        dialog
            .title(title)
            .width_fit(px(WIDTH))
            .child(form.clone())
            .on_ok(move |_, window, cx| ok(window, cx))
            .footer(
                DialogFooter::new().cancel("chart-cancel").child(
                    Button::new("chart-ok")
                        .primary()
                        .label(label)
                        // Enter takes what is chosen at once.
                        .autofocus(true)
                        .disabled(!ready)
                        .on_click(move |_, window, cx| {
                            if button(window, cx) {
                                window.close_dialog(cx);
                            }
                        }),
                ),
            )
    });
}

fn first_of(family: Family) -> ChartKind {
    let mut kinds = ChartKind::ALL.iter().copied();
    kinds
        .find(|kind| kind.family() == family)
        .unwrap_or(ChartKind::ColumnClustered)
}

impl ChartForm {
    /// What a press on 插入 puts in.
    fn chosen(&self) -> Choice {
        match (self.page, self.advised) {
            (Page::Recommended, Some(kind)) => Choice::of(kind),
            _ => self.choice.clone(),
        }
    }

    /// The choice as the data allows it, or what the kind needs, in words.
    fn fitting(&self, choice: &Choice, cx: &App) -> Result<Choice, &'static str> {
        let make = |choice: &Choice| (self.make)(choice, cx);
        fitting(choice, self.can_turn, &make).unwrap_or(Err("这里没有能画的数据。"))
    }

    /// The kind of a family to begin with: what suits the data most.
    fn best_of(&self, family: Family) -> ChartKind {
        let mut advised = self.recommended.iter().copied();
        advised
            .find(|kind| kind.family() == family)
            .unwrap_or(first_of(family))
    }

    /// How many points the longest series has.
    fn points(&self) -> usize {
        let series = self.plain.series();
        let points = series.map(|(_, one)| one.values.values.len());
        points.max().unwrap_or(0)
    }

    fn sketch(&mut self, choice: &Choice, window: &Window, cx: &App) -> Option<ChartSketch> {
        if let Some((_, made)) = self.sketches.iter().find(|(of, _)| of == choice) {
            return made.clone();
        }
        let made = (self.make)(choice, cx).map(|chart| self.look.sketch(&chart, window));
        // Few are looked at more than once.
        const KEPT: usize = 40;
        if self.sketches.len() >= KEPT {
            self.sketches.remove(0);
        }
        self.sketches.push((choice.clone(), made.clone()));
        made
    }

    /// A chart as it will be, as wide as is asked for.
    fn preview(
        &mut self,
        choice: &Choice,
        width: f32,
        window: &Window,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let (own_width, own_height) = self.look.size;
        let height = width * own_height / own_width.max(1.0);
        let frame = div().w(px(width)).h(px(height)).flex_none();
        let Some(sketch) = self.sketch(choice, window, cx) else {
            return frame;
        };
        let fonts = self.look.fonts.clone();
        frame.child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    let zoom = f32::from(bounds.size.width) / sketch.size().0;
                    window.with_content_mask(Some(ContentMask { bounds }), |window| {
                        sketch.paint(bounds.origin, zoom, &fonts, window, cx)
                    });
                },
            )
            .size_full(),
        )
    }

    fn accept_with(&mut self, accept: Accept) {
        self.accept = Some(accept);
    }

    /// A click chooses; a double click is 插入 as well.
    fn click(
        &mut self,
        event: &ClickEvent,
        choose: impl FnOnce(&mut Self),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        choose(self);
        cx.notify();
        if event.click_count() == 2
            && let Some(accept) = self.accept.clone()
        {
            // Not while this is being changed: it is read there.
            window.defer(cx, move |window, cx| {
                if accept(window, cx) {
                    window.close_dialog(cx);
                }
            });
        }
    }

    // ----- 推荐的图表 --------------------------------------------------------

    fn recommended_page(
        &mut self,
        (width, height): (f32, f32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        const CARD: f32 = ADVISED - 34.0;
        let kinds = self.recommended.clone();
        let mut cards = Vec::new();
        for kind in kinds {
            let chosen = self.advised == Some(kind);
            let choice = Choice::of(kind);
            let picture = match self.small {
                true => self.preview(&choice, CARD, window, cx).into_any_element(),
                false => {
                    let tile = self.tiles.tile(kind, &self.look.colors, window, cx);
                    h_flex()
                        .w(px(CARD))
                        .justify_center()
                        .child(tile)
                        .into_any_element()
                }
            };
            cards.push(
                chosen_look(
                    Button::new(("chart-advised", kind as usize))
                        .ghost()
                        .h_auto()
                        .p_1p5()
                        .accessibility_label(kind_name(kind))
                        .aria_selected(chosen),
                    chosen,
                    cx,
                )
                .child(
                    v_flex()
                        .gap_1()
                        .items_center()
                        .child(picture)
                        .child(div().text_xs().child(kind_name(kind))),
                )
                .on_click(cx.listener(
                    move |form, event: &ClickEvent, window, cx| {
                        form.click(event, |form| form.advised = Some(kind), window, cx)
                    },
                )),
            );
        }
        let list = v_flex()
            .id("chart-advised-list")
            .w(px(ADVISED))
            .h(px(height))
            .flex_none()
            .overflow_y_scroll()
            .gap_1p5()
            .pr_2()
            .children(cards);
        let right = width - ADVISED - GAP;
        let shown = self.advised.map(|kind| {
            let choice = Choice::of(kind);
            self.described(
                &choice,
                fitted(right, height - 76.0, self.look.size),
                window,
                cx,
            )
        });
        h_flex()
            .items_start()
            .gap(px(GAP))
            .child(list)
            .children(shown)
            .into_any_element()
    }

    /// A kind's name, the chart, and when to take it.
    fn described(
        &mut self,
        choice: &Choice,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        v_flex()
            .flex_1()
            .min_w_0()
            .gap_2p5()
            .child(heading(self.name_of(choice)))
            .child(edged(self.preview(choice, width, window, cx), cx))
            .child(self.note(choice, cx))
    }

    fn name_of(&self, choice: &Choice) -> &'static str {
        match choice.parts.is_empty() || self.known(choice).is_some() {
            true => kind_name(self.known(choice).unwrap_or(choice.kind)),
            false => "自定义组合",
        }
    }

    /// Which of the known kinds a choice comes to.
    fn known(&self, choice: &Choice) -> Option<ChartKind> {
        match choice.parts.is_empty() {
            true => Some(choice.kind),
            false => self.plain.combined(&choice.parts).kind(),
        }
    }

    /// When to take a kind.
    fn note(&self, choice: &Choice, cx: &App) -> Div {
        let text = match self.known(choice) {
            Some(kind) => kind_use(kind),
            None => "给每个系列挑一种画法；大小差得很远的放到次坐标轴上。",
        };
        div()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(text)
    }

    // ----- 所有图表 ------------------------------------------------------------

    fn all_page(
        &mut self,
        (width, height): (f32, f32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let families = Family::ALL.iter().map(|family| {
            let family = *family;
            let chosen = self.family == family;
            HoverRow::new(("chart-family", family as usize), window, cx)
                .surface(RowSurface::Page)
                .focusable()
                .h(px(28.0))
                .px_2()
                .gap_2()
                .aria_label(family_name(family))
                .child(
                    self.tiles
                        .small(first_of(family), &self.look.colors, window, cx),
                )
                .child(family_name(family))
                .selected(chosen)
                .on_click(cx.listener(move |form, _, _, cx| {
                    if form.family != family {
                        form.family = family;
                        form.choice = Choice::of(form.best_of(family));
                    }
                    cx.notify();
                }))
        });
        let list = v_flex()
            .id("chart-families")
            .w(px(FAMILIES))
            .h(px(height))
            .flex_none()
            .overflow_y_scroll()
            .children(families.collect::<Vec<_>>());
        let right = width - FAMILIES - GAP;
        let known = self.known(&self.choice);
        let kinds = ChartKind::ALL.iter().copied();
        let kinds = kinds.filter(|kind| kind.family() == self.family);
        let mut tiles = Vec::new();
        for kind in kinds.collect::<Vec<_>>() {
            let chosen = known == Some(kind);
            tiles.push(
                chosen_look(
                    Button::new(("chart-tile", kind as usize))
                        .ghost()
                        .h_auto()
                        .p_1()
                        .accessibility_label(kind_name(kind))
                        .aria_selected(chosen)
                        .tooltip(kind_name(kind)),
                    chosen,
                    cx,
                )
                .child(self.tiles.tile(kind, &self.look.colors, window, cx))
                .on_click(cx.listener(
                    move |form, event: &ClickEvent, window, cx| {
                        form.click(event, |form| form.choice = Choice::of(kind), window, cx)
                    },
                )),
            );
        }
        let choice = self.choice.clone();
        let room = height - 76.0 - 62.0;
        let fitting = self.fitting(&choice, cx);
        let can = fitting.is_ok();
        let shown = match (fitting, self.family) {
            (Err(wanted), _) => {
                let count = self.plain.series().count();
                let text = format!("{wanted}现在选中的数据有 {count} 个系列。");
                cannot(text, right, cx).into_any_element()
            }
            (Ok(_), Family::Combo) => self.combination(right, room, window, cx),
            (Ok(choice), _) => self.both_ways(&choice, right, room, window, cx),
        };
        h_flex()
            .items_start()
            .gap(px(GAP))
            .child(list)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2p5()
                    .child(h_flex().flex_wrap().gap_1().children(tiles))
                    .child(heading(self.name_of(&choice)))
                    .child(shown)
                    .children(can.then(|| self.note(&choice, cx))),
            )
            .into_any_element()
    }

    /// The chart with the columns as its series and with the rows, where
    /// both can be.
    fn both_ways(
        &mut self,
        choice: &Choice,
        width: f32,
        height: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let straight = Choice {
            turned: false,
            ..choice.clone()
        };
        let turned = Choice {
            turned: true,
            ..choice.clone()
        };
        let other = (self.can_turn && self.small)
            .then(|| (self.make)(&turned, cx))
            .flatten()
            .filter(|chart| (1..=MOST_TURNED).contains(&chart.series().count()));
        let one = (self.make)(&straight, cx);
        // Only ways the kind can take the data are shown, and the table
        // only turned where there is something to turn.
        let columns = |turned: bool| {
            (self.make)(
                &Choice {
                    turned,
                    ..Choice::of(ChartKind::ColumnClustered)
                },
                cx,
            )
        };
        let can = |turned: bool| {
            let plain = columns(turned);
            plain.is_some_and(|plain| lacks(choice, &plain).is_none())
        };
        let both = can(false) && can(true) && self.plain.series().count() + self.points() > 2;
        let (Some(other), Some(one), true) = (other, one, both) else {
            let width = fitted(width, height, self.look.size);
            return edged(self.preview(choice, width, window, cx), cx).into_any_element();
        };
        let half = fitted((width - GAP) / 2.0 - 14.0, height - 40.0, self.look.size);
        let mut ways = Vec::new();
        for (way, chart) in [(straight, one), (turned, other)] {
            let chosen = choice.turned == way.turned;
            let picture = self.preview(&way, half, window, cx);
            let said = series_said(&chart);
            ways.push(
                chosen_look(
                    Button::new(("chart-way", usize::from(way.turned)))
                        .ghost()
                        .h_auto()
                        .p_1p5()
                        .accessibility_label(said.clone())
                        .aria_selected(chosen),
                    chosen,
                    cx,
                )
                .child(
                    v_flex()
                        .w(px(half))
                        .gap_1()
                        .child(picture)
                        .child(div().text_xs().w_full().truncate().child(said)),
                )
                .on_click(cx.listener(
                    move |form, event: &ClickEvent, window, cx| {
                        let turned = way.turned;
                        form.click(event, |form| form.choice.turned = turned, window, cx)
                    },
                )),
            );
        }
        h_flex()
            .items_start()
            .gap_2()
            .children(ways)
            .into_any_element()
    }

    /// 自定义组合: the chart, and for each series how it is drawn and
    /// against which axis.
    fn combination(
        &mut self,
        width: f32,
        height: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        const TABLE: f32 = 330.0;
        let choice = self.choice.clone();
        let size = fitted((width - TABLE - GAP).max(200.0), height, self.look.size);
        let picture = edged(self.preview(&choice, size, window, cx), cx);
        let Some(chart) = (self.make)(&choice, cx) else {
            return picture.into_any_element();
        };
        let parts = chart.parts().unwrap_or_default();
        let names: Vec<SharedString> = chart
            .listed()
            .iter()
            .enumerate()
            .map(|(at, (_, series))| series_name(&series.name.text, at))
            .collect();
        let palette = self.look.colors.palette(false);
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let mut rows = Vec::new();
        for (at, (name, part)) in names.iter().zip(&parts).enumerate() {
            let color = series_color(&chart, at).resolved(&palette);
            let edit = part_edit(parts.clone(), at, cx);
            let axis = edit.clone();
            rows.push(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(crate::colours::swatch(color, border))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .child(name.clone()),
                    )
                    .child(
                        div().w(px(150.0)).flex_none().child(
                            Select::new(("chart-part", at), self.parts.clone())
                                .selected(Some(part.kind))
                                .accessibility_label(format!("{name}的图表类型"))
                                .on_change(move |kind: &ChartKind, window, cx| {
                                    edit(&PartEdit::Kind(*kind), window, cx)
                                }),
                        ),
                    )
                    .child(
                        div().w(px(56.0)).flex_none().flex().justify_center().child(
                            Checkbox::new(("chart-second", at))
                                .accessibility_label(format!("{name}用次坐标轴"))
                                .checked(part.second)
                                .on_click(move |on: &bool, window, cx| {
                                    axis(&PartEdit::Second(*on), window, cx)
                                }),
                        ),
                    ),
            );
        }
        let head = h_flex()
            .gap_2()
            .text_xs()
            .text_color(muted)
            .child(div().flex_1().child("系列"))
            .child(div().w(px(150.0)).child("图表类型"))
            .child(div().w(px(56.0)).text_center().child("次坐标轴"));
        let table = v_flex().w(px(TABLE)).flex_none().gap_2().child(head).child(
            v_flex()
                .id("chart-parts")
                .max_h(px((height - 24.0).max(80.0)))
                .overflow_y_scroll()
                .gap_1p5()
                .children(rows),
        );
        h_flex()
            .items_start()
            .gap(px(GAP))
            .child(picture)
            .child(table)
            .into_any_element()
    }
}

/// What is changed about one series of a combination.
#[derive(Clone, Copy)]
enum PartEdit {
    Kind(ChartKind),
    Second(bool),
}

/// Changes one series of a combination, the others staying as they are.
fn part_edit(parts: Vec<Part>, at: usize, cx: &Context<ChartForm>) -> EditPart {
    Rc::new(cx.listener(move |form, edit: &PartEdit, _, cx| {
        let mut parts = parts.clone();
        if let Some(part) = parts.get_mut(at) {
            match edit {
                PartEdit::Kind(kind) => part.kind = *kind,
                PartEdit::Second(second) => part.second = *second,
            }
        }
        form.choice.parts = parts;
        cx.notify();
    }))
}

fn series_name(name: &str, at: usize) -> SharedString {
    match name.trim().is_empty() {
        true => format!("系列 {}", at + 1).into(),
        false => name.to_owned().into(),
    }
}

/// What the series of a chart are: 3 个系列：一月、二月、三月.
fn series_said(chart: &Chart) -> SharedString {
    let names = chart.listed();
    let names: Vec<SharedString> = names
        .iter()
        .enumerate()
        .map(|(at, (_, series))| series_name(&series.name.text, at))
        .collect();
    let first_alone = chart.groups.iter().any(|group| match &group.kind {
        Kind::Pie(pie) => pie.hole <= 0.0,
        Kind::PieOfPie(_) => true,
        kind => kind.shows_one(),
    });
    if first_alone && names.len() > 1 {
        return format!("只画第一个系列：{}", names[0]).into();
    }
    let names: Vec<&str> = names.iter().map(|name| name.as_ref()).collect();
    format!("{} 个系列：{}", names.len(), names.join("、")).into()
}

/// How wide a chart can be in a room, keeping its proportions.
fn fitted(width: f32, height: f32, (own_width, own_height): (f32, f32)) -> f32 {
    let by_height = height * own_width / own_height.max(1.0);
    width.min(by_height).max(120.0).floor()
}

fn heading(text: &'static str) -> Div {
    div()
        .text_base()
        .font_weight(FontWeight::MEDIUM)
        .child(text)
}

/// Said in place of a preview: what the data lacks for a kind.
fn cannot(text: String, width: f32, cx: &App) -> Div {
    let theme = cx.theme();
    h_flex()
        .w(px(width))
        .h(px(180.0))
        .p_6()
        .items_center()
        .justify_center()
        .rounded(theme.radius)
        .bg(theme.muted)
        .text_sm()
        .child(text)
}

/// A preview with a hairline around it: a chart may have no edge.
fn edged(preview: impl IntoElement, cx: &App) -> Div {
    let edge = div().flex_none().border_1().border_color(cx.theme().border);
    h_flex().flex_none().child(edge.child(preview))
}

/// A card that is chosen has the accent's edge, not only a fill.
fn chosen_look(card: Button, chosen: bool, cx: &App) -> Button {
    let theme = cx.theme();
    card.border_2().map(|card| match chosen {
        true => card.selected(true).border_color(theme.primary),
        false => card.border_color(gpui_kit::transparent_black()),
    })
}

impl Render for ChartForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let width = WIDTH.min(f32::from(viewport.width) * 0.88) - EDGES;
        let height = (f32::from(viewport.height) - 330.0).clamp(260.0, 482.0);
        let page = match self.page {
            Page::Recommended => self.recommended_page((width, height), window, cx),
            Page::All => self.all_page((width, height), window, cx),
        };
        let any = !self.recommended.is_empty();
        v_flex()
            .pt_1()
            .gap_3()
            .children(any.then(|| {
                h_flex().child(
                    Segmented::new("chart-pages")
                        .trough()
                        .child("推荐的图表")
                        .child("所有图表")
                        .selected_index(match self.page {
                            Page::Recommended => 0,
                            Page::All => 1,
                        })
                        .on_click(cx.listener(|form, at: &usize, _, cx| {
                            form.page = match at {
                                0 => Page::Recommended,
                                _ => Page::All,
                            };
                            cx.notify();
                        })),
                )
            }))
            .child(div().h(px(height)).child(page))
    }
}
