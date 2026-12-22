//! Bulleted and numbered lists.

use super::{EditKind, Editor};
use crate::actions::*;
use gpui_kit::{Context, Window};
use kernova_document::{BlockId, ListKind, ListRef, MAX_LIST_LEVEL};

impl Editor {
    fn toggle_list(&mut self, kind: ListKind, window: &mut Window, cx: &mut Context<Self>) {
        let blocks = self.selected_blocks();
        let doc = &self.doc;
        let kind_of = |id: &BlockId| {
            doc.paragraph(*id)
                .and_then(|p| p.list)
                .and_then(|list| doc.list(list.list))
                .map(|list| list.kind)
        };
        let all_in = blocks.iter().all(|id| kind_of(id) == Some(kind));
        // Continue the list just above, if it is of the same kind.
        let reuse = blocks
            .first()
            .and_then(|first| self.neighbour_block(*first, false))
            .and_then(|above| self.doc.paragraph(above).and_then(|p| p.list))
            .filter(|list| self.doc.list(list.list).map(|l| l.kind) == Some(kind))
            .map(|list| list.list);
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            if all_in {
                for id in blocks {
                    tx.set_list(id, None)?;
                }
                return Ok(selection);
            }
            let list = match reuse {
                Some(list) => list,
                None => tx.define_list(match kind {
                    ListKind::Bullet => kernova_document::ListDef::bullet(),
                    ListKind::Ordered => kernova_document::ListDef::ordered(1),
                })?,
            };
            for id in blocks {
                let level = tx
                    .doc()
                    .paragraph(id)
                    .and_then(|p| p.list)
                    .map_or(0, |list| list.level);
                tx.set_list(id, Some(ListRef { list, level }))?;
            }
            Ok(selection)
        });
    }

    /// Moves list items a level deeper or shallower. Returns false if the
    /// selection holds no list items.
    pub(super) fn change_list_level(
        &mut self,
        deeper: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let blocks: Vec<BlockId> = self
            .selected_blocks()
            .into_iter()
            .filter(|id| self.doc.paragraph(*id).is_some_and(|p| p.list.is_some()))
            .collect();
        if blocks.is_empty() {
            return false;
        }
        self.edit(EditKind::Other, window, cx, |tx, selection| {
            for id in blocks {
                let Some(list) = tx.doc().paragraph(id).and_then(|p| p.list) else {
                    continue;
                };
                let level = if deeper {
                    Some((list.level + 1).min(MAX_LIST_LEVEL))
                } else {
                    list.level.checked_sub(1)
                };
                tx.set_list(id, level.map(|level| ListRef { level, ..list }))?;
            }
            Ok(selection)
        });
        true
    }

    pub fn toggle_bullet_list(
        &mut self,
        _: &ToggleBulletList,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_list(ListKind::Bullet, window, cx);
    }

    pub fn toggle_numbered_list(
        &mut self,
        _: &ToggleNumberedList,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_list(ListKind::Ordered, window, cx);
    }
}
