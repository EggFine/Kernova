//! Writes the same theme colours as .pptx, .xlsx and .docx, and in
//! `colors.json` what Kernova makes of each. `tools/office-check/colors.ps1`
//! has the real Office open them and compares.
//!
//! cargo run -p kernova-format --example theme_colors FOLDER

use kernova_document::{Document, Paragraph, Run, RunProps};
use kernova_format::presentation::{PresentationFormat, save as save_presentation};
use kernova_format::workbook::{WorkbookFormat, save as save_workbook};
use kernova_format::{Format, save as save_document};
use kernova_sheet::Workbook;
use kernova_slides::{
    Color, Frame, Layout, Origin, Palette, Presentation, Share, ThemeColor, ThemeSlot,
};
use serde_json::json;
use std::io::{Read, Write};
use std::path::Path;

/// Shapes in a row on the slide, 0.4 inches wide.
const COLUMNS: usize = 20;
const CELL: i64 = 365_760;

/// The colours of the menus.
fn menu() -> Vec<ThemeColor> {
    let rows = Palette::default().rows();
    let colors = rows.iter().flatten().filter_map(Color::theme_color);
    colors.collect()
}

/// What themes and gradients do to a colour besides, only in DrawingML.
fn others() -> Vec<ThemeColor> {
    let mut colors = Vec::new();
    for slot in ThemeSlot::ACCENTS {
        let mut add = |tint, shade, sat_mod, lum_mod, lum_off| {
            let [tint, shade, sat_mod, lum_mod, lum_off] =
                [tint, shade, sat_mod, lum_mod, lum_off].map(|percent| Share(percent * 1000));
            colors.push(ThemeColor {
                slot,
                tint,
                shade,
                sat_mod,
                lum_mod,
                lum_off,
            });
        };
        add(80, 100, 100, 100, 0);
        add(40, 100, 100, 100, 0);
        add(100, 80, 100, 100, 0);
        add(100, 40, 100, 100, 0);
        add(100, 100, 150, 100, 0);
        add(100, 100, 50, 100, 0);
        // The fills of the Office theme.
        add(67, 100, 105, 110, 0);
        add(94, 100, 103, 102, 0);
        add(100, 78, 120, 99, 0);
    }
    colors
}

/// A colour that stands for the one at a place until the file is written.
fn marker(at: usize) -> Color {
    Color::rgb(1, (at / 256) as u8, (at % 256) as u8)
}

fn percent(share: Share) -> String {
    share.0.to_string()
}

fn drawing_ml(color: &ThemeColor) -> String {
    let changes = [
        ("tint", color.tint, Share::ALL),
        ("shade", color.shade, Share::ALL),
        ("satMod", color.sat_mod, Share::ALL),
        ("lumMod", color.lum_mod, Share::ALL),
        ("lumOff", color.lum_off, Share::NONE),
    ];
    let changes = changes.into_iter().filter(|(_, share, none)| share != none);
    let inside: String = changes
        .map(|(name, share, _)| format!(r#"<a:{name} val="{}"/>"#, percent(share)))
        .collect();
    let name = color.slot.name();
    format!(r#"<a:schemeClr val="{name}">{inside}</a:schemeClr>"#)
}

/// Excel's number of a slot, which has the light ones first, and its tint,
/// which is how much lighter or darker.
fn spreadsheet_ml(color: &ThemeColor) -> String {
    let number = match color.slot {
        ThemeSlot::Background1 | ThemeSlot::Light1 => 0,
        ThemeSlot::Text1 | ThemeSlot::Dark1 => 1,
        ThemeSlot::Background2 | ThemeSlot::Light2 => 2,
        ThemeSlot::Text2 | ThemeSlot::Dark2 => 3,
        accent => 4 + place(accent),
    };
    let tint = match color.lum_off {
        Share::NONE => color.lum_mod.fraction() - 1.0,
        more => more.fraction(),
    };
    format!(r#"theme="{number}" tint="{tint}""#)
}

/// Word has names of its own, and counts what is left of the colour in
/// 255ths.
fn word_ml(color: &ThemeColor) -> String {
    let name = match color.slot {
        ThemeSlot::Background1 => "background1".to_owned(),
        ThemeSlot::Text1 => "text1".to_owned(),
        ThemeSlot::Background2 => "background2".to_owned(),
        ThemeSlot::Text2 => "text2".to_owned(),
        accent => format!("accent{}", place(accent) + 1),
    };
    let left = (color.lum_mod.fraction() * 255.0).round() as u8;
    let change = match (color.lum_mod, color.lum_off) {
        (Share::ALL, _) => String::new(),
        (_, Share::NONE) => format!(r#" w:themeShade="{left:02X}""#),
        _ => format!(r#" w:themeTint="{left:02X}""#),
    };
    // Magenta shows where Word goes by the plain colour instead.
    format!(r#"<w:color w:val="FF00FF" w:themeColor="{name}"{change}/>"#)
}

fn place(accent: ThemeSlot) -> usize {
    let found = ThemeSlot::ACCENTS.iter().position(|slot| *slot == accent);
    found.expect("an accent")
}

fn presentation(colors: &[ThemeColor]) -> Presentation {
    let mut presentation = Presentation::new();
    let made = presentation.edit(Origin::User, |tx| {
        let slide = tx.add_slide(0, Layout::Blank)?;
        for at in 0..colors.len() {
            let (x, y) = ((at % COLUMNS) as i64, (at / COLUMNS) as i64);
            let frame = Frame::new((x + 1) * CELL, (y + 1) * CELL, CELL, CELL);
            let id = tx.add_geometry(slide, "rect", frame)?;
            tx.set_fill(id, marker(at))?;
            tx.set_outline(id, None)?;
        }
        Ok(())
    });
    made.expect("a slide of colours");
    presentation
}

fn workbook(colors: &[ThemeColor]) -> Workbook {
    let mut workbook = Workbook::new();
    let sheet = workbook.sheets()[0].id();
    let made = workbook.edit(Origin::User, |tx| {
        for at in 0..colors.len() {
            let cell = kernova_sheet::CellRef::new(at as u32, 0);
            tx.update_style(sheet, kernova_sheet::CellRange::cell(cell), |style| {
                style.fill = Some(marker(at))
            })?;
        }
        Ok(())
    });
    made.expect("a column of colours");
    workbook
}

fn document(colors: &[ThemeColor]) -> Document {
    let mut builder = Document::builder();
    for at in 0..colors.len() {
        let props = RunProps {
            color: Some(marker(at)),
            ..RunProps::default()
        };
        let run = Run::styled(format!("c{at}"), props);
        builder.push(Paragraph {
            runs: vec![run],
            ..Paragraph::default()
        });
    }
    builder.build()
}

/// The parts of a file, by name.
fn parts(path: &Path) -> Vec<(String, String)> {
    let mut from = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let parts = (0..from.len()).map(|at| {
        let mut entry = from.by_index(at).unwrap();
        let name = entry.name().unwrap().into_owned();
        let mut text = String::new();
        entry.read_to_string(&mut text).unwrap();
        (name, text)
    });
    parts.collect()
}

fn write(path: &Path, parts: &[(String, String)]) {
    let mut to = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, text) in parts {
        let options = zip::write::SimpleFileOptions::default();
        to.start_file(name.as_str(), options).unwrap();
        to.write_all(text.as_bytes()).unwrap();
    }
    std::fs::write(path, to.finish().unwrap().into_inner()).unwrap();
}

fn part<'a>(parts: &'a mut [(String, String)], name: &str) -> &'a mut String {
    let found = parts.iter_mut().find(|(other, _)| other == name);
    &mut found.expect(name).1
}

/// Gives a document or workbook the theme of the presentation, which is the
/// one Kernova's colours are worked out with.
fn add_theme(parts: &mut Vec<(String, String)>, folder: &str, main: &str, theme: &str) {
    let relationship = format!(
        r#"<Relationship Id="rIdTheme" Type="{}/theme" Target="theme/theme1.xml"/></Relationships>"#,
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    );
    let rels = part(parts, &format!("{folder}/_rels/{main}.rels"));
    *rels = rels.replace("</Relationships>", &relationship);
    let content_type = format!(
        r#"<Override PartName="/{folder}/theme/theme1.xml" ContentType="{}.theme+xml"/></Types>"#,
        "application/vnd.openxmlformats-officedocument"
    );
    let types = part(parts, "[Content_Types].xml");
    *types = types.replace("</Types>", &content_type);
    parts.push((format!("{folder}/theme/theme1.xml"), theme.to_owned()));
}

/// Puts the theme's colours where the markers are, each of which has to be
/// there.
fn put(
    colors: &[ThemeColor],
    xml: &mut String,
    marked: impl Fn(&str) -> String,
    ml: fn(&ThemeColor) -> String,
) {
    for (at, color) in colors.iter().enumerate() {
        let marked = marked(&marker(at).to_hex());
        assert!(xml.contains(&marked), "{marked} is not in the file");
        *xml = xml.replace(&marked, &ml(color));
    }
}

fn main() {
    let folder = std::env::args().nth(1).expect("a folder to write to");
    let folder = Path::new(&folder);
    std::fs::create_dir_all(folder).unwrap();
    let menu = menu();
    let all = [menu.clone(), others()].concat();

    let path = folder.join("colors.pptx");
    save_presentation(&path, PresentationFormat::Pptx, &presentation(&all)).unwrap();
    let mut slides = parts(&path);
    let marked = |hex: &str| format!(r#"<a:srgbClr val="{hex}"/>"#);
    let slide = part(&mut slides, "ppt/slides/slide1.xml");
    put(&all, slide, marked, drawing_ml);
    write(&path, &slides);
    let theme = part(&mut slides, "ppt/theme/theme1.xml");

    let path = folder.join("colors.xlsx");
    save_workbook(&path, WorkbookFormat::Xlsx, &workbook(&menu)).unwrap();
    let mut cells = parts(&path);
    let marked = |hex: &str| format!(r#"rgb="FF{hex}""#);
    put(
        &menu,
        part(&mut cells, "xl/styles.xml"),
        marked,
        spreadsheet_ml,
    );
    add_theme(&mut cells, "xl", "workbook.xml", theme);
    write(&path, &cells);

    let path = folder.join("colors.docx");
    save_document(&path, Format::Docx, &document(&menu)).unwrap();
    let mut words = parts(&path);
    let marked = |hex: &str| format!(r#"<w:color w:val="{hex}"/>"#);
    put(
        &menu,
        part(&mut words, "word/document.xml"),
        marked,
        word_ml,
    );
    add_theme(&mut words, "word", "document.xml", theme);
    write(&path, &words);

    let said = |colors: &[ThemeColor], ml: fn(&ThemeColor) -> String| -> Vec<_> {
        let said = colors
            .iter()
            .map(|color| json!({ "kernova": Color::theme(*color).to_hex(), "file": ml(color) }));
        said.collect()
    };
    let json = json!({
        "pptx": said(&all, drawing_ml),
        "xlsx": said(&menu, spreadsheet_ml),
        "docx": said(&menu, word_ml),
    });
    let json = serde_json::to_string_pretty(&json).unwrap();
    std::fs::write(folder.join("colors.json"), json).unwrap();
}
