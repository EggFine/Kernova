//! Holding the tools to a part of a file: what the user brought along to a
//! question to the assistant.
//!
//! Two things keep a call to the part. It is worked out on the part by
//! itself, in which the rest of the file is not there to be read or named;
//! and an edit goes through only if it leaves the rest of the file as it
//! was, and does in the part what it does there when the rest is not there,
//! so that nothing outside gets into the part either.

use super::args::ToolError;
use super::registry::{File, Open, Prepared, PreparedEdit, prepare};
use serde_json::{Map, Value};

/// A part of a file, or all of it.
pub trait Scope<F: File> {
    /// The part by itself; `None` for the whole file.
    fn alone(&self, file: &F) -> Alone<F>;

    /// Whether an edit that led from `before` to `after` may be made, or
    /// what to tell the model. `alone` is the part by itself after the same
    /// edit.
    fn check(&self, before: &F, after: &F, alone: Option<&F>) -> Result<(), &'static str>;

    /// What to leave out of the answer to an edit that led from `before` to
    /// `after`: an answer worked out on the whole file may list all of it.
    fn untold(&self, before: &F, after: &F) -> Untold;

    /// Takes in what an edit added.
    fn grow(&mut self, before: &F, after: &F);
}

/// Tells the entries of lists in an answer that are not of a part.
pub struct Untold(Option<Outside>);

type Outside = Box<dyn Fn(&Map<String, Value>) -> bool>;

impl Untold {
    /// With all of the file brought along.
    pub const NOTHING: Untold = Untold(None);

    pub fn entries(outside: impl Fn(&Map<String, Value>) -> bool + 'static) -> Self {
        Untold(Some(Box::new(outside)))
    }

    fn leave_out(&self, answer: &mut Value) {
        let Some(outside) = &self.0 else {
            return;
        };
        match answer {
            Value::Array(entries) => {
                entries.retain(|entry| !entry.as_object().is_some_and(outside));
                entries.iter_mut().for_each(|entry| self.leave_out(entry));
            }
            Value::Object(fields) => fields.values_mut().for_each(|value| self.leave_out(value)),
            _ => {}
        }
    }
}

/// What a [`Scope`] leaves of a file.
pub enum Alone<F> {
    /// All of it.
    Whole,
    Part(Box<F>),
    /// The part is not in the file any more; what to tell the model.
    Gone(&'static str),
}

/// [`prepare`] for a call that has to stay in `scope`.
pub fn prepare_within<F: File>(
    scope: &impl Scope<F>,
    tool: &str,
    arguments: &Value,
    open: &Open<'_, F>,
) -> Result<Prepared<F>, ToolError> {
    let part = match scope.alone(open.content) {
        Alone::Whole => None,
        Alone::Part(part) => Some(part),
        Alone::Gone(why) => return Err(ToolError::new(why)),
    };
    let inside = part.as_deref().map(|part| Open {
        content: part,
        whole: part,
        selection: open.selection.clone(),
        // Of the whole file, not of the part.
        file_name: None,
        modified: open.modified,
        headless: open.headless,
        agent: open.agent.clone(),
    });
    let prepared = prepare(tool, arguments, inside.as_ref().unwrap_or(open))?;
    let Prepared::Edit(edit) = prepared else {
        return Ok(prepared);
    };
    let alone = made(inside.as_ref().unwrap_or(open).content, edit)?;
    let Some(inside) = &inside else {
        scope
            .check(open.content, &alone, None)
            .map_err(ToolError::new)?;
        return prepare(tool, arguments, open);
    };
    // Worked out on the whole file, places are counted among all the others
    // and the answer tells what formulas show. Worked out on the part, a
    // call for everything there is, such as one replacing a word, stays in
    // the part.
    let mut refusal = ToolError::new("Not done.");
    for on in [open, inside] {
        let made = prepare(tool, arguments, on).and_then(|prepared| match prepared {
            Prepared::Edit(edit) => made(open.content, edit),
            _ => Err(ToolError::new("Not an edit.")),
        });
        let checked = made.and_then(|after| {
            scope
                .check(open.content, &after, Some(&alone))
                .map_err(ToolError::new)?;
            Ok(scope.untold(open.content, &after))
        });
        match checked {
            Ok(untold) => {
                return Ok(match prepare(tool, arguments, on)? {
                    Prepared::Edit(edit) => Prepared::Edit(PreparedEdit::new(move |tx| {
                        let mut answer = edit.apply(tx)?;
                        untold.leave_out(&mut answer);
                        Ok(answer)
                    })),
                    other => other,
                });
            }
            Err(error) => refusal = error,
        }
    }
    Err(refusal)
}

/// A copy of the file with an edit made.
fn made<F: File>(file: &F, edit: PreparedEdit<F>) -> Result<F, ToolError> {
    let mut after = file.clone();
    match after.make(edit) {
        Ok(_) => Ok(after),
        Err(error) => Err(ToolError::new(format!("Not done: {error}"))),
    }
}

/// Whether the items outside a part are in `after` as they were in
/// `before`, one after the other as they were, whatever is new or has moved
/// between them.
pub(super) fn others_kept<T: PartialEq, Id: PartialEq>(
    before: &[T],
    after: &[T],
    id: impl Fn(&T) -> Id,
    inside: impl Fn(&Id) -> bool,
) -> bool {
    let others = before.iter().filter(|item| !inside(&id(item)));
    let kept = after.iter().filter(|item| {
        let id_now = id(item);
        !inside(&id_now) && before.iter().any(|was| id(was) == id_now)
    });
    others.eq(kept)
}
