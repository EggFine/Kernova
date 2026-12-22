//! Transitions: a slide's `p:transition`.
//!
//! What came with PowerPoint 2010, such as a time to the hundredth of a
//! second, is in alternatives: `mc:Choice` holds the transition for
//! programs that know of it, and `mc:Fallback` one for those that do not.

use crate::units::parse_number;
use crate::xml::{Element, Writer};
use kernova_slides::{
    Advance, Effect, MAX_ADVANCE_SECONDS, MAX_TRANSITION_SECONDS, OtherEffect, Side, Transition,
    Way,
};

pub(crate) const NS_MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
pub(crate) const NS_P14: &str = "http://schemas.microsoft.com/office/powerpoint/2010/main";

/// A slide's transition as it was read.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Shown {
    pub transition: Option<Transition>,
    pub advance: Advance,
    /// Whether the file has more: an effect Kernova does not know, for which
    /// another one stands in, or a sound.
    pub has_more: bool,
}

/// Reads the transition of a `p:sld`.
pub(crate) fn read(slide: &Element) -> Shown {
    // The newest form first.
    let mut forms: Vec<&Element> = Vec::new();
    for elem in slide.elements() {
        if elem.is("p:transition") {
            forms.push(elem);
        } else if elem.is("mc:AlternateContent") {
            let choices = elem.elements().flat_map(Element::elements);
            forms.extend(choices.filter(|elem| elem.is("p:transition")));
        }
    }
    let Some(newest) = forms.first() else {
        return Shown::default();
    };
    let milliseconds = |value: &str| parse_number(value).map(|value| (value / 1000.0) as f32);
    let flag = |value: &str| !matches!(value.trim(), "0" | "false" | "off");
    let advance = Advance {
        on_click: newest.attr("advClick").is_none_or(flag),
        after: newest
            .attr("advTm")
            .and_then(milliseconds)
            .map(|after| after.clamp(0.0, MAX_ADVANCE_SECONDS)),
    };
    let transition = effect_of(newest).map(|elem| {
        let known = effect(elem);
        // What older programs show stands in for one that is not known.
        let older = || forms.iter().find_map(|form| effect(effect_of(form)?));
        let effect = known.or_else(older).unwrap_or(Effect::Fade {
            through_black: false,
        });
        let seconds = newest.attr("p14:dur").and_then(milliseconds);
        let seconds = seconds.unwrap_or_else(|| Speed::of_name(newest.attr("spd")).seconds());
        Transition {
            effect,
            seconds: seconds.clamp(0.01, MAX_TRANSITION_SECONDS),
            other: known.is_none().then(|| number(elem)),
        }
    });
    let has_more = newest.child("p:sndAc").is_some()
        || transition.is_some_and(|transition| transition.other.is_some());
    Shown {
        transition,
        advance,
        has_more,
    }
}

/// The element of a transition that says what it does.
fn effect_of(transition: &Element) -> Option<&Element> {
    transition.elements().find(|elem| is_effect(&elem.name))
}

/// Whether a child of `p:transition` is its effect.
pub(crate) fn is_effect(name: &str) -> bool {
    !matches!(name, "p:sndAc" | "p:extLst")
}

fn effect(elem: &Element) -> Option<Effect> {
    let through_black = elem
        .attr("thruBlk")
        .is_some_and(|value| matches!(value.trim(), "1" | "true" | "on"));
    // Directions say where things move to.
    let to = || way(elem.attr("dir").unwrap_or("l").trim());
    let from = || to().map(opposite);
    let side = || {
        Some(match from()? {
            Way::Left => Side::Left,
            Way::Right => Side::Right,
            Way::Top => Side::Top,
            Way::Bottom => Side::Bottom,
            _ => return None,
        })
    };
    Some(match elem.name.as_str() {
        "p:cut" => Effect::Cut { through_black },
        "p:fade" => Effect::Fade { through_black },
        "p:push" => Effect::Push { from: side()? },
        "p:wipe" => Effect::Wipe { from: side()? },
        "p:split" => Effect::Split {
            vertical: elem.attr("orient") == Some("vert"),
            outward: elem.attr("dir") != Some("in"),
        },
        "p:pull" => Effect::Uncover { to: to()? },
        "p:cover" => Effect::Cover { from: from()? },
        "p14:flash" => Effect::Flash,
        _ => return None,
    })
}

/// The number of an effect that is not known: a hash (FNV-1a) of what it
/// says.
fn number(elem: &Element) -> OtherEffect {
    fn add(hash: &mut u32, text: &str) {
        for byte in text.bytes().chain([0]) {
            *hash = (*hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
        }
    }
    fn add_elem(hash: &mut u32, elem: &Element) {
        add(hash, &elem.name);
        let mut attrs: Vec<_> = elem.attrs.iter().collect();
        attrs.sort();
        for (name, value) in attrs {
            add(hash, name);
            add(hash, value);
        }
        for inner in elem.elements() {
            add_elem(hash, inner);
        }
        add(hash, "");
    }
    let mut hash = 0x811c_9dc5;
    add_elem(&mut hash, elem);
    OtherEffect(hash)
}

const WAYS: [(&str, Way); 8] = [
    ("l", Way::Left),
    ("r", Way::Right),
    ("u", Way::Top),
    ("d", Way::Bottom),
    ("lu", Way::TopLeft),
    ("ru", Way::TopRight),
    ("ld", Way::BottomLeft),
    ("rd", Way::BottomRight),
];

fn way(name: &str) -> Option<Way> {
    WAYS.iter().find(|(known, _)| *known == name).map(|w| w.1)
}

fn way_name(way: Way) -> &'static str {
    WAYS.iter()
        .find(|(_, known)| *known == way)
        .map_or("l", |w| w.0)
}

fn opposite(way: Way) -> Way {
    match way {
        Way::Left => Way::Right,
        Way::Right => Way::Left,
        Way::Top => Way::Bottom,
        Way::Bottom => Way::Top,
        Way::TopLeft => Way::BottomRight,
        Way::TopRight => Way::BottomLeft,
        Way::BottomLeft => Way::TopRight,
        Way::BottomRight => Way::TopLeft,
    }
}

/// The speeds that are all older programs know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Speed {
    Slow,
    Medium,
    Fast,
}

impl Speed {
    fn of_name(name: Option<&str>) -> Speed {
        match name {
            Some("slow") => Speed::Slow,
            Some("med") => Speed::Medium,
            _ => Speed::Fast,
        }
    }

    /// The one nearest to a time.
    pub fn of(seconds: f32) -> Speed {
        if seconds <= 0.6 {
            Speed::Fast
        } else if seconds <= 0.85 {
            Speed::Medium
        } else {
            Speed::Slow
        }
    }

    /// How long PowerPoint takes at this speed.
    pub fn seconds(self) -> f32 {
        match self {
            Speed::Slow => 1.0,
            Speed::Medium => 0.75,
            Speed::Fast => 0.5,
        }
    }

    /// Its name; the last one is what no name means.
    pub fn name(self) -> Option<&'static str> {
        match self {
            Speed::Slow => Some("slow"),
            Speed::Medium => Some("med"),
            Speed::Fast => None,
        }
    }
}

pub(crate) fn milliseconds(seconds: f32) -> String {
    ((f64::from(seconds) * 1000.0).round() as i64).to_string()
}

/// Whether older programs cannot be told all of a transition.
pub(crate) fn is_new(transition: &Transition) -> bool {
    transition.effect == Effect::Flash
        || milliseconds(transition.seconds) != milliseconds(Speed::of(transition.seconds).seconds())
}

/// An effect's element and its attributes. `old` for one that programs
/// from before PowerPoint 2010 know.
pub(crate) fn element(
    effect: Effect,
    old: bool,
) -> (&'static str, Vec<(&'static str, &'static str)>) {
    let black = |through_black: bool| {
        if through_black {
            vec![("thruBlk", "1")]
        } else {
            Vec::new()
        }
    };
    let dir = |to: Way| match way_name(to) {
        "l" => Vec::new(),
        name => vec![("dir", name)],
    };
    match effect {
        Effect::Cut { through_black } => ("p:cut", black(through_black)),
        Effect::Fade { through_black } => ("p:fade", black(through_black)),
        Effect::Push { from } => ("p:push", dir(opposite(from.into()))),
        Effect::Wipe { from } => ("p:wipe", dir(opposite(from.into()))),
        Effect::Split { vertical, outward } => {
            let mut attrs = Vec::new();
            if vertical {
                attrs.push(("orient", "vert"));
            }
            if !outward {
                attrs.push(("dir", "in"));
            }
            ("p:split", attrs)
        }
        Effect::Uncover { to } => ("p:pull", dir(to)),
        Effect::Cover { from } => ("p:cover", dir(opposite(from))),
        Effect::Flash if old => ("p:fade", Vec::new()),
        Effect::Flash => ("p14:flash", Vec::new()),
    }
}

/// Writes the transition of a slide that is not from a file.
pub(crate) fn write(w: &mut Writer, transition: Option<&Transition>, advance: &Advance) {
    if transition.is_none() && *advance == Advance::default() {
        return;
    }
    let after = advance.after.map(milliseconds);
    let duration = transition.map(|transition| milliseconds(transition.seconds));
    let form = |w: &mut Writer, old: bool| {
        let speed = transition.and_then(|t| Speed::of(t.seconds).name());
        let mut attrs = Vec::new();
        attrs.extend(speed.map(|speed| ("spd", speed)));
        if let Some(duration) = duration.as_deref().filter(|_| !old) {
            attrs.push(("p14:dur", duration));
        }
        if !advance.on_click {
            attrs.push(("advClick", "0"));
        }
        attrs.extend(after.as_deref().map(|after| ("advTm", after)));
        let Some(transition) = transition else {
            w.empty("p:transition", &attrs);
            return;
        };
        w.open("p:transition", &attrs);
        let (name, attrs) = element(transition.effect, old);
        w.empty(name, &attrs);
        w.close("p:transition");
    };
    if !transition.is_some_and(is_new) {
        form(w, true);
        return;
    }
    w.open("mc:AlternateContent", &[("xmlns:mc", NS_MC)]);
    w.open("mc:Choice", &[("xmlns:p14", NS_P14), ("Requires", "p14")]);
    form(w, false);
    w.close("mc:Choice");
    w.open("mc:Fallback", &[]);
    form(w, true);
    w.close("mc:Fallback");
    w.close("mc:AlternateContent");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::parse;

    fn slide(content: &str) -> Element {
        let ns = "http://schemas.openxmlformats.org/presentationml/2006/main";
        parse(format!("<p:sld xmlns:p=\"{ns}\">{content}</p:sld>").as_bytes()).unwrap()
    }

    fn written(transition: Option<Transition>, advance: Advance) -> String {
        let mut w = Writer::fragment();
        write(&mut w, transition.as_ref(), &advance);
        w.finish()
    }

    #[test]
    fn every_option_reads_back_as_it_was_written() {
        let waits = [
            Advance::default(),
            Advance {
                on_click: false,
                after: Some(12.5),
            },
        ];
        for effect in Effect::ALL.into_iter().flat_map(Effect::options) {
            for seconds in [0.01, 0.5, 0.7, 0.75, 1.0, 1.25, 59.99] {
                for advance in waits {
                    let transition = Some(Transition {
                        effect,
                        seconds,
                        other: None,
                    });
                    let markup = written(transition, advance);
                    let shown = Shown {
                        transition,
                        advance,
                        has_more: false,
                    };
                    assert_eq!(read(&slide(&markup)), shown, "{markup}");
                    let is_new = markup.contains("Requires=\"p14\"");
                    assert_eq!(is_new, markup.contains("mc:Fallback"));
                    assert_eq!(is_new, markup.contains("p14:dur"));
                }
            }
        }
        for advance in waits {
            let shown = read(&slide(&written(None, advance)));
            assert_eq!((shown.transition, shown.advance), (None, advance));
        }
        assert_eq!(written(None, Advance::default()), "");
    }

    #[test]
    fn directions_are_those_of_powerpoint() {
        let read = |content: &str| {
            let transition = format!("<p:transition spd=\"slow\">{content}</p:transition>");
            read(&slide(&transition)).transition.unwrap().effect
        };
        // 自底部, 自右侧, 向左, 自右侧 and 中央向左右展开.
        assert_eq!(
            read("<p:push dir=\"u\"/>"),
            Effect::Push { from: Side::Bottom }
        );
        assert_eq!(read("<p:wipe/>"), Effect::Wipe { from: Side::Right });
        assert_eq!(read("<p:pull/>"), Effect::Uncover { to: Way::Left });
        assert_eq!(read("<p:cover/>"), Effect::Cover { from: Way::Right });
        assert_eq!(
            read("<p:cover dir=\"rd\"/>"),
            Effect::Cover { from: Way::TopLeft }
        );
        assert_eq!(
            read("<p:split orient=\"vert\"/>"),
            Effect::Split {
                vertical: true,
                outward: true
            }
        );
    }

    #[test]
    fn what_is_not_known_shows_as_what_older_programs_show() {
        let shown = read(&slide("<p:transition><p:dissolve/></p:transition>"));
        let fade = |through_black| Effect::Fade { through_black };
        let dissolve = shown.transition.unwrap();
        assert_eq!(dissolve.effect, fade(false));
        assert!(shown.has_more);
        let shown = read(&slide(&format!(
            "<mc:AlternateContent xmlns:mc=\"{NS_MC}\"><mc:Choice xmlns:p14=\"{NS_P14}\" Requires=\"p14\"><p:transition spd=\"slow\" p14:dur=\"1600\" advTm=\"3000\"><p14:gallery dir=\"l\"/></p:transition></mc:Choice><mc:Fallback><p:transition spd=\"slow\" advTm=\"3000\"><p:fade thruBlk=\"1\"/></p:transition></mc:Fallback></mc:AlternateContent>"
        )));
        let transition = shown.transition.unwrap();
        assert_eq!((transition.effect, transition.seconds), (fade(true), 1.6));
        assert_eq!(shown.advance.after, Some(3.0));
        assert!(shown.has_more);
        assert!(dissolve.other.is_some() && transition.other.is_some());
        assert_ne!(dissolve.other, transition.other);
        // LibreOffice writes one without an effect for every slide.
        let shown = read(&slide("<p:transition spd=\"slow\"/>"));
        assert_eq!(shown, Shown::default());
    }
}
