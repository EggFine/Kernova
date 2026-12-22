//! Counting words.

use crate::breaking::is_east_asian;
use kernova_document::Document;

/// Words as Word counts them for Chinese: each Chinese, Japanese or Korean
/// character, plus each run of other letters and digits.
pub fn count_words(doc: &Document) -> usize {
    let mut count = 0;
    for (_, paragraph) in doc.paragraphs() {
        let mut in_word = false;
        for run in &paragraph.runs {
            for ch in run.text.chars() {
                if is_east_asian(ch) && ch.is_alphanumeric() {
                    count += 1;
                    in_word = false;
                } else if ch.is_alphanumeric() {
                    if !in_word {
                        count += 1;
                    }
                    in_word = true;
                } else {
                    in_word = false;
                }
            }
        }
    }
    count
}
