//! Changing a slide's transition, and when the show goes on from it.
//!
//! What stays the same is left as it is: another time or another way to go
//! on does not touch an effect Kernova does not know, and another effect
//! leaves the sound.

use crate::transition::{Speed, element, is_effect, is_new, milliseconds};
use kernova_ooxml::tree::{Elem, Item};
use kernova_slides::{Advance, Effect, Transition};

type Way = (Option<Transition>, Advance);

/// The transition of a slide, in alternatives where it is.
pub(super) fn of(root: &Elem) -> Option<&Elem> {
    root.elements().find(|elem| holds_transition(elem))
}

/// Changes the transition of the slide `root` from what it was read as to
/// what it is now. `like` is one with the effect wanted, when Kernova does
/// not know it.
pub(super) fn change(root: &mut Elem, was: Way, now: Way, like: Option<Elem>) {
    if was == now {
        return;
    }
    let place = root.items().iter().position(|item| match item {
        Item::Elem(elem) => holds_transition(elem),
        _ => false,
    });
    let old = place.map(|place| root.items_mut().remove(place));
    let old = old.and_then(|item| match item {
        Item::Elem(elem) => Some(elem),
        _ => None,
    });
    let place = place.unwrap_or_else(|| {
        // Behind the slide itself, ahead of its animations.
        let before = |item: &Item| item.is("p:cSld") || item.is("p:clrMapOvr");
        root.items()
            .iter()
            .rposition(before)
            .map_or(0, |last| last + 1)
    });
    if let Some(new) = changed(root, old, was, now, like) {
        root.items_mut().insert(place, new.into());
    }
}

fn holds_transition(elem: &Elem) -> bool {
    elem.is("p:transition")
        || (elem.is("mc:AlternateContent")
            && elem
                .elements()
                .flat_map(Elem::elements)
                .any(|elem| elem.is("p:transition")))
}

fn changed(root: &Elem, old: Option<Elem>, was: Way, now: Way, like: Option<Elem>) -> Option<Elem> {
    let effect = |way: &Way| {
        way.0
            .map(|transition| (transition.effect, transition.other))
    };
    let same_effect = effect(&was) == effect(&now);
    let same_time = was.0.map(|t| t.seconds) == now.0.map(|t| t.seconds);
    if let Some(mut old) = old.clone().filter(|_| same_effect) {
        each_form(&mut old, &mut |form| set_advance(form, was.1, now.1));
        return match now.0 {
            Some(transition) if !same_time => Some(timed(root, old, &transition)),
            None if says_nothing(&old) => None,
            _ => Some(old),
        };
    }

    // The older form is the base: it has what both have, such as a sound.
    let mut base = None;
    if let Some(mut old) = old {
        let scope = root.scope().clone();
        each_form(&mut old, &mut |form| base = Some(form.portable(&scope)));
    }
    let mut base = base.unwrap_or_else(|| {
        let mut new = Elem::new(root.scope(), "p:transition");
        set_advance(&mut new, Advance::default(), now.1);
        new
    });
    set_advance(&mut base, was.1, now.1);
    base.remove_attr("p14:dur");
    base.items_mut()
        .retain(|item| !matches!(item, Item::Elem(elem) if is_effect(elem.name())));
    if let (Some(mut like), Some(transition)) = (like, &now.0) {
        let sound = base.child("p:sndAc").cloned();
        each_form(&mut like, &mut |form| {
            form.remove("p:sndAc");
            form.remove_attr("advClick");
            form.remove_attr("advTm");
            set_advance(form, Advance::default(), now.1);
            if let Some(sound) = &sound {
                let sound = sound.portable(form.scope());
                form.insert_ordered(sound, &["p:sndAc", "p:extLst"]);
            }
        });
        return Some(timed(root, like, transition));
    }
    let Some(transition) = now.0 else {
        base.remove_attr("spd");
        return (!says_nothing(&base)).then_some(base);
    };
    base.put_attr("spd", Speed::of(transition.seconds).name());
    let effect = effect_in(&base, transition.effect, true);
    base.items_mut().insert(0, effect.into());
    Some(if is_new(&transition) {
        alternatives(root, &base, &transition)
    } else {
        base
    })
}

/// Gives a transition the time of `transition`.
fn timed(root: &Elem, mut unit: Elem, transition: &Transition) -> Elem {
    let mut tells_time = false;
    each_form(&mut unit, &mut |form| {
        form.put_attr("spd", Speed::of(transition.seconds).name());
        if form.attr("p14:dur").is_some() {
            form.set_attr("p14:dur", milliseconds(transition.seconds));
            tells_time = true;
        }
    });
    if tells_time || !is_new(transition) {
        return unit;
    }
    if unit.is("p:transition") {
        return alternatives(root, &unit, transition);
    }
    let mut newest = true;
    each_form(&mut unit, &mut |form| {
        if std::mem::take(&mut newest) {
            form.set_attr("p14:dur", milliseconds(transition.seconds));
        }
    });
    unit
}

/// Goes through the `p:transition` for newer programs and that for older
/// ones, in this order, or the only one.
fn each_form(unit: &mut Elem, f: &mut dyn FnMut(&mut Elem)) {
    if unit.is("p:transition") {
        f(unit);
        return;
    }
    for choice in unit.elements_mut() {
        for form in choice.elements_mut().filter(|e| e.is("p:transition")) {
            f(form);
        }
    }
}

fn set_advance(form: &mut Elem, was: Advance, now: Advance) {
    if was.on_click != now.on_click {
        form.put_attr("advClick", (!now.on_click).then_some("0"));
    }
    if was.after != now.after {
        form.put_attr("advTm", now.after.map(milliseconds).as_deref());
    }
}

fn says_nothing(transition: &Elem) -> bool {
    transition.elements().next().is_none()
        && transition
            .attrs()
            .all(|(name, _)| matches!(name, "spd" | "p14:dur"))
}

fn effect_in(near: &Elem, effect: Effect, old: bool) -> Elem {
    let (name, attrs) = element(effect, old);
    attrs
        .into_iter()
        .fold(Elem::new(near.scope(), name), |elem, (name, value)| {
            elem.with(name, value)
        })
}

/// A transition with a time or an effect that older programs do not know,
/// beside `old`, the one for them.
fn alternatives(root: &Elem, old: &Elem, transition: &Transition) -> Elem {
    let unit = Elem::new(root.scope(), "mc:AlternateContent");
    let mut choice = Elem::new(unit.scope(), "mc:Choice");
    let prefix = choice.prefix_of("p14");
    choice.set_attr("Requires", prefix);
    let mut new = Elem::new(choice.scope(), "p:transition");
    for (name, value) in old.attrs() {
        new.set_attr(name, value);
    }
    *new.items_mut() = old
        .elements()
        .map(|elem| elem.portable(choice.scope()).into())
        .collect();
    new.set_attr("p14:dur", milliseconds(transition.seconds));
    if transition.effect == Effect::Flash && transition.other.is_none() {
        let flash = effect_in(&choice, transition.effect, false);
        if let Some(effect) = new.elements_mut().find(|elem| is_effect(elem.name())) {
            *effect = flash;
        }
    }
    let fallback = Elem::new(unit.scope(), "mc:Fallback").holding(old.clone());
    unit.holding(choice.holding(new)).holding(fallback)
}
