use kernova_pptx::{export, export_source, import};
use kernova_slides::{Entrance, Layout, Origin, Presentation};
use std::io::{Cursor, Read};
#[test]
fn real_timing_and_master_survive_changes_to_the_source() {
    let mut deck = Presentation::new();
    deck.edit(Origin::User, |tx| {
        let page = tx.add_slide(0, Layout::TitleAndContent)?;
        let body = tx.presentation().slide(page).unwrap().shapes[1].id;
        tx.set_text(body, "项目进展")?;
        tx.layout_master(page, true, false)?;
        tx.set_entrance(page, Some(Entrance::Fade))
    })
    .unwrap();
    let mut bytes = export(&deck).unwrap();
    for (was, next) in [
        (Some(Entrance::Fade), Some(Entrance::Wipe)),
        (Some(Entrance::Wipe), None),
        (None, None),
    ] {
        let mut zip = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
        let mut xml = String::new();
        zip.by_name("ppt/slides/slide1.xml")
            .unwrap()
            .read_to_string(&mut xml)
            .unwrap();
        assert_eq!(xml.contains("p:timing"), was.is_some());
        if was.is_some() {
            assert!(xml.contains("clickEffect"));
            assert!(xml.contains("spid=\"3\""));
            assert!(!xml.contains("spid=\"2\""));
        }
        let mut copy = import(&bytes).unwrap().presentation;
        let page = &copy.slides()[0];
        assert_eq!(page.entrance, was);
        assert!(page.layout_master);
        if was.is_none() {
            break;
        }
        let id = page.id;
        copy.edit(Origin::User, |tx| tx.set_entrance(id, next))
            .unwrap();
        bytes = export_source(&copy).unwrap().unwrap().bytes;
    }
}

#[test]
fn click_by_paragraph_and_reverse_order_roundtrip() {
    use kernova_slides::Timeline;
    let mut deck = Presentation::new();
    let t = Timeline {
        reverse: true,
        paragraphs: true,
        duration_ms: 850,
    };
    let (id, _) = deck
        .edit(Origin::User, |tx| {
            let page = tx.add_slide(0, Layout::TwoContent)?;
            let ids = tx
                .presentation()
                .slide(page)
                .unwrap()
                .shapes
                .iter()
                .map(|s| s.id)
                .collect::<Vec<_>>();
            tx.set_text(ids[1], "one\ntwo")?;
            tx.set_text(ids[2], "甲\n乙\n丙")?;
            tx.set_timeline(page, t)?;
            tx.layout_master(page, true, false)?;
            Ok(page)
        })
        .unwrap();
    let page = deck.slide(id).unwrap();
    assert_eq!(page.steps(), 5);
    assert_eq!(page.frame_at(0).count(), 1);
    assert_eq!(page.frame_at(2).next_back().unwrap(), (&page.shapes[2], 2));
    assert_eq!(page.frame_at(4).nth(1).unwrap(), (&page.shapes[1], 1));
    let bytes = export(&deck).unwrap();
    if let Some(dir) = std::env::var_os("KERNOVA_TEST_TIMELINE") {
        std::fs::write(std::path::Path::new(&dir).join("timeline.pptx"), &bytes).unwrap();
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
    let mut xml = String::new();
    zip.by_name("ppt/slides/slide1.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    assert_eq!(xml.matches("clickEffect").count(), 5);
    assert_eq!(xml.matches("<p:pRg ").count(), 10);
    assert_eq!(xml.matches(r#"dur="850""#).count(), 5);
    let mut b = import(&bytes).unwrap().presentation;
    assert_eq!(b.slides()[0].timeline, t);
    let page = b.slides()[0].id;
    let (_, edit) = b
        .edit(Origin::User, |tx| {
            tx.set_timeline(page, Timeline::default())
        })
        .unwrap();
    let back = import(&export(&b).unwrap()).unwrap().presentation;
    assert_eq!(back.slides()[0].steps(), 2);
    b.apply(&edit.inverted()).unwrap();
    assert_eq!(b.slides()[0].timeline, t);
}

#[test]
fn layout_uses_source_placeholder_positions_but_not_its_text() {
    use kernova_slides::Frame;
    let mut b = Presentation::new();
    b.edit(Origin::User, |tx| {
        let page = tx.add_slide(0, Layout::TitleAndContent)?;
        let body = tx.presentation().slide(page).unwrap().shapes[1].id;
        tx.set_frame(body, Frame::new(1234567, 1666777, 6000000, 2500000))?;
        tx.set_text(body, "confidential draft")?;
        tx.layout_master(page, true, false)
    })
    .unwrap();
    for x in [1234567, 1765432] {
        let bytes = export(&b).unwrap();
        let mut zip = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
        let mut found = false;
        for i in 0..zip.len() {
            let mut item = zip.by_index(i).unwrap();
            if !item
                .name()
                .unwrap()
                .starts_with("ppt/slideLayouts/slideLayout")
            {
                continue;
            }
            let mut xml = String::new();
            item.read_to_string(&mut xml).unwrap();
            found |= xml.contains(&format!("x=\"{x}\""));
            assert!(!xml.contains("confidential draft"));
        }
        assert!(found);
        b = import(&bytes).unwrap().presentation;
        let id = b.slides()[0].shapes[1].id;
        b.edit(Origin::User, |tx| {
            tx.set_frame(id, Frame::new(1765432, 1666777, 6000000, 2500000))
        })
        .unwrap();
    }
}
