//! Objects over a sheet, handled as a person handles them: picked, dragged,
//! pulled and turned, copied from one workbook to another, and cut to the
//! part of the grid their cells are in.

use super::super::WorkbookWindow;
use super::super::grid::SheetGrid;
use super::super::tests::{command, go_to, open_book, press, settle, shown};
use crate::frame_edit::Pt;
use gpui_kit::base::ScrollbarMode;
use gpui_kit::component::Theme;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Entity, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, TestAppContext, WindowOptions, px,
};
use kernova_chart::ChartKind;
use kernova_sheet::{
    Anchor, CellRange, CellRef, Corner, EMU_PER_PIXEL, Geometry, Object, ObjectId, ObjectKind,
    Origin, SheetShape, Workbook,
};

const PX: i64 = EMU_PER_PIXEL;

fn over(from: &str, to: &str) -> Anchor {
    let corner = |cell: &str| Corner {
        cell: cell.parse().unwrap(),
        x: 0,
        y: 0,
    };
    Anchor::Cells {
        from: corner(from),
        to: corner(to),
    }
}

/// A table with a chart over D3:G12, an arrow over I3:J6 and a rectangle
/// over I10:J13, the first row and column frozen.
fn sample() -> (Workbook, [ObjectId; 3]) {
    let mut book = Workbook::new();
    let sheet = book.active();
    book.edit(Origin::User, |tx| {
        for (cell, text) in [
            ("B1", "销量"),
            ("A2", "一月"),
            ("B2", "12"),
            ("A3", "二月"),
            ("B3", "30"),
        ] {
            tx.set_input(sheet, cell.parse().unwrap(), text)?;
        }
        tx.freeze(sheet, Some(CellRef::new(1, 1)))
    })
    .unwrap();
    let range: CellRange = "A1:B3".parse().unwrap();
    let kind = ChartKind::ColumnClustered;
    let of = book.chart_range(sheet, range, kind).unwrap();
    let chart = book.new_chart(&of, kind, 9.0).unwrap();
    let shape = |preset: &str| {
        let geometry = Geometry {
            preset: preset.into(),
            ..Geometry::default()
        };
        ObjectKind::Shape(Box::new(SheetShape {
            geometry,
            ..SheetShape::default()
        }))
    };
    let (ids, _) = book
        .edit(Origin::User, |tx| {
            let chart = ObjectKind::Chart(Box::new(chart));
            Ok([
                tx.add_object(sheet, Object::new("", over("D3", "H13"), chart))?,
                tx.add_object(
                    sheet,
                    Object::new("", over("I3", "K7"), shape("rightArrow")),
                )?,
                tx.add_object(sheet, Object::new("", over("I10", "K14"), shape("rect")))?,
            ])
        })
        .unwrap();
    (book, ids)
}

struct Test {
    window: AnyWindowHandle,
    book: Entity<WorkbookWindow>,
}

impl Test {
    async fn open(workbook: Workbook, cx: &mut TestAppContext) -> Self {
        let (window, book) = open_book(cx).await;
        cx.update_window(window, |_, _, cx| {
            book.update(cx, |book, cx| {
                book.objects.reset();
                book.grid.update(cx, |grid, cx| {
                    *grid.delegate_mut() = SheetGrid::new(workbook);
                    SheetGrid::push_shape(grid, cx);
                    grid.refresh(cx);
                });
                cx.notify();
            })
        })
        .unwrap();
        settle(window, cx);
        Test { window, book }
    }

    /// Where a place of the sheet, in pixels, is on the screen, as the pane
    /// that shows it has it.
    fn at(&self, x: f64, y: f64, cx: &mut TestAppContext) -> Point<Pixels> {
        cx.update(|cx| {
            let panes = self.book.read(cx).objects.panes.borrow().clone();
            panes
                .iter()
                .map(|pane| {
                    (
                        pane,
                        pane.view.screen(Pt::new(x - pane.base.x, y - pane.base.y)),
                    )
                })
                .find(|(pane, at)| pane.clip.contains(at))
                .unwrap_or_else(|| panic!("({x}, {y}) is out of view"))
                .1
        })
    }

    /// Presses at the first of `through`, goes along it and lets go.
    fn drag(&self, through: &[Point<Pixels>], modifiers: Modifiers, cx: &mut TestAppContext) {
        let (from, to) = (through[0], through[through.len() - 1]);
        let mut send = |input: PlatformInput| {
            cx.update_window(self.window, |_, window, cx| {
                window.dispatch_event(input, cx);
                window.render_frame(cx);
            })
            .unwrap();
            cx.run_until_parked();
        };
        send(PlatformInput::MouseMove(MouseMoveEvent {
            position: from,
            modifiers,
            ..Default::default()
        }));
        send(PlatformInput::MouseDown(MouseDownEvent {
            position: from,
            modifiers,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }));
        for position in &through[1..] {
            send(PlatformInput::MouseMove(MouseMoveEvent {
                position: *position,
                modifiers,
                pressed_button: Some(MouseButton::Left),
            }));
        }
        send(PlatformInput::MouseUp(MouseUpEvent {
            position: to,
            modifiers,
            button: MouseButton::Left,
            click_count: 1,
        }));
        settle(self.window, cx);
    }

    /// Drags from one place of the sheet to another.
    fn move_from(
        &self,
        from: (f64, f64),
        to: (f64, f64),
        modifiers: Modifiers,
        cx: &mut TestAppContext,
    ) {
        let from = self.at(from.0, from.1, cx);
        let to = self.at(to.0, to.1, cx);
        self.drag(&[from, from + (to - from) / 2.0, to], modifiers, cx);
    }

    fn click(&self, x: f64, y: f64, modifiers: Modifiers, cx: &mut TestAppContext) {
        let at = self.at(x, y, cx);
        self.drag(&[at], modifiers, cx);
    }

    fn chosen(&self, cx: &mut TestAppContext) -> Vec<ObjectId> {
        cx.update(|cx| self.book.read(cx).chosen_objects(cx))
    }

    /// An object's left, top, width and height, in pixels.
    fn frame(&self, id: ObjectId, cx: &mut TestAppContext) -> (i64, i64, i64, i64) {
        cx.update(|cx| {
            let sheet = self.book.read(cx).sheet_grid(cx).current_sheet();
            let frame = sheet.object_frame(sheet.object(id).expect("on the sheet"));
            let px = |emu: i64| (emu + PX / 2).div_euclid(PX);
            (px(frame.x), px(frame.y), px(frame.width), px(frame.height))
        })
    }

    fn count(&self, cx: &mut TestAppContext) -> usize {
        cx.update(|cx| {
            let sheet = self.book.read(cx).sheet_grid(cx).current_sheet();
            sheet.objects().len()
        })
    }

    fn active(&self, cx: &mut TestAppContext) -> String {
        cx.update(|cx| self.book.read(cx).active_cell(cx))
    }
}

fn plain() -> Modifiers {
    Modifiers::default()
}

/// Ctrl, or Cmd on macOS.
fn ctrl(cx: &mut TestAppContext) -> Modifiers {
    cx.update(|cx| Modifiers::secondary_key(cx))
}

// Columns are 64 pixels wide and rows 20 tall: the chart is over (192, 40)
// to (448, 240), the arrow over (512, 40) to (640, 120) and the rectangle
// over (512, 180) to (640, 260).

#[gpui_kit::test]
async fn a_click_picks_an_object_and_gives_it_the_keys(cx: &mut TestAppContext) {
    let (book, [chart, arrow, rect]) = sample();
    let test = Test::open(book, cx).await;
    go_to(test.window, &test.book, "B2", cx);

    test.click(300.0, 100.0, plain(), cx);
    assert_eq!(test.chosen(cx), [chart]);
    press(test.window, "right", cx);
    press(test.window, "ctrl-down", cx);
    assert_eq!(test.frame(chart, cx), (200, 41, 256, 200));
    assert_eq!(test.active(cx), "B2", "the cells keep their selection");
    press(test.window, "ctrl-z", cx);
    press(test.window, "ctrl-z", cx);
    assert_eq!(test.frame(chart, cx), (192, 40, 256, 200));
    assert_eq!(test.chosen(cx), [chart], "undo leaves it selected");

    // Shift adds one and takes one away; Tab goes on to the next.
    test.click(570.0, 220.0, Modifiers::shift(), cx);
    assert_eq!(test.chosen(cx), [chart, rect]);
    test.click(300.0, 100.0, Modifiers::shift(), cx);
    assert_eq!(test.chosen(cx), [rect]);
    press(test.window, "tab", cx);
    assert_eq!(test.chosen(cx), [chart]);
    press(test.window, "shift-tab", cx);
    assert_eq!(test.chosen(cx), [rect]);
    press(test.window, "ctrl-a", cx);
    assert_eq!(test.chosen(cx), [chart, arrow, rect]);

    // Esc gives the keys back to the cells, and so does a click on one.
    press(test.window, "escape", cx);
    assert!(test.chosen(cx).is_empty());
    press(test.window, "right", cx);
    assert_eq!(test.active(cx), "C2");
    test.click(570.0, 220.0, plain(), cx);
    test.click(100.0, 170.0, plain(), cx);
    assert!(test.chosen(cx).is_empty());
    assert_eq!(test.active(cx), "B9");

    test.click(570.0, 220.0, plain(), cx);
    press(test.window, "delete", cx);
    assert_eq!(test.count(cx), 2);
    press(test.window, "delete", cx);
    assert_eq!(test.count(cx), 2, "the cells have the keys again");
}

#[gpui_kit::test]
async fn a_drag_moves_objects_and_their_handles_resize_them(cx: &mut TestAppContext) {
    let (book, [chart, arrow, rect]) = sample();
    let test = Test::open(book, cx).await;
    test.move_from((300.0, 100.0), (330.0, 145.0), plain(), cx);
    assert_eq!(test.frame(chart, cx), (222, 85, 256, 200));
    // Shift keeps to one way, and Alt lines it up with the cells.
    test.move_from((300.0, 100.0), (280.0, 105.0), Modifiers::shift(), cx);
    assert_eq!(test.frame(chart, cx), (202, 85, 256, 200));
    test.move_from((300.0, 100.0), (300.0, 103.0), plain(), cx);
    test.move_from((300.0, 100.0), (310.0, 105.0), Modifiers::alt(), cx);
    assert_eq!(test.frame(chart, cx), (192, 100, 256, 200));
    // Nothing goes past the sheet's edges.
    test.move_from((300.0, 150.0), (70.0, 25.0), plain(), cx);
    test.move_from((200.0, 100.0), (66.0, 22.0), plain(), cx);
    assert_eq!(test.frame(chart, cx), (0, 0, 256, 200));

    let held = ctrl(cx);
    // The corner of the rectangle, and its right side with Alt.
    test.click(570.0, 220.0, plain(), cx);
    test.move_from((640.0, 260.0), (650.0, 290.0), plain(), cx);
    assert_eq!(test.frame(rect, cx), (512, 180, 138, 110));
    test.move_from((650.0, 235.0), (690.0, 235.0), Modifiers::alt(), cx);
    assert_eq!(test.frame(rect, cx), (512, 180, 192, 110));
    test.move_from((704.0, 290.0), (736.0, 300.0), held, cx);
    assert_eq!(test.frame(rect, cx), (480, 170, 256, 130));

    // A shape turns by its round handle, which a chart does not have.
    test.click(540.0, 80.0, plain(), cx);
    assert_eq!(test.chosen(cx), [arrow]);
    test.move_from((576.0, 24.0), (700.0, 80.0), plain(), cx);
    let turned = cx.update(|cx| {
        let sheet = test.book.read(cx).sheet_grid(cx).current_sheet();
        sheet.object(arrow).unwrap().rotation
    });
    assert!((turned - 90.0).abs() < 1.0, "{turned}");
    assert_eq!(test.frame(arrow, cx), (512, 40, 128, 80));

    // Esc in the middle of a drag leaves everything where it was.
    let before = test.frame(rect, cx);
    let (from, to) = (test.at(600.0, 240.0, cx), test.at(620.0, 260.0, cx));
    cx.update_window(test.window, |_, window, cx| {
        test.book.update(cx, |book, cx| {
            let down = MouseDownEvent {
                position: from,
                ..Default::default()
            };
            assert!(book.object_down(&down, window, cx));
            let to = MouseMoveEvent {
                position: to,
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            };
            book.object_move(&to, window, cx);
            assert!(book.objects.preview.is_some());
        })
    })
    .unwrap();
    press(test.window, "escape", cx);
    assert_eq!(test.frame(rect, cx), before);
    assert_eq!(test.chosen(cx), [rect]);
}

#[gpui_kit::test]
async fn copies_go_to_the_cell_selected_beside_themselves_and_to_other_books(
    cx: &mut TestAppContext,
) {
    let (book, [chart, ..]) = sample();
    let test = Test::open(book, cx).await;
    let held = ctrl(cx);
    // Ctrl leaves the object where it is and drags a copy off.
    test.move_from((300.0, 100.0), (310.0, 320.0), held, cx);
    assert_eq!(test.count(cx), 4);
    assert_eq!(test.frame(chart, cx), (192, 40, 256, 200));
    let copy = test.chosen(cx)[0];
    assert_ne!(copy, chart);
    assert_eq!(test.frame(copy, cx), (202, 260, 256, 200));
    press(test.window, "delete", cx);

    test.click(300.0, 100.0, plain(), cx);
    press(test.window, "ctrl-c", cx);
    press(test.window, "ctrl-v", cx);
    press(test.window, "ctrl-v", cx);
    let second = test.chosen(cx)[0];
    assert_eq!(test.frame(second, cx), (224, 72, 256, 200));
    go_to(test.window, &test.book, "B6", cx);
    test.click(100.0, 110.0, plain(), cx);
    press(test.window, "ctrl-v", cx);
    let pasted = test.chosen(cx)[0];
    assert_eq!(test.frame(pasted, cx), (64, 100, 256, 200));
    assert_eq!(shown(&test.book, "B6", cx), "", "no name went into a cell");
    let named = cx.update(|cx| {
        let sheet = test.book.read(cx).sheet_grid(cx).current_sheet();
        let objects = sheet.objects();
        let names = objects.iter().map(|object| object.name.clone());
        names.collect::<std::collections::HashSet<_>>().len()
    });
    assert_eq!(named, test.count(cx), "each has a name of its own");

    // Another workbook does not have the cells: the chart keeps its values.
    let (other, there) = cx
        .update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| WorkbookWindow::new(window, cx))
            })
        })
        .await
        .unwrap();
    settle(other, cx);
    press(other, "ctrl-v", cx);
    cx.update(|cx| {
        let grid = there.read(cx).sheet_grid(cx);
        let objects = grid.current_sheet().objects();
        assert_eq!(objects.len(), 1);
        let chart = grid.workbook.chart(objects[0].id).unwrap();
        let series = &chart.groups[0].series[0];
        assert_eq!(series.name.text, "销量");
        assert_eq!(series.values.values, [Some(12.0), Some(30.0)]);
        assert_eq!(series.values.source, "");
    });
}

#[gpui_kit::test]
async fn objects_keep_clear_of_the_headers_the_freeze_and_the_scroll_bars(cx: &mut TestAppContext) {
    let (book, _) = sample();
    let test = Test::open(book, cx).await;
    // Bars that come and go, on every system.
    cx.update(|cx| Theme::set_scrollbar_mode(ScrollbarMode::Hover, cx));
    settle(test.window, cx);
    let read = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let book = test.book.read(cx);
            let grid = book.grid.read(cx);
            let cell = |a1: &str| {
                let at: CellRef = a1.parse().unwrap();
                grid.cell_bounds(super::super::grid::to_cell(at)).unwrap()
            };
            let panes = book.objects.panes.borrow().clone();
            (panes, cell("A1"), book.sheet_bounds.get())
        })
    };
    let check = |bars: f32, cx: &mut TestAppContext| {
        let (panes, first, area) = read(cx);
        assert_eq!(panes.len(), 4);
        let near = |a: Pixels, b: Pixels| (f32::from(a) - f32::from(b)).abs() < 0.1;
        let (corner, free) = (panes[0].clip, panes[3].clip);
        assert!(near(corner.left(), first.left()) && near(corner.top(), first.top()));
        // The line between them is left alone, on the frozen side.
        assert!(near(corner.right(), first.right() - px(1.0)));
        assert!(near(corner.bottom(), first.bottom() - px(1.0)));
        assert!(near(free.left(), first.right()) && near(free.top(), first.bottom()));
        assert!(near(free.right(), area.right() - px(bars)));
        assert!(near(free.bottom(), area.bottom() - px(bars)));
        for pane in &panes {
            assert!(pane.clip.size.width > px(0.0) && pane.clip.size.height > px(0.0));
        }
    };
    check(0.0, cx);
    let scroll_to = |a1: &str, cx: &mut TestAppContext| {
        let at: CellRef = a1.parse().unwrap();
        cx.update(|cx| {
            let grid = test.book.read(cx).grid.clone();
            grid.update(cx, |grid, cx| {
                grid.scroll_to(super::super::grid::to_cell(at), cx)
            })
        });
        settle(test.window, cx);
    };
    scroll_to("Z40", cx);
    check(16.0, cx);
    // Once the bars have gone the objects go up to the edge again.
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(5));
    settle(test.window, cx);
    check(0.0, cx);
    // A million rows down, every pixel is still where the grid has it.
    scroll_to("XFC1048570", cx);
    check(16.0, cx);
    let far: CellRef = "XFC1048570".parse().unwrap();
    let (x, y) = (
        f64::from(far.col) * 64.0 + 5.0,
        f64::from(far.row) * 20.0 + 3.0,
    );
    let at = test.at(x, y, cx);
    let cell = cx.update(|cx| {
        let grid = test.book.read(cx).grid.read(cx);
        grid.cell_bounds(super::super::grid::to_cell(far)).unwrap()
    });
    let into = at - cell.origin;
    assert!((f32::from(into.x) - 5.0).abs() < 0.1 && (f32::from(into.y) - 3.0).abs() < 0.1);

    // Bars that are always there, as on Windows, always have their room.
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(5));
    cx.update(|cx| Theme::set_scrollbar_mode(ScrollbarMode::Always, cx));
    settle(test.window, cx);
    check(16.0, cx);
}

#[gpui_kit::test]
async fn a_chart_goes_with_its_cells_and_shows_what_they_hold(cx: &mut TestAppContext) {
    let (book, [chart, ..]) = sample();
    let test = Test::open(book, cx).await;
    go_to(test.window, &test.book, "A2", cx);
    command(test.window, &test.book, cx, |book, window, cx| {
        book.shift_lines(super::super::lines::Axis::Rows, true, window, cx)
    });
    assert_eq!(test.frame(chart, cx), (192, 60, 256, 200));
    go_to(test.window, &test.book, "B3", cx);
    super::super::tests::type_cell(test.window, "99", cx);
    cx.update(|cx| {
        let grid = test.book.read(cx).sheet_grid(cx);
        let chart = grid.workbook.chart(chart).unwrap();
        let values = &chart.groups[0].series[0].values;
        assert_eq!(values.values, [Some(99.0), Some(30.0)]);
        assert_eq!(values.source, "Sheet1!$B$3:$B$4");
    });
}
