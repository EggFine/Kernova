//! Shared codec for freshly generated and source-preserving workbooks.
//! Only recognize rules whose thresholds we can reproduce.
use kernova_ooxml::xml::{Element, Writer};
use kernova_sheet::analysis::Visual;

pub(crate) fn read(rule: &Element) -> Option<Visual> {
    if rule
        .attr("stopIfTrue")
        .is_some_and(|s| s == "1" || s == "true")
        || rule.child("x:extLst").is_some()
    {
        return None;
    }
    let key = rule.attr("type")?;
    let body = rule.child(&format!("x:{key}"))?;
    let cuts = body
        .children_named("x:cfvo")
        .map(|v| (v.attr("type"), v.attr("val")))
        .collect::<Vec<_>>();
    let mut colors = body.children_named("x:color").map(|c| {
        let s = c.attr("rgb")?;
        if ![6, 8].contains(&s.len()) || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        u32::from_str_radix(&s[s.len() - 6..], 16).ok()
    });
    let ends = matches!(cuts.as_slice(), [(Some("min"), _), (Some("max"), _)]);
    let flag = |k| matches!(body.attr(k), None | Some("1" | "true"));
    match key {
        "dataBar"
            if ends
                && flag("showValue")
                && body.attr("minLength").is_none()
                && body.attr("maxLength").is_none() =>
        {
            Some(Visual::Bar(colors.next()??))
        }
        "colorScale" if ends => Some(Visual::Scale {
            low: colors.next()??,
            high: colors.next()??,
        }),
        "iconSet"
            if flag("showValue")
                && matches!(body.attr("reverse"), None | Some("0" | "false"))
                && body.attr("iconSet") == Some("3Arrows")
                && cuts
                    == [
                        (Some("percent"), Some("0")),
                        (Some("percent"), Some("33")),
                        (Some("percent"), Some("67")),
                    ] =>
        {
            Some(Visual::Arrows)
        }
        _ => None,
    }
}

pub(crate) fn write(w: &mut Writer, rule: Visual, priority: u64) {
    let tag = match rule {
        Visual::Bar(_) => "dataBar",
        Visual::Scale { .. } => "colorScale",
        Visual::Arrows => "iconSet",
    };
    w.open(
        "cfRule",
        &[("type", tag), ("priority", &priority.to_string())],
    );
    if rule == Visual::Arrows {
        w.open(tag, &[("iconSet", "3Arrows")]);
        for val in ["0", "33", "67"] {
            w.empty("cfvo", &[("type", "percent"), ("val", val)]);
        }
    } else {
        w.open(tag, &[]);
        for key in ["min", "max"] {
            w.empty("cfvo", &[("type", key)]);
        }
        let mut color = |c| w.empty("color", &[("rgb", &format!("FF{c:06X}"))]);
        match rule {
            Visual::Scale { low, high } => {
                color(low);
                color(high);
            }
            Visual::Bar(c) => color(c),
            _ => {}
        }
    }
    w.close(tag);
    w.close("cfRule");
}
