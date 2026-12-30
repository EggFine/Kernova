use super::{Loaded, Workspace, load};
use crate::{
    state::StateStore,
    workspace::ribbon::tests::{open, press, settle},
};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, TestAppContext};
use std::fs;
const YAML: &str = "\u{feff}services:\r\n  api:\n    environment:\r      PORT: \"8080\"  # local\r\n      CODE: \"00123\"  ";
pub(super) async fn config(
    cx: &mut TestAppContext,
) -> (tempfile::TempDir, AnyWindowHandle, Entity<Workspace>) {
    let dir = tempfile::tempdir().unwrap();
    cx.update(|cx| cx.set_global(StateStore::at(Some(dir.path().join("state.json")))));
    let path = dir.path().join("中文.yaml");
    fs::write(&path, YAML).unwrap();
    let (window, view) = open(1120., cx).await;
    cx.update_window(window, |_, w, cx| {
        view.update(cx, |s, cx| s.open_path(path, w, cx))
    })
    .unwrap();
    settle(window, cx);
    (dir, window, view)
}
#[gpui_kit::test]
async fn yaml_control_undo_save_and_reopen(cx: &mut TestAppContext) {
    let (dir, window, view) = config(cx).await;
    let path = dir.path().join("中文.yaml");
    press(window, "ctrl-s", cx);
    assert_eq!(fs::read_to_string(&path).unwrap(), YAML);
    let id = cx.read(|cx| {
        view.read(cx)
            .text
            .as_ref()
            .unwrap()
            .tools
            .index
            .as_ref()
            .unwrap()
            .find("/services/api/environment/PORT")
            .unwrap()
    });
    cx.update_window(window, |_, w, cx| w.click(("entry", id), cx))
        .unwrap();
    settle(window, cx);
    cx.update_window(window, |_, w, cx| {
        let t = view.read(cx).text.as_ref().unwrap();
        assert_eq!(t.value.read(cx).value(), "8080");
        t.value
            .clone()
            .update(cx, |e, cx| e.set_value("8081", w, cx));
    })
    .unwrap();
    settle(window, cx);
    cx.update_window(window, |_, w, cx| w.click("apply-value", cx))
        .unwrap();
    settle(window, cx);
    assert!(cx.read(|cx| view.read(cx).modified(cx)));
    press(window, "ctrl-z", cx);
    assert!(!cx.read(|cx| view.read(cx).modified(cx)));
    press(window, "ctrl-y", cx);
    press(window, "ctrl-s", cx);
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        YAML.replace("8080", "8081")
    );
    let Loaded::Raw(raw) = load(&path, false, None, 0).unwrap() else {
        panic!()
    };
    assert!(raw.original.text.contains("\"8081\"  # local"));
}
#[gpui_kit::test]
async fn stale_snapshot_and_conflict(cx: &mut TestAppContext) {
    let (dir, w, view) = config(cx).await;
    let path = dir.path().join("中文.yaml");
    let (snapshot, stamp) = cx.read(|cx| {
        let s = view.read(cx);
        let t = s.text.as_ref().unwrap();
        (
            t.snapshot(s.markdown.as_ref().unwrap(), cx),
            s.file.as_ref().unwrap().stamp.clone().unwrap(),
        )
    });
    cx.update_window(w, |_, win, cx| {
        view.update(cx, |s, cx| {
            s.edit_text(vec![(0..0, "# later\n".into())], win, cx)
        })
    })
    .unwrap();
    settle(w, cx);
    let binary = dir.path().join("keep.docx");
    fs::write(&binary, b"original").unwrap();
    cx.read(|cx| {
        let s = view.read(cx);
        let current = s
            .text
            .as_ref()
            .unwrap()
            .snapshot(s.markdown.as_ref().unwrap(), cx);
        assert!(current.write(&binary, None).is_err());
    });
    assert_eq!(fs::read(binary).unwrap(), b"original");
    let (_, base) = snapshot.write(&path, Some(&stamp)).unwrap();
    view.update(cx, |s, cx| s.text_saved(base, cx));
    assert!(cx.read(|cx| view.read(cx).modified(cx)));
    fs::write(&path, YAML.replace("8080", "9090")).unwrap();
    assert!(stamp.is_outdated(&path));
    press(w, "ctrl-s", cx);
    assert!(fs::read_to_string(path).unwrap().contains("9090"));
}

#[gpui_kit::test]
async fn read_only_and_reopen_as_chinese(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("中文.ini");
    let bytes = kernova_text::Encoding::Gbk
        .encode("中文=测试\r\n", false)
        .unwrap();
    fs::write(&path, &bytes).unwrap();
    let (w, workspace) = open(890., cx).await;
    cx.update_window(w, |_, w, cx| {
        workspace.update(cx, |s, cx| s.open_path(path.clone(), w, cx))
    })
    .unwrap();
    settle(w, cx);
    assert!(cx.read(|cx| workspace.read(cx).text.as_ref().unwrap().readonly()));
    cx.update_window(w, |_, w, cx| {
        workspace.update(cx, |s, cx| {
            s.reload_text(Some(kernova_text::Encoding::Gbk), 0, w, cx)
        })
    })
    .unwrap();
    settle(w, cx);
    assert!(!cx.read(|cx| workspace.read(cx).text.as_ref().unwrap().readonly()));
    press(w, "ctrl-s", cx);
    assert_eq!(fs::read(&path).unwrap(), bytes);
}
#[gpui_kit::test]
async fn mirror_writes_go_through_primary_history(cx: &mut TestAppContext) {
    let (_dir, w, view) = config(cx).await;
    cx.update_window(w, |_, w, cx| {
        view.update(cx, |s, cx| s.split_text(None, w, cx))
    })
    .unwrap();
    settle(w, cx);
    let (primary, other) = cx.read(|cx| {
        let s = view.read(cx);
        let p = s.project.as_ref().unwrap();
        (
            s.markdown.as_ref().unwrap().input.clone(),
            p.split.as_ref().unwrap().editor.clone(),
        )
    });
    cx.update_window(w, |_, w, cx| {
        other.update(cx, |e, cx| e.replace_ranges([(0..0, "# other\n")], w, cx))
    })
    .unwrap();
    settle(w, cx);
    assert!(cx.read(|cx| primary.read(cx).value().starts_with("# other")));
    cx.update_window(w, |_, w, cx| {
        view.update(cx, |s, cx| s.markdown_history(true, w, cx))
    })
    .unwrap();
    settle(w, cx);
    assert_eq!(
        cx.read(|cx| other.read(cx).value()),
        cx.read(|cx| primary.read(cx).value())
    );
    assert!(!cx.read(|cx| view.read(cx).modified(cx)));
}
#[test]
fn workbook_export_does_not_parse_data_as_formulas_or_dates() {
    use kernova_sheet::CellRef;
    let values = ["00123", "2026-12-29", "=1+1", "9007199254740993"];
    let workbook = super::data::workbook_copy(vec![values.map(str::to_owned).to_vec()]);
    use kernova_format::workbook::{self, WorkbookFormat};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("数据副本.xlsx");
    workbook::save(&path, WorkbookFormat::Xlsx, &workbook).unwrap();
    let workbook = workbook::open(&path).unwrap().1.workbook;
    for (i, s) in values.iter().enumerate() {
        let at = CellRef::new(0, i as u32);
        assert_eq!(workbook.display(workbook.active(), at), *s);
    }
}

#[gpui_kit::test]
async fn source_shortcuts_are_local_to_the_raw_editor(cx: &mut TestAppContext) {
    let (_dir, window, view) = config(cx).await;
    let editor = cx.read(|cx| view.read(cx).markdown.as_ref().unwrap().input.clone());
    let port = cx.read(|cx| editor.read(cx).value().find("PORT").unwrap());
    editor.update(cx, |e, cx| e.set_selected_range(port..port, cx));
    settle(window, cx);
    press(window, "ctrl-f2", cx);
    editor.update(cx, |e, cx| e.set_selected_range(0..0, cx));
    settle(window, cx);
    press(window, "f2", cx);
    assert_eq!(cx.read(|cx| editor.read(cx).cursor_position().line), 3);
    press(window, "ctrl-g", cx);
    cx.update_window(window, |_, w, cx| {
        let field = view.read(cx).text.as_ref().unwrap().query.clone();
        field.update(cx, |f, cx| f.set_value("2:3", w, cx))
    })
    .unwrap();
    press(window, "enter", cx);
    let at = cx.read(|cx| editor.read(cx).cursor_position());
    assert_eq!((at.line, at.character), (1, 2));
    assert!(!cx.read(|cx| view.read(cx).modified(cx)));
}

#[gpui_kit::test]
async fn privacy_and_unknown_extensions(cx: &mut TestAppContext) {
    let (dir, w, view) = config(cx).await;
    for (name, private) in [(".env.local", true), ("自定义.data", false)] {
        let file = dir.path().join(name);
        fs::write(&file, "APP=local\n").unwrap();
        cx.update_window(w, |_, w, cx| {
            view.update(cx, |s, cx| s.open_path(file, w, cx))
        })
        .unwrap();
        settle(w, cx);
        view.update(cx, |s, cx| {
            assert!(s.text.is_some());
            assert_eq!(s.private_text(), private);
            assert_eq!(s.buffers(cx).is_empty(), private);
        });
    }
}

#[gpui_kit::test]
async fn a_filtered_tree_can_edit_beyond_the_first_viewport(cx: &mut TestAppContext) {
    let (dir, w, view) = config(cx).await;
    let path = dir.path().join("config.json");
    let text = format!(
        "[{}]",
        (0..512)
            .map(|n| format!(r#"{{"key{n}":{n}}}"#))
            .collect::<Vec<_>>()
            .join(",\n")
    );
    fs::write(&path, &text).unwrap();
    cx.update_window(w, |_, w, cx| {
        view.update(cx, |s, cx| s.open_path(path, w, cx))
    })
    .unwrap();
    settle(w, cx);
    let id = cx
        .update_window(w, |_, w, cx| {
            let text = view.read(cx).text.as_ref().unwrap();
            let index = text.tools.index.as_ref().unwrap();
            let id = index.find("/500/key500").unwrap();
            text.query
                .clone()
                .update(cx, |e, cx| e.set_value("key500", w, cx));
            id
        })
        .unwrap();
    settle(w, cx);
    cx.update_window(w, |_, w, cx| w.click(("entry", id), cx))
        .unwrap();
    settle(w, cx);
    cx.update_window(w, |_, w, cx| {
        let t = view.read(cx).text.as_ref().unwrap();
        assert_eq!(t.value.read(cx).value(), "500");
        t.value
            .clone()
            .update(cx, |e, cx| e.set_value("999", w, cx))
    })
    .unwrap();
    settle(w, cx);
    cx.update_window(w, |_, w, cx| w.click("apply-value", cx))
        .unwrap();
    settle(w, cx);
    assert_eq!(
        cx.read(|cx| view
            .read(cx)
            .markdown
            .as_ref()
            .unwrap()
            .input
            .read(cx)
            .value()
            .to_string()),
        text.replace(":500}", ":999}")
    );
    press(w, "ctrl-z", cx);
    assert!(!cx.read(|cx| view.read(cx).modified(cx)));
}

#[gpui_kit::test]
async fn compact_search_can_pick_a_keyword_match(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("narrow.yaml");
    fs::write(&path, YAML).unwrap();
    let (win, view) = open(675., cx).await;
    cx.update_window(win, |_, w, cx| {
        view.update(cx, |s, cx| s.open_path(path, w, cx))
    })
    .unwrap();
    settle(win, cx);
    let id = cx
        .update_window(win, |_, w, cx| {
            let t = view.read(cx).text.as_ref().unwrap();
            let id = t
                .tools
                .index
                .as_ref()
                .unwrap()
                .find("/services/api/environment/PORT")
                .unwrap();
            t.query
                .clone()
                .update(cx, |q, cx| q.set_value("port", w, cx));
            id
        })
        .unwrap();
    settle(win, cx);
    cx.update_window(win, |_, w, cx| w.click(("entry", id), cx))
        .unwrap();
    settle(win, cx);
    cx.read(|cx| {
        assert_eq!(
            view.read(cx).text.as_ref().unwrap().value.read(cx).value(),
            "8080"
        )
    });
}
