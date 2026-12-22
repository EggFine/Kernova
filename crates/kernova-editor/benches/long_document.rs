//! How long a long document takes to open and each key takes to show, on
//! the platform's real text system and without a graphics card:
//!
//! ```sh
//! cargo bench -p kernova-editor --bench long_document
//! ```

#[path = "../tests/common/mod.rs"]
mod common;

use common::Long;
use gpui_kit::{Focusable, TestAppContext, TestDispatcher, VisualTestContext, px, size};
use kernova_document::{Document, Position};
use kernova_editor::Editor;
use kernova_editor::layout::DocumentLayout;
use std::time::{Duration, Instant};

/// Marks where the bench types, to find it by searching.
const MARK: &str = "※※";

fn main() {
    // `cargo test --benches` and clippy only need it to build.
    if std::env::args().any(|arg| arg == "--test") {
        return;
    }
    for (name, what) in [("report", Long::REPORT), ("dense", Long::DENSE)] {
        let doc = common::long_document(what);
        layout_only(name, &doc);
        in_a_window(name, doc);
    }
}

/// The layout by itself: the whole document, and after one more character
/// in its middle.
fn layout_only(name: &str, doc: &Document) {
    let (text_system, fonts) = common::text_system();
    let start = Instant::now();
    let mut layout = DocumentLayout::new(doc, &fonts, &text_system);
    let first = start.elapsed();
    let pages = layout.page_count();
    let characters: usize = doc
        .paragraphs()
        .map(|(_, paragraph)| paragraph.text().chars().count())
        .sum();
    println!(
        "{name}: {pages} pages, {} paragraphs, {characters} characters",
        doc.blocks().len()
    );
    println!("{name}: layout of everything {:>8.2} ms", ms(first));
    let mut doc = doc.clone();
    let mut times = Vec::new();
    let mut most = 0;
    for _ in 0..60 {
        let at = middle(&doc);
        let (_, transaction) = doc
            .edit(Default::default(), |tx| tx.insert_text(at, "字"))
            .expect("the middle takes text");
        let start = Instant::now();
        let relaid = layout.update(&doc, &fonts, &text_system, &transaction.changes(&doc));
        times.push(start.elapsed());
        most = most.max(relaid.pages);
    }
    println!("{name}: pages filled again after a character: at most {most}");
    report(name, "layout after a character", times);
    // The most an edit can move: every page, as when a line more on a page
    // pushes one off each page after it.
    let times = (0..20)
        .map(|round| {
            let mut page = *doc.page();
            page.margins.bottom += if round % 2 == 0 { 1.0 } else { -1.0 };
            let (_, transaction) = doc
                .edit(Default::default(), |tx| tx.set_page(page))
                .expect("a page can have another margin");
            let start = Instant::now();
            layout.update(&doc, &fonts, &text_system, &transaction.changes(&doc));
            start.elapsed()
        })
        .collect();
    report(name, "filling every page again", times);
}

/// Everything between a key and its frame, but the graphics card.
fn in_a_window(name: &str, doc: Document) {
    let mut cx = TestAppContext::build_with_text_system(
        TestDispatcher::new(0),
        None,
        gpui_kit::platform::current_text_system(),
    );
    cx.update(|cx| {
        gpui_kit::init(cx);
        kernova_editor::init(cx);
    });
    let mut doc = doc;
    let at = middle(&doc);
    doc.edit(Default::default(), |tx| tx.insert_text(at, MARK))
        .expect("the middle takes text");
    let start = Instant::now();
    let (editor, cx) = cx.add_window_view(|_, cx| Editor::new(doc, cx));
    cx.simulate_resize(size(px(1200.), px(900.)));
    cx.update(|window, cx| window.focus(&editor.focus_handle(cx), cx));
    cx.run_until_parked();
    println!(
        "{name}: open to the first frame {:>7.2} ms",
        ms(start.elapsed())
    );

    let timed = |cx: &mut VisualTestContext,
                 what: &str,
                 count: usize,
                 key: &mut dyn FnMut(&mut VisualTestContext)| {
        let mut times = Vec::new();
        for _ in 0..count {
            let start = Instant::now();
            key(cx);
            cx.run_until_parked();
            times.push(start.elapsed());
        }
        report(name, what, times);
    };
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            editor.set_search(MARK, true, cx);
            assert!(editor.select_next_match(window, cx));
            editor.set_search("", true, cx);
        })
    });
    cx.simulate_keystrokes("right");
    cx.run_until_parked();
    timed(cx, "type a character", 200, &mut |cx| {
        cx.update(|window, cx| editor.update(cx, |editor, cx| editor.insert("字", window, cx)))
    });
    cx.update(|_, cx| editor.update(cx, |editor, cx| editor.set_search("的", false, cx)));
    timed(cx, "type while finding", 60, &mut |cx| {
        cx.update(|window, cx| editor.update(cx, |editor, cx| editor.insert("字", window, cx)))
    });
    cx.update(|_, cx| editor.update(cx, |editor, cx| editor.set_search("", false, cx)));
    timed(cx, "Backspace", 60, &mut |cx| {
        cx.simulate_keystrokes("backspace")
    });
    timed(cx, "Enter", 20, &mut |cx| cx.simulate_keystrokes("enter"));
    timed(cx, "undo", 20, &mut |cx| cx.simulate_keystrokes("ctrl-z"));
    timed(cx, "arrow down", 60, &mut |cx| {
        cx.simulate_keystrokes("down")
    });
    timed(cx, "zoom", 4, &mut |cx| {
        cx.update(|_, cx| {
            editor.update(cx, |editor, cx| {
                let zoom = if editor.zoom() > 1.05 { 1.0 } else { 1.2 };
                editor.set_zoom(zoom, cx)
            })
        })
    });
    cx.update(|_, cx| editor.update(cx, |editor, cx| editor.set_search("的", false, cx)));
    timed(cx, "next match", 20, &mut |cx| {
        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                assert!(editor.select_next_match(window, cx))
            })
        })
    });
    cx.update(|_, cx| editor.update(cx, |editor, cx| editor.set_search("", false, cx)));
    cx.simulate_keystrokes("ctrl-a");
    timed(cx, "scroll with all selected", 20, &mut |cx| {
        cx.update(|_, cx| editor.update(cx, |_, cx| cx.notify()))
    });
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    cx.simulate_keystrokes("right");
    timed(cx, "type for a screen reader", 60, &mut |cx| {
        cx.update(|window, cx| editor.update(cx, |editor, cx| editor.insert("字", window, cx)))
    });
}

/// The start of the paragraph of plain text nearest the middle.
fn middle(doc: &Document) -> Position {
    let half = doc.blocks().len() / 2;
    let (id, _) = doc
        .paragraphs()
        .skip(half)
        .find(|(_, p)| p.cell.is_none() && p.list.is_none() && p.len() > 120)
        .expect("a long document has body text");
    Position::new(id, 0)
}

fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

fn report(name: &str, what: &str, mut times: Vec<Duration>) {
    times.sort();
    let at = |part: f64| ms(times[((times.len() - 1) as f64 * part) as usize]);
    println!(
        "{name}: {what:<26} median {:>7.2} ms, 95% {:>7.2} ms, worst {:>7.2} ms",
        at(0.5),
        at(0.95),
        at(1.0)
    );
}
