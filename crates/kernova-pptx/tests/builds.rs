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
