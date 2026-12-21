//! Hyperlinks: which text a link covers, how an address is written, and
//! which addresses Kernova opens.

use kernova_document::{Paragraph, RunProps, StyleId};
use std::ops::Range;

/// A link as the 插入链接 dialog edits it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LinkDraft {
    /// The text the link shows. `None` when the selection spans paragraphs
    /// or holds pictures: the dialog then links the selection as it is.
    pub text: Option<String>,
    /// The address of the link being edited, `None` for a new one.
    pub address: Option<String>,
}

/// The link around `offset` in `paragraph`: the byte range of the text it
/// covers and its address. The character after `offset` counts first, then
/// the one before it.
pub(crate) fn link_range(paragraph: &Paragraph, offset: usize) -> Option<(Range<usize>, String)> {
    let mut spans = Vec::with_capacity(paragraph.runs.len());
    let mut start = 0;
    for run in &paragraph.runs {
        let end = start + run.text.len();
        spans.push((start, end, run.props.link.as_deref()));
        start = end;
    }
    let index = spans
        .iter()
        .position(|&(start, end, link)| link.is_some() && start <= offset && offset < end)
        .or_else(|| {
            spans
                .iter()
                .position(|&(start, end, link)| link.is_some() && start < offset && offset <= end)
        })?;
    let link = spans[index].2?;
    let mut first = index;
    while first > 0 && spans[first - 1].2 == Some(link) {
        first -= 1;
    }
    let mut last = index;
    while last + 1 < spans.len() && spans[last + 1].2 == Some(link) {
        last += 1;
    }
    Some((spans[first].0..spans[last].1, link.to_owned()))
}

/// Whether text typed at `offset` would land within a link, not at either
/// end of it: only then does it join the link, as in Word.
pub(crate) fn is_inside_link(paragraph: &Paragraph, offset: usize) -> bool {
    link_range(paragraph, offset)
        .is_some_and(|(range, _)| range.start < offset && offset < range.end)
}

/// Makes text a link to `address`, in the hyperlink style.
pub(crate) fn link(props: &mut RunProps, address: &str) {
    props.link = Some(address.to_owned());
    props.style = Some(StyleId::HYPERLINK);
}

/// Makes text plain again: no link, and not in the hyperlink style.
pub(crate) fn unlink(props: &mut RunProps) {
    props.link = None;
    if props.style.as_ref() == Some(&StyleId::HYPERLINK) {
        props.style = None;
    }
}

/// An address as typed, written out: `www.example.com` becomes
/// `https://www.example.com` and `ada@example.com` a mail link, as Word
/// does. Empty when nothing was typed.
pub fn normalize_address(typed: &str) -> String {
    let typed = typed.trim();
    if typed.is_empty() || has_scheme(typed) {
        return typed.to_owned();
    }
    if typed.contains('@') && !typed.contains('/') {
        return format!("mailto:{typed}");
    }
    format!("https://{typed}")
}

fn has_scheme(address: &str) -> bool {
    match address.split_once(':') {
        Some((scheme, _)) => {
            !scheme.is_empty()
                && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
                && scheme.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
                // `localhost:8080` and the like are hosts, not schemes.
                && !scheme.contains('.')
                && !address[scheme.len() + 1..].starts_with(|c: char| c.is_ascii_digit())
        }
        None => false,
    }
}

/// Whether Kernova opens `address` when the link is Ctrl+clicked: web pages
/// and mail only, so that a document cannot start a program or open a
/// file through a link.
pub fn opens(address: &str) -> bool {
    let lower = address.trim().to_ascii_lowercase();
    ["https://", "http://", "mailto:"]
        .iter()
        .any(|scheme| lower.starts_with(scheme) && lower.len() > scheme.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernova_document::Run;

    fn linked(text: &str, address: &str) -> Run {
        let mut props = RunProps::default();
        link(&mut props, address);
        Run::styled(text, props)
    }

    #[test]
    fn a_link_covers_its_runs_and_only_them() {
        let mut paragraph = Paragraph::with_text("见");
        paragraph.runs.push(linked("官网", "https://a.example"));
        paragraph.runs.push(linked("首页", "https://a.example"));
        paragraph.runs.push(Run::new("。"));
        let start = "见".len();
        let end = start + "官网首页".len();
        let expected = Some((start..end, "https://a.example".to_owned()));
        // From either end, and from inside.
        assert_eq!(link_range(&paragraph, start), expected);
        assert_eq!(link_range(&paragraph, end), expected);
        assert_eq!(link_range(&paragraph, start + "官".len()), expected);
        assert_eq!(link_range(&paragraph, 0), None);
        assert!(is_inside_link(&paragraph, start + "官".len()));
        assert!(!is_inside_link(&paragraph, start));
        assert!(!is_inside_link(&paragraph, end));
    }

    #[test]
    fn unlinking_keeps_other_formatting() {
        let mut props = RunProps {
            bold: Some(true),
            ..RunProps::default()
        };
        link(&mut props, "https://a.example");
        unlink(&mut props);
        assert_eq!(props.link, None);
        assert_eq!(props.style, None);
        assert_eq!(props.bold, Some(true));
    }

    #[test]
    fn addresses_are_written_out_as_in_word() {
        assert_eq!(
            normalize_address(" www.example.com "),
            "https://www.example.com"
        );
        assert_eq!(
            normalize_address("https://example.com/a"),
            "https://example.com/a"
        );
        assert_eq!(
            normalize_address("ada@example.com"),
            "mailto:ada@example.com"
        );
        assert_eq!(
            normalize_address("localhost:8080"),
            "https://localhost:8080"
        );
        assert_eq!(normalize_address("file:///C:/a.txt"), "file:///C:/a.txt");
        assert_eq!(normalize_address(""), "");
    }

    #[test]
    fn only_web_and_mail_links_open() {
        assert!(opens("https://example.com"));
        assert!(opens("HTTP://example.com"));
        assert!(opens("mailto:ada@example.com"));
        assert!(!opens("file:///C:/Windows/System32/calc.exe"));
        assert!(!opens("javascript:alert(1)"));
        assert!(!opens("ms-settings:"));
        assert!(!opens("https://"));
    }
}
