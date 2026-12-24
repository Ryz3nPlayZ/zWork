//! Mermaid diagrams as pictures: `merman` parses and lays them out, in the
//! colours of the scheme in use (like `mermaidConfig` in the current app's Visuals.tsx).

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::*;

use crate::theme::Palette;
use crate::ui::settings::appearance::hex_of;

/// Longer sources aren't drawn: laying them out would hold up the window.
const MAX_SOURCE: usize = 40_000;

#[derive(Clone)]
pub struct Drawing {
    pub image: Arc<Image>,
    pub w: f32,
    pub h: f32,
}

thread_local! {
    /// Drawings by source and colours; a reply is painted many times a second.
    static DRAWN: RefCell<HashMap<(String, String), Option<Drawing>>> = RefCell::default();
}

/// The diagram, or `None` when the source isn't one that can be drawn.
pub fn drawing(source: &str, p: &Palette) -> Option<Drawing> {
    let source = source.trim();
    if source.is_empty() || source.len() > MAX_SOURCE {
        return None;
    }
    let key = (source.to_string(), theme(p));
    if let Some(d) = DRAWN.with_borrow(|m| m.get(&key).cloned()) {
        return d;
    }
    let made = std::panic::catch_unwind(|| svg(source, &key.1)).ok().flatten().map(|(svg, w, h)| Drawing {
        image: Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes())),
        w,
        h,
    });
    DRAWN.with_borrow_mut(|m| {
        if m.len() > 60 {
            m.clear();
        }
        m.insert(key, made.clone());
    });
    made
}

/// As much of a diagram that is still being written as can be drawn.
pub fn partial(source: &str, p: &Palette) -> Option<Drawing> {
    let done = &source[..source.rfind('\n')?];
    drawing(done, p).or_else(|| drawing(&done[..done.rfind('\n')?], p))
}

fn theme(p: &Palette) -> String {
    let node = hex_of(if p.is_dark { p.paper_raised } else { p.paper_sunken });
    let (paper, soft, ink) = (hex_of(p.paper), hex_of(p.paper_soft), hex_of(p.ink));
    let (muted, line, strong) = (hex_of(p.ink_muted), hex_of(p.line), hex_of(p.line_strong));
    let mut vars = serde_json::Map::new();
    for (colour, names) in [
        (&node, "primaryColor mainBkg actorBkg labelBoxBkgColor"),
        (&soft, "secondaryColor clusterBkg noteBkgColor activationBkgColor"),
        (&paper, "background tertiaryColor edgeLabelBackground labelBackground sequenceNumberColor pieStrokeColor pieSectionTextColor"),
        (&ink, "primaryTextColor secondaryTextColor tertiaryTextColor nodeTextColor textColor titleColor noteTextColor actorTextColor signalTextColor labelTextColor loopTextColor pieTitleTextColor pieLegendTextColor"),
        (&muted, "lineColor arrowheadColor signalColor"),
        (&line, "tertiaryBorderColor clusterBorder noteBorderColor actorLineColor"),
        (&strong, "primaryBorderColor secondaryBorderColor nodeBorder actorBorder labelBoxBorderColor activationBorderColor"),
    ] {
        vars.extend(names.split(' ').map(|n| (n.to_string(), colour.clone().into())));
    }
    for (name, value) in [("fontFamily", "Inter"), ("fontSize", "13px"), ("pieStrokeWidth", "2px"), ("pieOuterStrokeWidth", "0px")] {
        vars.insert(name.into(), value.into());
    }
    vars.insert("darkMode".into(), p.is_dark.into());
    for (i, c) in [p.chart_1, p.chart_2, p.chart_3, p.chart_4, p.chart_5].into_iter().enumerate() {
        vars.insert(format!("pie{}", i + 1), hex_of(c).into());
        vars.insert(format!("git{i}"), hex_of(c).into());
    }
    for i in 0..12 {
        vars.insert(format!("cScale{i}"), if i % 2 == 0 { node.clone() } else { soft.clone() }.into());
        vars.insert(format!("cScaleLabel{i}"), ink.clone().into());
        vars.insert(format!("cScalePeer{i}"), strong.clone().into());
    }
    serde_json::json!({
        "theme": "base",
        "themeVariables": vars,
        "fontFamily": "Inter",
        "flowchart": { "nodeSpacing": 22, "rankSpacing": 30, "padding": 9, "minNodeWidth": 64, "diagramPadding": 2 },
        "sequence": { "diagramMarginX": 8, "diagramMarginY": 8, "actorFontSize": 13, "messageFontSize": 13, "noteFontSize": 12 },
    })
    .to_string()
}

/// The source without the colours the model picked: they were chosen for a white page.
fn own_colours_removed(source: &str) -> String {
    let mut out: Vec<&str> = source.lines().collect();
    if out.first().is_some_and(|l| l.trim() == "---") {
        if let Some(end) = out.iter().skip(1).position(|l| l.trim() == "---") {
            out.drain(..end + 2);
        }
    }
    let kind = out.iter().map(|l| l.trim()).find(|l| !l.is_empty() && !l.starts_with("%%")).unwrap_or_default().to_ascii_lowercase();
    let styled = ["flowchart", "graph", "statediagram", "classdiagram"].iter().any(|k| kind.starts_with(k));
    out.retain(|l| {
        let l = l.trim_start();
        !l.starts_with("%%{") && !(styled && ["style ", "classDef ", "linkStyle "].iter().any(|s| l.starts_with(s)))
    });
    out.join("\n")
}

/// 8px corners on boxes, like the rest of the app. And lines that stop short of
/// their label: a box behind the label would show on a see-through window.
fn house_shapes(svg: &str) -> String {
    const GROUP: &str = "<g data-scene-role=\"";
    let mut holes = String::new();
    let mut parts: Vec<String> = svg.split(GROUP).map(str::to_string).collect();
    for part in &mut parts[1..] {
        if part.starts_with("node\"") {
            *part = part.replace("<rect x=", "<rect rx=\"8\" x=");
        } else if part.starts_with("edge-label\"") {
            while let Some(from) = part.find("<rect x=") {
                let Some(len) = part[from..].find("/>") else { break };
                holes += &part[from..from + len + 2];
                part.replace_range(from..from + len + 2, "");
            }
        }
    }
    if holes.is_empty() {
        return parts.join(GROUP);
    }
    for part in parts[1..].iter_mut().filter(|p| p.starts_with("edge\"")) {
        part.insert_str("edge\"".len(), " mask=\"url(#labels)\"");
    }
    let mask = format!(
        "<mask id=\"labels\" maskUnits=\"userSpaceOnUse\" x=\"-9999\" y=\"-9999\" width=\"99999\" height=\"99999\">\
         <rect x=\"-9999\" y=\"-9999\" width=\"99999\" height=\"99999\" fill=\"#fff\"/><g fill=\"#000\">{holes}</g></mask>"
    );
    let svg = parts.join(GROUP);
    match svg.find('>') {
        Some(end) => format!("{}{mask}{}", &svg[..=end], &svg[end + 1..]),
        None => svg,
    }
}

fn svg(source: &str, theme: &str) -> Option<(String, f32, f32)> {
    let source = own_colours_removed(source);
    let out = merman::Renderer::new().render_svg(&format!("%%{{init: {theme}}}%%\n{source}")).ok()?;
    let svg = out.svg();
    let open = &svg[..svg.find('>')?];
    let size = |name: &str| -> Option<f32> {
        let from = open.find(&format!(" {name}=\""))? + name.len() + 3;
        open[from..].split('"').next()?.trim_end_matches("px").parse().ok().filter(|v: &f32| *v >= 1.0)
    };
    Some((house_shapes(svg), size("width")?, size("height")?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    const LOOP: &str = "flowchart LR\n  NV[Nvidia] -->|\"invests up to $100B\"| OA[OpenAI]\n  NV -->|\"$2B stake\"| CW[CoreWeave]\n  OA -->|buys| CW\n  style NV fill:#ff00ff";

    #[test]
    fn each_name_is_drawn_once_with_its_whole_labels_in_our_colours() {
        let p = Palette::light();
        let (svg, w, h) = svg(LOOP, &theme(&p)).unwrap();
        for (text, times) in [("Nvidia", 1), ("OpenAI", 1), ("CoreWeave", 1), ("invests up to $100B", 1)] {
            assert_eq!(svg.matches(&format!(">{text}<")).count(), times, "{text}: {svg}");
        }
        assert!(!svg.to_lowercase().contains("ff00ff"), "{svg}");
        assert!(svg.to_lowercase().contains(&hex_of(p.line_strong)), "{svg}");
        assert!(w > 100.0 && h > 50.0);
    }

    #[test]
    fn other_kinds_draw_too_and_nonsense_does_not() {
        let p = Palette::dark();
        for src in [
            "sequenceDiagram\n  You->>Shop: Order a cake\n  Shop-->>You: Ready on Friday",
            "pie title Spending\n  \"Rent\" : 60\n  \"Food\" : 40",
            "gantt\n  title Trip\n  dateFormat YYYY-MM-DD\n  section Plan\n  Book :a1, 2026-01-01, 3d",
            "mindmap\n  root((Trip))\n    Food\n    Hotels",
            "timeline\n  title Year\n  May : Paris",
            "---\ntitle: Mine\n---\nflowchart TD\n  A --> B",
        ] {
            assert!(drawing(src, &p).is_some(), "{src}");
        }
        for src in ["", "hello there", "flowchart LR\n A -->|"] {
            assert!(drawing(src, &p).is_none(), "{src}");
        }
    }

    #[test]
    fn a_diagram_being_written_shows_its_finished_lines() {
        let p = Palette::light();
        assert!(partial("flowchart LR\n A --> B\n B -->|\"half a la", &p).is_some());
        assert!(partial("flowchart LR", &p).is_none());
    }
}
