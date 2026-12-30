//! Reads a DESIGN.md, the file many design tools keep a brand in, as project colours and fonts.
use crate::anim::{hex, Rgba};
use anyhow::{bail, Context, Result};
use std::collections::BTreeMap;

#[derive(Debug, Default)]
pub struct Imported {
    pub colors: BTreeMap<String, String>,
    pub fonts: BTreeMap<String, String>,
    pub notes: Vec<String>,
}

/// The header as dotted paths, such as `typography.body.fontFamily`.
/// MINIMAL: reads the nested `key: value` and `- item` lines DESIGN.md uses. Anchors, block text and inline maps would need a YAML crate.
fn header(md: &str) -> Result<Vec<(String, String)>> {
    let md = md.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let (head, _) = md.strip_prefix("---\n").and_then(|r| r.split_once("\n---")).context("the DESIGN.md has no --- header with its colours and fonts")?;
    let clean = |v: &str| {
        let v = v.trim();
        match v.chars().next() {
            Some(q @ ('"' | '\'')) => v[1..].split(q).next().unwrap_or_default().to_string(),
            _ => v.split(" #").next().unwrap_or_default().trim().trim_matches(['[', ']']).to_string(),
        }
    };
    let mut open: Vec<(usize, String)> = vec![];
    let mut out: Vec<(String, String)> = vec![];
    for l in head.lines().filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with("# ")) {
        let (pad, t) = (l.len() - l.trim_start().len(), l.trim());
        let pair = t.split_once(':').filter(|(k, v)| !t.starts_with("- ") && !k.contains([',', ' ']) && (v.is_empty() || v.starts_with(' ')));
        let Some((k, v)) = pair else {
            // A long font list continues on the next line, or is written as items.
            if let Some(last) = out.last_mut() {
                if !last.1.is_empty() && !last.1.ends_with(',') { last.1.push(',') }
                last.1 += &clean(t.trim_start_matches("- "));
            }
            continue;
        };
        open.retain(|o| o.0 < pad);
        open.push((pad, k.trim_matches(['"', '\'']).to_string()));
        out.push((open.iter().map(|o| o.1.as_str()).collect::<Vec<_>>().join("."), clean(v)));
    }
    Ok(out)
}

fn mix(a: Rgba, b: Rgba, k: f32) -> String {
    let c = |i: usize| ((a[i] + (b[i] - a[i]) * k) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", c(0), c(1), c(2))
}

pub fn design_md(md: &str, has_font: &dyn Fn(&str) -> bool) -> Result<Imported> {
    let head = header(md)?;
    let mut o = Imported::default();
    for (k, v) in head.iter().filter_map(|(k, v)| Some((k.strip_prefix("colors.")?, v))).filter(|(_, v)| !v.is_empty()) {
        if hex(v).is_some() { o.colors.insert(k.replace('.', "-"), v.to_lowercase()); } else { o.notes.push(format!("colour {k} was skipped: \"{v}\" is not a hex value")) }
    }
    let theirs = o.colors.clone();
    let mut used: Vec<&str> = vec![];
    let far = |a: &str, b: &str| hex(a).zip(hex(b)).is_some_and(|(a, b)| (0..3).map(|i| (a[i] - b[i]).abs()).sum::<f32>() > 0.6);
    // Tools name the same roles differently. In some, `primary` is the ink and `tertiary` the accent, so a name serves only once.
    let mut pick = |names: &[&'static str], from: &[&str]| {
        let n = names.iter().find(|n| !used.contains(n) && theirs.get(**n).is_some_and(|c| from.iter().all(|b| far(c, b))))?;
        used.push(n);
        theirs.get(*n).cloned()
    };
    let Some(bg) = pick(&["background", "bg", "canvas", "neutral", "surface"], &[]) else { bail!("the DESIGN.md header names no background colour") };
    let b = [bg.as_str()];
    let Some(fg) = pick(&["text", "foreground", "fg", "on-background", "on-surface", "ink", "primary"], &b) else { bail!("the DESIGN.md header names no text colour that shows on its background") };
    // A black or white `primary` is the text colour again, so another colour stands out better.
    let names = ["primary", "accent", "tertiary", "secondary"];
    let accent = pick(&names, &[&bg, &fg]).or_else(|| pick(&names, &b)).unwrap_or_else(|| fg.clone());
    let (x, y, z) = (hex(&bg).unwrap(), hex(&fg).unwrap(), hex(&accent).unwrap());
    let surface = pick(&["surface", "surface-container", "card"], &[]).unwrap_or_else(|| mix(x, y, 0.08));
    let muted = pick(&["muted", "text-muted", "on-surface-variant"], &b).unwrap_or_else(|| mix(y, x, 0.35));
    let accent2 = ["accent2", "accent", "highlight", "secondary", "tertiary", "info"].iter().filter_map(|n| theirs.get(*n)).find(|c| [&bg, &fg, &accent].iter().all(|b| far(c, b))).cloned().unwrap_or_else(|| mix(z, y, 0.4));
    // Every chart colour is set, so none of the style's own remain between the brand's.
    let n = crate::library::styles().values().map(|s| s.series.len()).max().unwrap_or(6);
    let w = hex(&accent2).unwrap();
    let mut series: Vec<String> = vec![];
    for c in [Some(accent.clone()), Some(accent2.clone()), theirs.get("success").cloned(), theirs.get("warning").cloned(), Some(mix(z, y, 0.45)), Some(mix(w, x, 0.4)), Some(mix(z, x, 0.4)), Some(muted.clone())].into_iter().flatten() {
        if !series.contains(&c) { series.push(c) }
    }
    for i in 0..n { o.colors.insert(format!("series{}", i + 1), series[i % series.len()].clone()); }
    for (k, v) in [("bg", bg), ("fg", fg), ("accent", accent), ("accent2", accent2), ("surface", surface), ("muted", muted)] { o.colors.insert(k.into(), v); }

    for (role, starts, plain) in [("display", &["display", "headline", "heading", "h1", "title"][..], "Inter"), ("body", &["body", "text", "paragraph"][..], "Inter"), ("mono", &["mono", "code"][..], "JetBrains Mono")] {
        let list = starts.iter().find_map(|s| head.iter().find(|(k, v)| !v.is_empty() && k.ends_with(".fontFamily") && k.strip_prefix("typography.").is_some_and(|k| k.starts_with(s)))).map(|x| &x.1);
        let Some(list) = list else { continue };
        let names: Vec<&str> = list.split(',').map(|f| f.trim().trim_matches(['"', '\''])).filter(|f| !f.is_empty()).collect();
        let Some(first) = names.first() else { continue };
        let font = names.iter().copied().find(|f| has_font(f)).unwrap_or(plain);
        if font != *first { o.notes.push(format!("{role}: {first} is not installed, so {font} is used. To use it, add the font file as an asset and set brand.fonts.{role} to the asset's id")) }
        o.fonts.insert(role.into(), font.into());
    }
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_design_md_becomes_a_brand() {
        let fonts = |f: &str| ["Inter", "JetBrains Mono"].contains(&f);
        let d = design_md("---\r\nname: X\r\ncolors:\r\n  primary: \"#5E6AD2\" # brand\r\n  background: '#08090A'\r\n  text: #F7F8F8\r\n  glow: oklch(0.7 0.1 200)\r\n  gray:\r\n    500: \"#888888\"\r\ntypography:\r\n  display:\r\n    fontFamily: Grand Face,\r\n      Inter, sans-serif\r\n    fontWeight: 600\r\n  code:\r\n    fontFamily:\r\n      - Berkeley Mono\r\n      - JetBrains Mono\r\ncomponents:\r\n  button:\r\n    fontFamily: Nope\r\n---\r\n# X", &fonts).unwrap();
        let c = |k: &str| d.colors[k].as_str();
        assert_eq!((c("bg"), c("fg"), c("accent"), c("primary")), ("#08090a", "#f7f8f8", "#5e6ad2", "#5e6ad2"));
        assert!(d.colors.values().all(|c| hex(c).is_some()) && d.colors.contains_key("muted") && d.colors.contains_key("gray-500") && d.colors.contains_key("series6"));
        assert_eq!((d.fonts["display"].as_str(), d.fonts["mono"].as_str(), d.fonts.get("body")), ("Inter", "JetBrains Mono", None));
        assert!(d.notes.iter().any(|n| n.contains("glow")) && d.notes.iter().any(|n| n.contains("Grand Face")), "{:?}", d.notes);
        // Here `primary` is the ink and `tertiary` the accent.
        let d = design_md("---\ncolors:\n  primary: \"#1A1C1E\"\n  secondary: \"#6C7278\"\n  tertiary: \"#B8422E\"\n  neutral: \"#F7F5F2\"\n---\n", &fonts).unwrap();
        assert_eq!((d.colors["bg"].as_str(), d.colors["fg"].as_str(), d.colors["accent"].as_str()), ("#f7f5f2", "#1a1c1e", "#b8422e"));
        for bad in ["# Only prose", "---\ncolors:\n  primary: \"#fff\"\n---\n", "---\ncolors:\n  background: \"#fff\"\n  text: \"#fefefe\"\n---\n"] { assert!(design_md(bad, &fonts).is_err(), "{bad}"); }
    }
}
