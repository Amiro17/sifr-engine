//! Charts laid out like formulas: bars and axes are rules, numbers and
//! labels are glyphs. So a chart writes, grows, fades and morphs like text
//! (bars pair in order and move), and each bar is a part (`bar1`, ...)
//! that clips can bring in or highlight.

use crate::display::Paint;
use crate::document::Value;
use crate::scene::NodeState;
use crate::typeset::{self, Formula, FormulaPart, Item};

fn number(node: &NodeState, name: &str, fallback: f64) -> f64 {
    node.prop(name)
        .and_then(Value::as_number)
        .filter(|v| v.is_finite())
        .unwrap_or(fallback)
}

fn text<'a>(node: &'a NodeState, name: &str) -> Option<&'a str> {
    match node.prop(name) {
        Some(Value::Text(s)) => Some(s.as_str()),
        _ => None,
    }
}

/// A round step for about `count` ticks over `span`: 1, 2 or 5 times a
/// power of ten.
pub fn nice_step(span: f64, count: f64) -> f64 {
    if !(span > 0.0 && span.is_finite()) {
        return 1.0;
    }
    let raw = span / count.max(1.0);
    let power = 10f64.powf(raw.log10().floor());
    let k = raw / power;
    power
        * if k <= 1.0 {
            1.0
        } else if k <= 2.0 {
            2.0
        } else if k <= 5.0 {
            5.0
        } else {
            10.0
        }
}

/// A number with `decimals` digits after the point, with a true minus
/// sign (and never "-0").
fn number_text(v: f64, decimals: usize) -> String {
    let s = format!("{v:.decimals$}");
    let s = if s.starts_with('-') && s[1..].chars().all(|c| c == '0' || c == '.') {
        s[1..].to_owned()
    } else {
        s
    };
    s.replace('-', "\u{2212}")
}

/// Move a formula's items by (dx, dy) into `out`, its parts with them.
pub(crate) fn place(out: &mut Formula, f: Formula, dx: f64, dy: f64) {
    let base = out.items.len();
    out.parts.extend(f.parts.into_iter().map(|p| FormulaPart {
        name: p.name,
        items: p.items.start + base..p.items.end + base,
    }));
    for item in f.items {
        out.items.push(match item {
            Item::Glyph {
                glyph,
                key,
                x,
                y,
                scale,
                color,
            } => Item::Glyph {
                glyph,
                key,
                x: x + dx,
                y: y + dy,
                scale,
                color,
            },
            Item::Rule { x, y, w, h, color } => Item::Rule {
                x: x + dx,
                y: y + dy,
                w,
                h,
                color,
            },
            Item::Mark {
                shape,
                x,
                y,
                w,
                h,
                thickness,
                color,
            } => Item::Mark {
                shape,
                x: x + dx,
                y: y + dy,
                w,
                h,
                thickness,
                color,
            },
        });
    }
}

/// A bar chart: `values` as bars over a value axis, `labels` (TeX, `&`
/// between them) under the bars, the values on top if `showValues`. The
/// chart is `width` x `height` scene units, set in em of `size` (its
/// labels' size). Parts: `axis`, then `bar1`, `bar2`, ... (each bar with
/// its number and label).
pub fn bar_layout(node: &NodeState) -> Option<Formula> {
    let values: Vec<f64> = node.prop("values")?.as_vector()?.to_vec();
    if values.is_empty() {
        return None;
    }
    let em = number(node, "size", 0.35).max(1e-3);
    let (w, h) = (
        number(node, "width", 6.0).max(0.1) / em,
        number(node, "height", 3.5).max(0.1) / em,
    );
    let (lo, hi) = match node.prop("yRange").and_then(Value::as_vector) {
        Some([a, b]) if a != b => (a.min(*b), a.max(*b)),
        _ => {
            let min = values.iter().copied().fold(0.0, f64::min);
            let max = values.iter().copied().fold(0.0, f64::max);
            let step = nice_step(max - min, 5.0);
            (
                (min / step).floor() * step,
                ((max / step).ceil() * step).max(step),
            )
        }
    };
    let span = (hi - lo).max(1e-12);
    let y = |v: f64| (v.clamp(lo, hi) - lo) / span * h;
    let base = y(0.0f64.clamp(lo, hi));
    let decimals = number(node, "decimals", 0.0).round().clamp(0.0, 6.0) as usize;
    let step = match number(node, "ticks", 0.0) {
        s if s > 0.0 => s,
        _ => nice_step(span, 5.0),
    };
    let rule = 0.06;

    let mut f = Formula {
        width: 0.0,
        height: 0.0,
        depth: 0.0,
        items: Vec::new(),
        parts: Vec::new(),
    };
    // The axis: a vertical line, the baseline, ticks and their numbers
    // (right-aligned left of the axis).
    let axis_start = f.items.len();
    let mut margin: f64 = 0.0;
    let mut numbers = Vec::new();
    let first = (lo / step).ceil() as i64;
    let last = (hi / step).floor() as i64;
    for k in first..=last.min(first + 200) {
        let v = k as f64 * step;
        let label = typeset::plain(&number_text(v, step_decimals(step)));
        margin = margin.max(label.width);
        numbers.push((v, label));
    }
    let gap = 0.35;
    let left = margin + gap;
    f.items.push(Item::Rule {
        x: left - rule / 2.0,
        y: 0.0,
        w: rule,
        h,
        color: None,
    });
    f.items.push(Item::Rule {
        x: left,
        y: base - rule / 2.0,
        w,
        h: rule,
        color: None,
    });
    for (v, label) in numbers {
        let ty = y(v);
        f.items.push(Item::Rule {
            x: left - 0.2,
            y: ty - rule / 2.0,
            w: 0.2,
            h: rule,
            color: None,
        });
        let (width, height, depth) = (label.width, label.height, label.depth);
        place(
            &mut f,
            label,
            left - gap - width,
            ty - (height - depth) / 2.0,
        );
    }
    f.parts.push(FormulaPart {
        name: "axis".into(),
        items: axis_start..f.items.len(),
    });

    // The bars, each with its number and label.
    let labels: Vec<Formula> = match text(node, "labels") {
        Some(src) => typeset::table_cells(src)
            .first()
            .map(|row| {
                row.iter()
                    .map(|(_, cell)| {
                        // The chart names its parts; a label's own are dropped.
                        let mut f = typeset::typeset(cell).unwrap_or_else(|_| typeset::plain(""));
                        f.parts.clear();
                        f
                    })
                    .collect()
            })
            .unwrap_or_default(),
        None => Vec::new(),
    };
    let palette: Vec<Paint> = text(node, "colors")
        .map(|s| {
            s.split(',')
                .filter_map(|c| Paint::parse(c.trim()))
                .collect()
        })
        .unwrap_or_default();
    let own = text(node, "barColor").and_then(Paint::parse);
    let show = matches!(node.prop("showValues"), Some(Value::Bool(true)));
    let slot = w / values.len() as f64;
    let bar = (number(node, "barWidth", 0.7).clamp(0.05, 1.0)) * slot;
    let mut bottom: f64 = 0.0;
    for (i, &v) in values.iter().enumerate() {
        let start = f.items.len();
        let cx = left + slot * (i as f64 + 0.5);
        let top = y(v);
        let color = if palette.is_empty() {
            own
        } else {
            Some(palette[i % palette.len()])
        };
        f.items.push(Item::Rule {
            x: cx - bar / 2.0,
            y: base.min(top),
            w: bar,
            h: (top - base).abs(),
            color,
        });
        if show {
            let label = typeset::plain(&number_text(v, decimals));
            let (width, height, depth) = (label.width, label.height, label.depth);
            let dy = if v >= 0.0 {
                top + 0.3 + depth
            } else {
                top - 0.3 - height
            };
            place(&mut f, label, cx - width / 2.0, dy);
        }
        if let Some(label) = labels.get(i).cloned() {
            let (width, height) = (label.width, label.height);
            let dy = -0.45 - height;
            bottom = bottom.min(dy - label.depth);
            place(&mut f, label, cx - width / 2.0, dy);
        }
        f.parts.push(FormulaPart {
            name: format!("bar{}", i + 1),
            items: start..f.items.len(),
        });
    }

    // Centred on the math axis.
    let top_edge = h + 0.6;
    let bottom_edge = bottom.min(-0.2);
    let axis = crate::font::font().constants.axis_height;
    let dy = axis - (top_edge + bottom_edge) / 2.0;
    for item in &mut f.items {
        match item {
            Item::Glyph { y, .. } | Item::Rule { y, .. } | Item::Mark { y, .. } => *y += dy,
        }
    }
    f.width = left + w;
    f.height = top_edge + dy;
    f.depth = -(bottom_edge + dy);
    Some(f)
}

/// Validate a `barChart` node: its colours read, its labels are one row,
/// one per value when the values are given as numbers.
pub fn check(node: &crate::document::Node) -> Result<(), String> {
    use crate::document::Prop;
    let text = |name: &str| match node.props.get(name) {
        Some(Prop::Const(Value::Text(s))) => Some(s.as_str()),
        _ => None,
    };
    if let Some(colors) = text("colors") {
        for c in colors.split(',').map(str::trim) {
            if Paint::parse(c).is_none() {
                return Err(format!(
                    "colors: `{c}` is not a colour (use #rgb, #rrggbb, #rrggbbaa or a name, commas between them)"
                ));
            }
        }
    }
    if let Some(labels) = text("labels") {
        let rows = typeset::table_cells(labels);
        if rows.len() > 1 {
            return Err("labels: one row, `&` between them (no `\\\\`)".into());
        }
        let count = rows.first().map_or(0, Vec::len);
        if let Some(Prop::Const(Value::Vector(values))) = node.props.get("values")
            && values.len() != count
        {
            return Err(format!(
                "{count} labels for {} values: give one per bar, `&` between them",
                values.len()
            ));
        }
    }
    Ok(())
}

/// Decimals a tick step needs (0.5 needs one).
fn step_decimals(step: f64) -> usize {
    let mut d = 0;
    while d < 6
        && ((step * 10f64.powi(d as i32)).round() - step * 10f64.powi(d as i32)).abs() > 1e-9
    {
        d += 1;
    }
    d
}
