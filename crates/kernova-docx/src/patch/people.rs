//! Taking the names of people out of a file, once it is to hold no personal
//! information.

use crate::DocxError;
use kernova_document::NO_ONE;
use kernova_ooxml::edit::Editor;
use kernova_ooxml::tree::Edit;

/// Makes everyone who changed something or commented on it the same nobody,
/// all over the file, also in what Kernova does not show: in footnotes, text
/// boxes and tables. When they did it goes as well.
pub(super) fn take_out(editor: &mut Editor<'_>, main: &str) -> Result<(), DocxError> {
    let is_text = |part: &String| {
        let kind = editor.content_type(part);
        kind.is_some_and(|kind| kind.contains("wordprocessingml") && kind.ends_with("+xml"))
    };
    let parts: Vec<String> = editor.parts().into_iter().filter(is_text).collect();
    for part in parts {
        // One that cannot be read says nothing.
        let Ok(Some(mut tree)) = editor.tree(&part, &[]) else {
            continue;
        };
        let mut is_changed = false;
        tree.root.edit(&mut |elem| {
            let is_dated = elem.attr("w16cex:dateUtc").is_some();
            if elem.attr("w:author").is_none() && !is_dated {
                return Edit::Keep;
            }
            let mut elem = elem.clone();
            if elem.attr("w:author").is_some() {
                elem.set_attr("w:author", NO_ONE);
            }
            if elem.attr("w:initials").is_some() {
                elem.set_attr("w:initials", NO_ONE);
            }
            for name in ["w:date", "w16du:dateUtc", "w16cex:dateUtc"] {
                elem.remove_attr(name);
            }
            is_changed = true;
            Edit::Change(elem)
        });
        if is_changed {
            editor.put_tree(&part, &tree)?;
        }
    }
    editor.unrelate(main, |rel| rel.kind.ends_with("/people"))?;
    editor.set_core_properties(&[("cp:lastModifiedBy", None)])?;
    if let Some(part) = editor.related("", "/extended-properties")?
        && let Ok(Some(mut tree)) = editor.tree(&part, &[])
    {
        let count = tree.root.items().len();
        for name in ["Manager", "Company"] {
            tree.root.items_mut().retain(|item| {
                let elem = item.as_elem();
                !elem.is_some_and(|elem| elem.name().rsplit([':', '}']).next() == Some(name))
            });
        }
        if tree.root.items().len() != count {
            editor.put_tree(&part, &tree)?;
        }
    }
    Ok(())
}
