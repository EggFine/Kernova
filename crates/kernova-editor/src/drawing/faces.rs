//! Which font file the letters of shaped text are in.

use gpui_kit::{Font, FontStyle, ShapedLine, WindowTextSystem};
use kernova_drawing::letters::{Chosen, FontFiles};

/// The face the piece at `piece` of a shaped line was written with;
/// `wanted` is the font asked for there.
pub(crate) fn face_of(
    shaped: &ShapedLine,
    piece: usize,
    wanted: &Font,
    text_system: &WindowTextSystem,
) -> Option<Chosen> {
    let run = shaped.runs.get(piece)?;
    let weight = wanted.weight.0.round().clamp(1.0, 1000.0) as u16;
    let italic = wanted.style != FontStyle::Normal;
    let files = FontFiles::system();
    // The text system tells the family; one file can stand for both its
    // regular and its bold, so what was wanted tells the rest.
    if let Some(font) = text_system.get_font_for_id(run.font_id)
        && let Some(found) = files.find(&font.family, weight, italic)
    {
        return Some(found);
    }
    // A font it fell back to, such as an emoji's, has no name here, but its
    // glyphs tell: those that are of one letter alone.
    let text: &str = &shaped.text;
    let mut starts: Vec<usize> = shaped
        .runs
        .iter()
        .flat_map(|run| run.glyphs.iter().map(|glyph| glyph.index))
        .chain([text.len()])
        .collect();
    starts.sort_unstable();
    let mut before = None;
    let letters: Vec<(char, u16)> = run
        .glyphs
        .iter()
        // More glyphs from one place are of what follows the letter.
        .filter(|glyph| before.replace(glyph.index) != Some(glyph.index))
        .filter_map(|glyph| {
            let after = starts.partition_point(|start| *start <= glyph.index);
            let mut letters = text.get(glyph.index..*starts.get(after)?)?.chars();
            let first = letters.next().filter(|letter| !unseen(*letter))?;
            let id = u16::try_from(glyph.id.0).ok().filter(|id| *id != 0)?;
            letters.all(unseen).then_some((first, id))
        })
        .take(4)
        .collect();
    files.recognize(&letters, weight, italic)
}

/// Whether a letter only says how others are to look, such as an emoji in
/// colour, or joins them.
fn unseen(letter: char) -> bool {
    matches!(letter, '\u{200b}'..='\u{200f}' | '\u{fe00}'..='\u{fe0f}' | '\u{e0000}'..='\u{e007f}')
}
