//! Changing an element of a file into what is wanted now, without losing
//! what the file says besides.
//!
//! What was read from the file and what is wanted now are both written as
//! Kernova writes them. Where these two differ, the file's own markup is
//! changed; all else in it stays.

use crate::tree::{Elem, Item};

/// What there is to know of a vocabulary.
pub struct Rules {
    /// The children of an element, by its name, in the order the schema
    /// wants them; none for an element whose children have no order.
    pub order: fn(&str) -> &'static [&'static str],
    /// Elements of which there is one at a time, in one place.
    pub either: &'static [&'static [&'static str]],
    /// Whether an element is changed as a whole, from the first to the
    /// second, and not by what in it differs.
    pub whole: fn(&Elem, &Elem) -> bool,
    /// Whether an element only holds settings, so that what the file has in
    /// one stays beside new ones even where none of it was known.
    pub settings: fn(&str) -> bool,
    /// The attributes of an element that say the same as one of its others,
    /// or overrule it, and go when that changes.
    pub rivals: fn(&str, &str) -> &'static [&'static str],
}

impl Rules {
    /// The names that stand in one place with this one, itself among them.
    fn alternatives<'a>(&self, name: &'a &'a str) -> &'a [&'a str] {
        self.either
            .iter()
            .find(|names| names.contains(name))
            .map_or(std::slice::from_ref(name), |names| names)
    }

    /// Changes the element `file` where `now` differs from `was`. All three
    /// are of one name, and hold their children in this `order`.
    pub fn merge(&self, file: &mut Elem, was: &Elem, now: &Elem, order: &[&str]) {
        let names = was.attrs().chain(now.attrs()).map(|(name, _)| name);
        for name in names {
            if was.attr(name) != now.attr(name) {
                file.put_attr(name, now.attr(name));
                for rival in (self.rivals)(now.name(), name) {
                    file.put_attr(rival, now.attr(rival));
                }
            }
        }
        for old in was.elements() {
            let name = old.name();
            let others = self.alternatives(&name);
            if !now.elements().any(|elem| others.contains(&elem.name())) {
                others.iter().for_each(|name| file.remove(name));
            }
        }
        for new in now.elements() {
            self.merge_child(file, was, new, order);
        }
    }

    /// Changes what `file` holds of the name of `now`, or stands in its
    /// place, from what is in `was` to `now`.
    fn merge_child(&self, file: &mut Elem, was: &Elem, now: &Elem, order: &[&str]) {
        let name = now.name();
        let old = was.child(name);
        if old.is_some_and(|old| old.to_xml() == now.to_xml()) {
            return;
        }
        if let Some(own) = file.child_mut(name) {
            if let Some(old) = old.filter(|old| !(self.whole)(old, now)) {
                self.merge(own, old, now, (self.order)(name));
                return;
            }
            // What the file says in attributes that Kernova does not know
            // stays beside what is new.
            let is_simple = |elem: &Elem| elem.items().is_empty();
            if old.is_none() && (is_simple(own) && is_simple(now) || (self.settings)(name)) {
                let nothing = Elem::new(now.scope(), name);
                self.merge(own, &nothing, now, (self.order)(name));
                return;
            }
        }
        let others = self.alternatives(&name);
        let is_other =
            |item: &Item| matches!(item, Item::Elem(elem) if others.contains(&elem.name()));
        let place = file.items().iter().position(is_other);
        others.iter().for_each(|name| file.remove(name));
        let new = now.portable(file.scope());
        match place {
            Some(place) if place <= file.items().len() => {
                file.items_mut().insert(place, new.into())
            }
            _ => file.insert_ordered(new, order),
        }
    }
}
