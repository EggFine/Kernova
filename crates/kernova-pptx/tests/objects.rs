mod common;
use kernova_pptx::{export, import};
use kernova_slides::{Binding, Frame, Layout, Origin, Presentation, ShapeKind};
use std::io::{Cursor, Read};
fn xml(bytes: &[u8], name: &str) -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut buf = String::new();
    zip.by_name(name).unwrap().read_to_string(&mut buf).unwrap();
    buf
}
#[test]
fn live_connectors_curves_diagrams_and_embedded_audio() {
    let mut b = Presentation::new();
    let f = Frame::new(100000, 100000, 2000000, 1500000);
    let g = Frame::new(7700000, 1200000, 2000000, 1500000);
    // PCM wave header and four silent samples.
    let wav=b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x40\x1f\0\0\x01\0\x08\0data\x04\0\0\0\x80\x80\x80\x80";
    let ((page, a, z, line), _) = b
        .edit(Origin::User, |tx| {
            let page = tx.add_slide(0, Layout::Blank)?;
            let a = tx.add_geometry(page, "rect", f)?;
            let z = tx.add_geometry(page, "ellipse", g)?;
            let line = tx.connect(page, a, z, true)?;
            tx.bezier(
                page,
                Frame::new(3000000, 1800000, 3500000, 600000),
                [35, 0, 65, 100],
            )?;
            tx.process(
                page,
                Frame::new(700000, 3000000, 10400000, 1500000),
                &["起草".into(), "校对".into(), "归档".into()],
            )?;
            let poster = tx.insert_picture(
                page,
                common::png(),
                Some(Frame::new(710000, 4800000, 600000, 450000)),
            )?;
            tx.attach_clip(poster, wav.to_vec().into())?;
            Ok((page, a, z, line))
        })
        .unwrap();
    let old = b.shape(line).unwrap().frame;
    let (_, edit) = b
        .edit(Origin::User, |tx| tx.set_frame(a, Frame { x: 500000, ..f }))
        .unwrap();
    assert_ne!(old, b.shape(line).unwrap().frame);
    b.apply(&edit.inverted()).unwrap();
    assert_eq!(old, b.shape(line).unwrap().frame);
    let (copy, edit) = b.edit(Origin::User, |tx| tx.duplicate_slide(page)).unwrap();
    let dup = &b.slide(copy).unwrap().shapes;
    assert_eq!(
        dup[2].binding,
        Some(Binding::Connector {
            from: dup[0].id,
            to: dup[1].id
        })
    );
    b.apply(&edit.inverted()).unwrap();
    let bytes = export(&b).unwrap();
    if let Some(dir) = std::env::var_os("KERNOVA_TEST_TIMELINE") {
        std::fs::write(std::path::Path::new(&dir).join("objects.pptx"), &bytes).unwrap();
    }
    let s = xml(&bytes, "ppt/slides/slide1.xml");
    for name in [
        "a:stCxn",
        "a:endCxn",
        "a:cubicBezTo",
        "p14:media",
        "dgm:relIds",
        "a:audioFile",
    ] {
        assert!(s.contains(name), "{name}");
    }
    let mut copy = import(&bytes).unwrap().presentation;
    let shapes = &copy.slides()[0].shapes;
    assert_eq!(
        shapes[2].binding,
        Some(Binding::Connector { from: a, to: z })
    );
    assert!(matches!(&shapes[3].kind,ShapeKind::Geometry(g) if g.custom.is_some()));
    if let (ShapeKind::Geometry(g), ShapeKind::Geometry(original)) =
        (&shapes[3].kind, &b.slides()[0].shapes[3].kind)
    {
        assert_eq!(g.custom, original.custom);
    }
    assert_eq!(shapes[4].binding, Some(Binding::Process));
    assert_eq!(shapes[4].plain_text(), "起草\n校对\n归档");
    assert_eq!(&*shapes[5].clip().unwrap().2, wav);
    let proc = shapes[4].id;
    copy.edit(Origin::User, |tx| {
        tx.set_frame(z, Frame { x: 8100000, ..g })?;
        tx.set_text(proc, "起草\n审核\n归档")
    })
    .unwrap();
    let updated = export(&copy).unwrap();
    assert!(xml(&updated, "ppt/diagrams/data1.xml").contains("审核"));
    let back = import(&updated).unwrap().presentation;
    assert_eq!(
        back.shape(line).unwrap().frame,
        copy.shape(line).unwrap().frame
    );
    assert_eq!(
        back.shape(line).unwrap().binding,
        Some(Binding::Connector { from: a, to: z })
    );
    copy.edit(Origin::User, |tx| tx.remove_shape(z)).unwrap();
    assert!(copy.shape(line).unwrap().binding.is_none());
}
