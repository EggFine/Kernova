use super::*;
use std::{fs, path::Path};
#[test]
fn routes_and_lossless_save() {
    for (name, want) in [
        ("t.txt", true),
        ("config", true),
        ("中文.md", true),
        ("扩展名.foo", true),
        ("a.docx", false),
        ("a.CsV", false),
        ("b.knp", false),
        ("a.xlsx", false),
    ] {
        assert_eq!(raw_candidate(Path::new(name)), want)
    }
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("伪装.yaml");
    fs::write(&f, b"PK\x03\x04test").unwrap();
    assert!(!raw_candidate(&f));
    for enc in Encoding::ALL {
        for raw in [
            "",
            "中文\r\nabc  \n末\r行",
            "first\rsecond\nthird\r\n",
            "hello",
        ] {
            let b = enc.encode(raw, true).unwrap();
            let file = Original::read(&b, Some(enc));
            assert_eq!(b, file.bytes(&file.text, enc, None).unwrap());
            assert_eq!(
                enc.encode(&raw.replace("abc", "世界"), true).unwrap(),
                file.bytes(&file.text.replace("abc", "世界"), enc, None)
                    .unwrap()
            );
        }
    }
    let f = Original::read(b"a\r\nb\nc\rd", None);
    assert_eq!(
        f.bytes("a\nadd\nb\nc\nd", Encoding::Utf8, None).unwrap(),
        b"a\r\nadd\r\nb\nc\rd"
    );
    assert_eq!(
        f.bytes("a\nb\nc\nd", Encoding::Utf8, Some(Ending::Lf))
            .unwrap(),
        b"a\nb\nc\nd"
    )
}
#[test]
fn refuses_substitution() {
    for raw in [
        b"a\0b".as_slice(),
        b"\xff",
        b"\xfe\xff\0",
        b"\xef\xbb\xbf\x80",
    ] {
        let f = Original::read(raw, None);
        assert!(f.warning.is_some());
        assert!(f.bytes("", Encoding::Utf8, None).is_err())
    }
    let chinese = Encoding::Gbk.encode("中文", false).unwrap();
    assert!(Original::read(&chinese, None).warning.is_some());
    assert!(Encoding::Gbk.encode("🙂", true).is_err());
    for enc in Encoding::ALL.into_iter().filter(|e| *e != Encoding::Gbk) {
        let data = enc.encode("中🙂", true).unwrap();
        assert_eq!(Original::read(&data, Some(enc)).text, "中🙂")
    }
}

#[test]
fn exact_port_edit() {
    let raw = "services:\n  api:\n    environment:\n      PORT: \"8080\"  # local\n      CODE: \"00123\"\n";
    let idx = analyze(Language::Yaml, raw, true);
    let port = idx.find("/services/api/environment/PORT").unwrap();
    let (at, v) = idx.edit(raw, Language::Yaml, port, "8081").unwrap();
    assert_eq!(&raw[at.clone()], "8080");
    let mut out = raw.to_owned();
    out.replace_range(at, &v);
    assert_eq!(out, raw.replace("8080", "8081"));
    assert!(analyze(Language::Yaml, &raw.replace("8080\"", "8080"), true).blocked);
    let raw = r#"{"~a/b":{"p":1,"p":2},"big":9007199254740993,"n":-0,"exp":1e+03}"#;
    let idx = analyze(Language::Json, raw, false);
    assert_eq!(idx.issues.len(), 2, "{idx:?}");
    assert!(idx.find("/~0a~1b/p").is_err());
    let id = idx.find("/big").unwrap();
    assert!(idx.edit(raw, Language::Json, id, "\"0\"").is_err());
    assert_eq!(idx.edit(raw, Language::Json, id, "8081").unwrap().1, "8081");
}
#[test]
fn dialects() {
    let c = "{ /* ok */ \"url\":\"https://foo/\", // comment\n}";
    assert!(analyze(Language::Json, c, true).blocked);
    assert!(analyze(Language::Jsonc, c, false).blocked);
    assert!(!analyze(Language::Jsonc, c, true).blocked);
    let jl = analyze(Language::Jsonl, "{\"a\":1}\nno\n{\"a\":2}", true);
    assert!(jl.find("/2/a").is_ok());
    assert!(!jl.issues.is_empty());
    let y = "---\na: &x [*x]\nb: *x\nc: *oops\nd: |\n  hello\n---\nq: on";
    let idx = analyze(Language::Yaml, y, true);
    assert!(idx.entries[idx.find("/@1/b").unwrap()].target.is_some());
    assert!(
        idx.edit(y, Language::Yaml, idx.find("/@1/d").unwrap(), "x")
            .is_err()
    );
    assert_eq!(idx.entries[idx.find("/@2/q").unwrap()].kind, Kind::String);
    assert!(idx.issues.iter().any(|p| p.message.contains("未知")));
}

#[test]
fn json_whitespace_operations_and_portable_copy() {
    for (s, lang) in [
        (
            r#"{"a":1e+03,"a":-0,"b":[9007199254740993,"\u0020"]}"#,
            Language::Json,
        ),
        (
            "{ // comment\n\"s\": \"a\\\"\", /* c */ \"t\":[1,2,],\n}",
            Language::Jsonc,
        ),
    ] {
        let pretty = format_json(s, lang, false, true).unwrap();
        let compact = format_json(&pretty, lang, true, true).unwrap();
        assert_eq!(pretty, format_json(&pretty, lang, false, true).unwrap());
        assert_eq!(compact, format_json(&compact, lang, true, true).unwrap());
        if lang == Language::Json {
            assert_eq!(s, compact)
        } else {
            assert!(compact.contains("// comment\n") && compact.contains("/* c */"))
        }
    }
    let data = r#"{"a":["00123",9007199254740993,{"k":true}]}"#;
    let idx = analyze(Language::Json, data, false);
    let copy = idx.convert(data, true).unwrap();
    let back = analyze(Language::Yaml, &copy, false)
        .convert(&copy, false)
        .unwrap();
    assert_eq!(
        format_json(&back, Language::Json, true, false).unwrap(),
        data
    );
    let moved = idx
        .change(data, idx.find("/a/0").unwrap(), Operation::Down, "", "")
        .unwrap();
    assert!(
        apply(data, moved)
            .unwrap()
            .contains("[9007199254740993,\"00123\"")
    );
    let removed = idx
        .change(data, idx.find("/a/2").unwrap(), Operation::Delete, "", "")
        .unwrap();
    assert_eq!(
        apply(data, removed).unwrap(),
        r#"{"a":["00123",9007199254740993]}"#
    );
    let src = "port: \"8080\"\n";
    let mut yaml = analyze(Language::Yaml, src, false);
    yaml.validate(src,&serde_json::json!({"properties":{"port":{"type":"number"},"host":{"type":"string"}},"required":["host"]})).unwrap();
    assert_eq!(yaml.issues.len(), 2);
    assert_eq!(yaml.hints[0].0, "/host");
    assert!(
        yaml.validate(
            src,
            &serde_json::json!({"$ref":"https://invalid.example/test"})
        )
        .is_err()
    );
}

#[test]
fn graphemes_lines_and_merge() {
    let text = "A中\t🙂x\nB中\t🙂y";
    let ranges = rectangle(text, 1..text.len() - 1, 4);
    assert_eq!(
        ranges.iter().map(|r| &text[r.clone()]).collect::<Vec<_>>(),
        ["中\t🙂", "中\t🙂"]
    );
    for (action, expected) in [
        (Action::Sort, "\na\na\nb\n"),
        (Action::Unique, "b\na\n\n"),
        (Action::RemoveEmpty, "b\na\na\n"),
    ] {
        let src = "b\na\na\n\n";
        let edits = action
            .edits(src, std::iter::once(0..0).collect(), Language::Text, 4)
            .unwrap();
        assert_eq!(apply(src, edits).unwrap(), expected)
    }
    assert_eq!(
        merge("中文测试", "中文试", "新中文测试").unwrap(),
        "新中文试"
    );
    assert!(merge("a", "x", "b").is_err());
    assert_eq!(apply("中文", vec![delta("中文", "中间")]).unwrap(), "中间")
}
#[test]
fn grid_quotes_newlines_and_text_values() {
    let text = "id,\"title\",note\n001,\"hello\n\"\"world\"\"\",=1+1\n";
    let grid = grid::Grid::parse(text, Language::Csv, ',').unwrap();
    assert_eq!(grid.rows[1][1].text, "hello\n\"world\"");
    assert_eq!(grid.records("1:001").len(), 1);
    let edit = grid.set(text, 1, 1, "a,b").unwrap();
    assert_eq!(
        apply(text, vec![edit]).unwrap(),
        "id,\"title\",note\n001,\"a,b\",=1+1\n"
    );
    assert!(grid::Grid::parse("\"bad", Language::Csv, ',').is_err());
    let data = grid::Grid::parse(
        r#"[{"c":"001","n":9007199254740993},{"n":1e+03}]"#,
        Language::Json,
        ',',
    )
    .unwrap();
    assert_eq!(data.rows[0][1].text, "9007199254740993");
    assert_eq!(data.rows[1][1].text, "1e+03");
}
#[test]
fn folders_dirty_buffers_cancel_and_rollback_guard() {
    use std::{collections::BTreeMap, sync::atomic::AtomicBool};
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let local = root.join("test.log");
    let other = root.join("other.log");
    fs::write(&local, "ERROR 1\r\n").unwrap();
    fs::write(&other, "not on disk").unwrap();
    fs::write(root.join(".env"), "ERROR 3").unwrap();
    fs::write(root.join("secret.log"), "ERROR 4").unwrap();
    let opened = BTreeMap::from([(other.clone(), "ERROR 2".into())]);
    let q = search::Query {
        pattern: r"ERROR (\d)".into(),
        replacement: "E-$1".into(),
        filter: "*.log".into(),
        mode: search::Mode::Regex,
        ..Default::default()
    };
    let batch = search::search(Some(root), &opened, &q, &AtomicBool::new(false)).unwrap();
    assert_eq!(batch.files.len(), 2);
    let file = batch.files.iter().find(|f| f.path == local).unwrap();
    assert_eq!(file.disk.as_ref().unwrap().1, b"E-1\r\n");
    assert_eq!(
        batch.files.iter().find(|f| f.path == other).unwrap().after,
        "E-2"
    );
    assert!(search::search(Some(root), &opened, &q, &AtomicBool::new(true)).is_err());
    fs::write(&local, "changed").unwrap();
    assert!(search::checked_write(&local, b"ERROR 1\r\n", b"bad", |_, _| panic!()).is_err());
    assert!(sensitive(&root.join(".env.local")))
}
#[test]
fn notes_anchors_fences_and_attachment_repair() {
    use std::{collections::BTreeMap, sync::atomic::AtomicBool};
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let src = "---\ntitle: x\n---\n# 标题\n![插图](a.png)\n[[Other#Title|详情]]\n```yaml\nk: 1\n```\n`[not](a.png)`\n";
    let f = root.join("中文.md");
    fs::write(&f, src).unwrap();
    let attachment = root.join("a.png");
    fs::write(&attachment, b"test").unwrap();
    let r = notes::regions(src);
    assert_eq!(r.len(), 2);
    assert_eq!(&src[r[1].at.clone()], "k: 1\n");
    assert!(notes::regions("---\n正文\n---\n").is_empty());
    assert_eq!(notes::links(root, &f, src, false).len(), 1);
    assert_eq!(notes::links(root, &f, src, true).len(), 2);
    let batch = notes::move_plan(
        root,
        &attachment,
        &root.join("new pic.png"),
        &BTreeMap::new(),
        true,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(
        batch.files[0].after,
        src.replacen("a.png", "new%20pic.png", 1)
    );
    assert!(notes::resolve(root, root, "../outside").is_none())
}
#[test]
fn paging_gib_and_stream_cancel() {
    use std::sync::atomic::AtomicBool;
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("big.log");
    let file = fs::File::create(&f).unwrap();
    file.set_len(1 << 30).unwrap();
    drop(file);
    let (raw, first) = page(&f, 0, None).unwrap();
    assert_eq!(first.total, 1 << 30);
    assert!(raw.warning.is_some());
    assert_eq!(first.end, PAGE);
    let q = search::Query {
        pattern: "ERROR".into(),
        ..Default::default()
    };
    assert!(search::stream(&f, &q, Encoding::Utf8, &AtomicBool::new(true)).is_err());
    fs::write(&f, "中文\nERROR 123\nok\n").unwrap();
    let hits = search::stream(&f, &q, Encoding::Utf8, &AtomicBool::new(false)).unwrap();
    assert_eq!((hits[0].line, hits[0].offset), (2, 7));
}
#[test]
fn symbols_and_xml_entities() {
    assert_eq!(
        analyze(Language::Ini, "[api]\nkey=1\nkey=2\n", false)
            .issues
            .len(),
        1
    );
    assert_eq!(
        analyze(Language::Rust, "pub fn test() {}", false).entries[0].key,
        "test"
    );
    assert!(
        analyze(
            Language::Xml,
            "<!DOCTYPE doc SYSTEM 'file:///local'><doc/>",
            false
        )
        .issues
        .iter()
        .any(|e| e.message.contains("DTD"))
    )
}

#[test]
fn local_preferences_and_checked_schema_insertions() {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join(".kernova-text.json"),r#"{"languages":{"*.conf":"YAML"},"schemas":{"*.conf":"schema.json","oops.json":"../schema.json"}}"#).unwrap();
    fs::write(d.path().join("schema.json"), r#"{"type":"object"}"#).unwrap();
    let config = preferences(&d.path().join("service.conf"));
    assert_eq!(config.language, Some(Language::Yaml));
    assert!(config.schema.is_some());
    assert!(preferences(&d.path().join("oops.json")).schema.is_none());
    for (lang, s) in [
        (Language::Yaml, "api:\n  url: 'x' # preserve\n"),
        (Language::Json, "{\"api\":{\"url\":\"x\"}}"),
        (Language::Jsonc, "{\"api\":{/* hey */\"url\":\"x\",}}"),
    ] {
        let idx = analyze(lang, s, true);
        let id = idx.find("/api").unwrap();
        let edit = idx.complete_key(s, lang, id, "port", "8080").unwrap();
        let out = apply(s, vec![edit]).unwrap();
        assert!(analyze(lang, &out, true).find("/api/port").is_ok());
        if lang == Language::Yaml {
            assert!(out.contains("url: 'x' # preserve"))
        }
    }
}
#[test]
fn recovery_retains_original_encoding_and_newline_map() {
    let s = "中文🙂\r\n2\n末行";
    let b = Encoding::Be.encode(s, true).unwrap();
    let original = Original::read(&b, None);
    let bytes = serde_json::to_vec(&original).unwrap();
    let restored: Original = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        restored
            .bytes(&restored.text, restored.encoding, None)
            .unwrap(),
        b
    );
}
#[test]
fn nested_and_long_input_have_budgets() {
    let s = format!("{}0{}", "[".repeat(2000), "]".repeat(2000));
    assert!(analyze(Language::Json, &s, true).blocked);
    assert!(analyze(Language::Yaml, &"a".repeat(1048577), true).blocked);
}

#[test]
fn minified_json_and_chunk_boundaries() {
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("one.json");
    let src = format!(
        "[\"{}中文🙂{}\"]",
        "a".repeat(PAGE as usize - 3),
        "b".repeat(MAX_LINE)
    );
    fs::write(&f, &src).unwrap();
    assert!(needs_pages(&f).unwrap());
    let (first, p) = page(&f, 0, None).unwrap();
    assert_eq!(p.end, PAGE - 1);
    let (second, _) = page(&f, p.end, None).unwrap();
    assert!(second.text.starts_with("中文🙂"));
    assert!(src.starts_with(&(first.text + &second.text)));
    let wide = "x".repeat(PAGE as usize - 1) + "🙂对照";
    fs::write(&f, Encoding::Gb18030.encode(&wide, false).unwrap()).unwrap();
    let (first, p) = page(&f, 0, Some(Encoding::Gb18030)).unwrap();
    let (second, _) = page(&f, p.end, Some(Encoding::Gb18030)).unwrap();
    assert_eq!(first.text + &second.text, wide);
    fs::write(&f, "one\r\ntwo\n".repeat(200000)).unwrap();
    assert!(!needs_pages(&f).unwrap());
}

#[test]
fn moving_a_note_rewrites_only_relative_paths_and_roundtrips_spaces_and_hashes() {
    use std::{collections::BTreeMap, sync::atomic::AtomicBool};
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    let old = root.join("a.md");
    let other = root.join("b.md");
    let target = root.join("inside/主题 #1.md");
    fs::create_dir(root.join("inside")).unwrap();
    fs::write(&old, "[B](b.md#hi)\n[inside](#abc)").unwrap();
    fs::write(&other, "[A](a.md#abc)").unwrap();
    let batch = notes::move_plan(
        root,
        &old,
        &target,
        &BTreeMap::new(),
        false,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(batch.files.len(), 2);
    let moved = batch.files.iter().find(|e| e.path == old).unwrap();
    assert_eq!(moved.after, "[B](../b.md#hi)\n[inside](#abc)");
    let linked = batch.files.iter().find(|e| e.path == other).unwrap();
    let result = notes::links(root, &other, &linked.after, false);
    assert_eq!(result[0].target, target);
    assert_eq!(result[0].anchor, "abc");
}

#[test]
fn streaming_matches_across_chunks_and_counts_mixed_line_endings() {
    use std::sync::atomic::AtomicBool;
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("mixed.log");
    let q = search::Query {
        pattern: "中ERROR".into(),
        ..Default::default()
    };
    for enc in [
        Encoding::Utf8,
        Encoding::Le,
        Encoding::Be,
        Encoding::Gb18030,
    ] {
        let sample = format!(
            "{}中ERROR\r\n第二行\r中ERROR\n",
            "a".repeat((256 << 10) - 1)
        );
        fs::write(&file, enc.encode(&sample, false).unwrap()).unwrap();
        let hits = search::stream(&file, &q, enc, &AtomicBool::new(false)).unwrap();
        assert_eq!(
            hits.iter().map(|h| h.line).collect::<Vec<_>>(),
            [1, 3],
            "{enc:?}"
        );
        let (page, _) = page(&file, hits[0].offset, Some(enc)).unwrap();
        assert!(page.text.contains("中ERROR"));
    }
}

#[test]
#[ignore = "creates 10,000 local files to exercise cancellation during a walk"]
fn cancel_a_large_directory_walk() {
    use std::{
        sync::atomic::{AtomicBool, Ordering},
        time::Duration,
    };
    let d = tempfile::tempdir().unwrap();
    for i in 0..10000 {
        fs::write(d.path().join(format!("{i}.log")), b"INFO").unwrap();
    }
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(1));
            stop.store(true, Ordering::Relaxed);
        });
        assert!(
            search::paths(d.path(), "*.log", &stop)
                .unwrap_err()
                .to_string()
                .contains("已取消")
        );
    });
    stop.store(false, Ordering::Relaxed);
    assert_eq!(
        search::paths(d.path(), "*.log", &stop).unwrap().len(),
        10000
    );
}

#[test]
fn field_edits_never_substitute_empty_or_normalize_an_unchanged_escape() {
    let long = format!(r#"{{"key":"{}"}}"#, "文".repeat(22000));
    for (lang, src) in [
        (Language::Json, long.as_str()),
        (Language::Json, r#"{"key":"one\ntwo"}"#),
        (Language::Json, r#"{"key":"\u0000"}"#),
        (Language::Yaml, r#"key: "\x41""#),
    ] {
        let index = analyze(lang, src, true);
        let id = index.find("/key").unwrap();
        assert!(!index.entries[id].inline);
        assert!(index.edit(src, lang, id, "").is_err());
        if lang == Language::Json {
            assert!(index.convert(src, true).is_ok());
        }
    }
    let src = r#"{"key":"\u0041"}"#;
    let index = analyze(Language::Json, src, true);
    let id = index.find("/key").unwrap();
    let change = index.edit(src, Language::Json, id, "A").unwrap();
    assert_eq!(apply(src, vec![change]).unwrap(), src);
}

#[test]
fn yaml_typed_keys_require_explicit_mapping_before_conversion() {
    for src in [
        "true: yes\n",
        "23: price\n",
        "null: nothing\n",
        r#""\x41": 1"#,
    ] {
        let idx = analyze(Language::Yaml, src, true);
        assert!(!idx.blocked && idx.ambiguous, "{src}: {idx:?}");
        assert!(idx.convert(src, false).is_err());
    }
    let src = "'23': price\n\"true\": ok\n中文: on\n";
    let idx = analyze(Language::Yaml, src, true);
    let converted = idx.convert(src, false).unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&converted).unwrap(),
        serde_json::json!({"23":"price", "true":"ok", "中文":"on"})
    );
}

#[test]
fn grid_page_and_export_share_absolute_columns_in_ragged_rows() {
    let line = (1..=31)
        .map(|n| format!("列{n}"))
        .collect::<Vec<_>>()
        .join("\t");
    let input = format!("第一条\t列31\n{line}\n第三条\n");
    let table = grid::Grid::parse(&input, Language::Tsv, '\t').unwrap();
    assert_eq!(table.width, 31);
    let page: Vec<_> = table.matching_rows("31:列31").collect();
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].0, 1);
    assert_eq!(page[0].1[30].text, "列31");
    let export = table.records("31:列31");
    assert_eq!(export.len(), 1);
    assert_eq!(export[0].join("\t"), line);
    assert_eq!(table.records("列31").len(), 2);
    let result = apply(&input, vec![table.set(&input, 1, 30, "0007").unwrap()]).unwrap();
    assert_eq!(result, input.replace("列30\t列31", "列30\t0007"));
}

#[test]
fn yaml_beyond_signed_row_limit_can_edit_the_last_field() {
    let mut source = String::from("services:\n");
    for i in 0..8193 {
        source.push_str(&format!(
            "  s{i}:\n    name: 接口\n    port: \"8080\"\n    active: true\n"
        ));
    }
    let index = analyze(Language::Yaml, &source, true);
    assert!(!index.blocked, "{:?}", index.issues);
    let id = index.find("/services/s8192/port").unwrap();
    assert_eq!(index.entries[id].line, 32772);
    let change = index.edit(&source, Language::Yaml, id, "8081").unwrap();
    let mut expected = source.clone();
    let start = source.rfind("8080").unwrap();
    expected.replace_range(start..start + 4, "8081");
    assert_eq!(apply(&source, vec![change]).unwrap(), expected);
}

#[test]
fn sparse_selection_keeps_column_positions() {
    let s = r#"[{"a":1,"b":2},{"b":3},{"a":4}]"#;
    let g = grid::Grid::parse(s, Language::Json, ',').unwrap();
    assert_eq!(
        g.selected_records("", 0..s.len(), s.len()),
        [["a", "b"], ["1", "2"], ["", "3"], ["4", ""]]
    );
    assert_eq!(
        g.selected_records("2:3", 1..s.len() - 1, s.len()),
        [["a", "b"], ["", "3"]]
    );
    let csv = "a,,c\n,d,\ne,f,g";
    let g = grid::Grid::parse(csv, Language::Csv, ',').unwrap();
    assert_eq!(
        g.selected_records("", 0..8, csv.len()),
        [["a", "", "c"], ["", "d", ""]]
    );
}
#[test]
fn escape_preview_matches_the_bytes_reopened_and_filters_apply_in_both_scopes() {
    let dir = tempfile::tempdir().unwrap();
    let mut opened = std::collections::BTreeMap::new();
    for name in ["a.yaml", "b.yaml", "a.txt"] {
        let file = dir.path().join(name);
        fs::write(&file, b"one\r\ntwo").unwrap();
        opened.insert(file, "one\ntwo".to_string());
    }
    let q = search::Query {
        pattern: r"one\r\n".into(),
        replacement: r"A\r\nB\r".into(),
        mode: search::Mode::Escape,
        filter: "*.yaml;!b.yaml".into(),
        ..Default::default()
    };
    for root in [None, Some(dir.path())] {
        let b = search::search(root, &opened, &q, &false.into()).unwrap();
        assert_eq!(b.files.len(), 1);
        assert_eq!(b.files[0].path, dir.path().join("a.yaml"));
        assert_eq!(b.files[0].after, "A\nB\ntwo");
    }
    let b = search::search(Some(dir.path()), &Default::default(), &q, &false.into()).unwrap();
    assert_eq!(b.files[0].disk.as_ref().unwrap().1, b"A\r\nB\r\ntwo");
}
#[test]
fn opened_globs_use_the_selected_project_or_the_common_parent() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut opened = std::collections::BTreeMap::new();
    for name in [
        "app/a.yaml",
        "app/more/b.yaml",
        "vendor/other/c.yaml",
        "d.txt",
    ] {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "find").unwrap();
        opened.insert(path, "find".to_string());
    }
    for filter in ["*.yaml;!vendor/**", "app/**/*.yaml", "*.yaml;!vendor/"] {
        let q = search::Query {
            pattern: "find".into(),
            filter: filter.into(),
            ..Default::default()
        };
        for scope in [None, Some(root)] {
            let batch = search::search(scope, &opened, &q, &false.into()).unwrap();
            let found: Vec<_> = batch.files.into_iter().map(|item| item.path).collect();
            assert_eq!(
                found,
                [root.join("app/a.yaml"), root.join("app/more/b.yaml")],
                "{scope:?} {filter}"
            );
        }
    }
    opened.retain(|path, _| path.starts_with(root.join("vendor")));
    let q = search::Query {
        pattern: "find".into(),
        filter: "*.yaml;!vendor/**".into(),
        ..Default::default()
    };
    assert!(
        search::search_opened(Some(root), &opened, &q, &false.into())
            .unwrap()
            .files
            .is_empty()
    );
}
#[test]
fn mixed_endings_follow_unchanged_lines_after_equal_count_edits() {
    let f = Original::read(b"old\r\nkeep\nstay\rend", None);
    assert_eq!(
        f.expanded("keep\nstay\nnew\nend", None),
        "keep\nstay\rnew\rend"
    );
}
#[test]
fn jsonc_allows_only_trailing_separators_after_values() {
    for s in ["{,}", "[ /*none*/ , ]", "[1,,]", r#"{"a":,}"#] {
        assert!(!analyze(Language::Jsonc, s, true).issues.is_empty(), "{s}");
    }
    assert!(
        analyze(Language::Jsonc, r#"{"a":[1,],/*end*/}"#, true)
            .issues
            .is_empty()
    );
}
#[test]
fn xml_requires_a_single_closed_root() {
    for s in ["", "<a><b/>", "<a/><b/>", "<a></b>", "bad<a/>", "<a/>bad"] {
        let i = analyze(Language::Xml, s, false);
        assert!(i.blocked && i.issues.iter().any(|e| e.error), "{s}");
    }
    assert!(
        analyze(
            Language::Svg,
            "<?xml version=\"1.0\"?>\n<svg><g/></svg><!--ok-->",
            false
        )
        .issues
        .is_empty()
    );
}
#[test]
fn paged_crlf_is_one_line_break_for_narrow_and_wide_encodings() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("big.txt");
    for enc in [
        Encoding::Utf8,
        Encoding::Le,
        Encoding::Be,
        Encoding::Gb18030,
    ] {
        let unit = enc.encode("x", false).unwrap().len();
        let prefix = "a".repeat(PAGE as usize / unit - 1);
        fs::write(
            &path,
            enc.encode(&format!("{prefix}\r\nrest"), false).unwrap(),
        )
        .unwrap();
        let (a, p) = page(&path, 0, Some(enc)).unwrap();
        let (b, next) = page(&path, p.end, Some(enc)).unwrap();
        assert_eq!(a.text.len(), prefix.len());
        assert_eq!(b.text, "\nrest");
        assert_eq!(next.end, next.total);
        assert_eq!(
            page(&path, next.start.saturating_sub(PAGE), Some(enc))
                .unwrap()
                .1,
            p
        );
    }
}
