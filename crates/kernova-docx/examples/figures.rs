//! Write a self-contained Word drawing specimen for Office SDK validation.
use kernova_document::{
    Document, InlineImage, Origin, PicturePlacement, PictureWrap,
    figure::{Figure, Geometry, Plot},
};
use std::io::Write;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let destination = std::env::args_os()
        .nth(1)
        .ok_or("Supply a new .docx path")?;
    let mut doc = Document::new();
    let start = doc.start();
    doc.edit(Origin::User, |tx| {
        let mut at = tx.insert_text(start, "季度营收（示例，单位为万元）")?;
        for figure in [
            Figure::shape(Geometry::TextBox, "季度对比\n试算数据".into()),
            Figure::shape(Geometry::Ellipse, "华东地区".into()),
            Figure::shape(Geometry::Rounded, "三季度增长".into()),
            Figure::shape(Geometry::Diamond, "复核".into()),
            Figure::Chart {
                kind: Plot::Columns,
                title: "收入".into(),
                values: Figure::parse_values("Q1=17;Q2=29;Q3=41;Q4=30").unwrap(),
            },
            Figure::Chart {
                kind: Plot::Line,
                title: "利润".into(),
                values: Figure::parse_values("Q1=-2;Q2=5;Q3=9;Q4=7").unwrap(),
            },
            Figure::Chart {
                kind: Plot::Pie,
                title: "渠道".into(),
                values: Figure::parse_values("线上=65;线下=35").unwrap(),
            },
        ] {
            at = tx.split_block(at)?;
            let (width, height) = figure.size();
            let image = tx.add_image(figure.picture(width, height).unwrap())?;
            at = tx.insert_image(
                at,
                InlineImage {
                    image,
                    width,
                    height,
                    placement: None,
                },
            )?;
        }
        at = tx.split_block(at)?;
        let mut data = Figure::shape(Geometry::Ellipse, "A".into())
            .picture(60., 40.)
            .unwrap();
        data.figure = None;
        let image = tx.add_image(data)?;
        for x in [90., 180.] {
            let mut placement = PicturePlacement::on_page(x, 600., PictureWrap::Front);
            placement.group = 101;
            at = tx.insert_image(
                at,
                InlineImage {
                    image,
                    width: 60.,
                    height: 40.,
                    placement: Some(placement),
                },
            )?;
        }
        Ok(at)
    })?;
    let bytes = kernova_docx::export(&doc)?;
    let back = kernova_docx::import(&bytes)?.document;
    assert_eq!(
        back.referenced_images()
            .iter()
            .filter(|id| back.image(**id).unwrap().figure.is_some())
            .count(),
        7
    );
    std::fs::File::create_new(destination)?.write_all(&bytes)?;
    Ok(())
}
