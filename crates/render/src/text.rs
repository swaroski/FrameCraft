//! Text shaping and glyph outlines.
use cosmic_text::{fontdb, Attrs, Buffer, Family, FontSystem, Metrics, Shaping, Style, Weight, Wrap};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock},
};
use tiny_skia::{Path, PathBuilder, Transform};

/// Fonts shipped with the framework. All allow redistribution; see assets/fonts/LICENSES.md.
pub const FONTS: &[(&str, &[u8])] = &[
    ("Inter", include_bytes!("../../../assets/fonts/Inter-Regular.ttf")),
    ("Inter", include_bytes!("../../../assets/fonts/Inter-SemiBold.ttf")),
    ("Inter", include_bytes!("../../../assets/fonts/Inter-ExtraBold.ttf")),
    ("Space Grotesk", include_bytes!("../../../assets/fonts/SpaceGrotesk-Regular.ttf")),
    ("Space Grotesk", include_bytes!("../../../assets/fonts/SpaceGrotesk-Bold.ttf")),
    ("Playfair Display", include_bytes!("../../../assets/fonts/PlayfairDisplay-Regular.ttf")),
    ("Playfair Display", include_bytes!("../../../assets/fonts/PlayfairDisplay-Bold.ttf")),
    ("Playfair Display", include_bytes!("../../../assets/fonts/PlayfairDisplay-Italic.ttf")),
    ("JetBrains Mono", include_bytes!("../../../assets/fonts/JetBrainsMono-Regular.ttf")),
    ("JetBrains Mono", include_bytes!("../../../assets/fonts/JetBrainsMono-Bold.ttf")),
    ("Caveat", include_bytes!("../../../assets/fonts/Caveat-Regular.ttf")),
    ("Caveat", include_bytes!("../../../assets/fonts/Caveat-Bold.ttf")),
    ("Bebas Neue", include_bytes!("../../../assets/fonts/BebasNeue-Regular.ttf")),
    ("Archivo Black", include_bytes!("../../../assets/fonts/ArchivoBlack-Regular.ttf")),
    ("Cormorant Garamond", include_bytes!("../../../assets/fonts/CormorantGaramond-Light.ttf")),
    ("Cormorant Garamond", include_bytes!("../../../assets/fonts/CormorantGaramond-Medium.ttf")),
    ("Press Start 2P", include_bytes!("../../../assets/fonts/PressStart2P-Regular.ttf")),
    ("Syne", include_bytes!("../../../assets/fonts/Syne-ExtraBold.ttf")),
    ("Orbitron", include_bytes!("../../../assets/fonts/Orbitron-Regular.ttf")),
    ("Orbitron", include_bytes!("../../../assets/fonts/Orbitron-Bold.ttf")),
    ("Latin Modern Math", MATH),
];
pub const MATH: &[u8] = include_bytes!("../../../assets/fonts/LatinModernMath-Regular.otf");

/// Layouts are computed at this size and scaled, so animated sizes reuse one layout.
pub const EM: f32 = 100.0;

#[derive(Debug, Clone)]
pub struct Glyph {
    pub font: fontdb::ID,
    pub id: u16,
    /// Baseline origin at EM size.
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub ch: usize,
    pub word: usize,
    pub line: usize,
    /// Index into the span list.
    pub span: usize,
    pub space: bool,
}
#[derive(Debug, Clone, Default)]
pub struct Layout {
    pub glyphs: Vec<Glyph>,
    /// Left edge, width and top of each line.
    pub lines: Vec<[f32; 3]>,
    pub width: f32,
    pub height: f32,
    pub line_height: f32,
    pub chars: usize,
    pub words: usize,
}

/// A styled run: optional colour name, bold flag and text.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub color: Option<String>,
    pub bold: bool,
    pub text: String,
}

/// Splits `{accent|words}` and `{b|words}` markup.
pub fn spans(s: &str) -> Vec<Span> {
    let (mut out, mut rest) = (vec![], s);
    let plain = |t: &str, out: &mut Vec<Span>| {
        if !t.is_empty() {
            out.push(Span { color: None, bold: false, text: t.into() })
        }
    };
    while let Some(a) = rest.find('{') {
        let tail = &rest[a + 1..];
        match (tail.find('|'), tail.find('}')) {
            (Some(p), Some(e)) if p < e => {
                plain(&rest[..a], &mut out);
                let tag = &tail[..p];
                let bold = tag.split(',').any(|t| t.trim() == "b");
                let color = tag.split(',').map(str::trim).find(|t| *t != "b" && !t.is_empty()).map(String::from);
                out.push(Span { color, bold, text: tail[p + 1..e].into() });
                rest = &tail[e + 1..];
            }
            _ => {
                plain(&rest[..=a], &mut out);
                rest = tail;
            }
        }
    }
    plain(rest, &mut out);
    out
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Key {
    pub text: String,
    pub font: String,
    pub weight: u16,
    pub italic: bool,
    /// Wrap width at EM size, rounded.
    pub wrap: Option<i32>,
    /// Line height in thousandths of an em.
    pub line: i32,
    /// -1 left, 0 centre, 1 right.
    pub align: i8,
    pub tabular: bool,
    /// Take braces literally instead of as markup.
    pub raw: bool,
}

/// The font file that would be used for a family, for engines that load fonts themselves.
pub fn font_file(family: &str, weight: u16) -> Option<Vec<u8>> {
    let s = sys().lock().unwrap();
    let db = s.fs.db();
    let id = db.query(&fontdb::Query { families: &[fontdb::Family::Name(family)], weight: fontdb::Weight(weight), ..Default::default() })?;
    db.with_face_data(id, |d, _| d.to_vec())
}
struct Sys {
    fs: FontSystem,
    names: std::collections::HashSet<String>,
}
fn sys() -> &'static Mutex<Sys> {
    static S: OnceLock<Mutex<Sys>> = OnceLock::new();
    S.get_or_init(|| {
        let mut db = fontdb::Database::new();
        for (name, b) in FONTS {
            // Static cuts of variable fonts carry odd family names, so register ours explicitly.
            for id in db.load_font_source(fontdb::Source::Binary(Arc::new(*b))) {
                if let Some(mut f) = db.face(id).cloned() {
                    f.families = vec![(name.to_string(), fontdb::Language::English_UnitedStates)];
                    db.remove_face(id);
                    db.push_face_info(f);
                }
            }
        }
        // Bundled fonts load first. System fonts only fill in scripts the bundle lacks.
        db.load_system_fonts();
        let names = db.faces().flat_map(|f| f.families.iter().map(|x| x.0.clone())).collect();
        Mutex::new(Sys { fs: FontSystem::new_with_locale_and_db("en-US".into(), db), names })
    })
}
pub fn add_font(data: Vec<u8>) {
    let mut s = sys().lock().unwrap();
    s.fs.db_mut().load_font_data(data);
    s.names = s.fs.db().faces().flat_map(|f| f.families.iter().map(|x| x.0.clone())).collect();
}
pub fn has_font(name: &str) -> bool {
    sys().lock().unwrap().names.contains(name)
}

pub fn layout(k: &Key) -> Arc<Layout> {
    static C: OnceLock<Mutex<HashMap<Key, Arc<Layout>>>> = OnceLock::new();
    let cache = C.get_or_init(Default::default);
    if let Some(l) = cache.lock().unwrap().get(k) {
        return l.clone();
    }
    let l = Arc::new(shape(k));
    let mut c = cache.lock().unwrap();
    if c.len() > 4000 {
        c.clear();
    }
    c.insert(k.clone(), l.clone());
    l
}

fn shape(k: &Key) -> Layout {
    let mut s = sys().lock().unwrap();
    let lh = EM * k.line as f32 / 1000.0;
    let mut b = Buffer::new(&mut s.fs, Metrics::new(EM, lh));
    b.set_wrap(if k.wrap.is_some() { Wrap::WordOrGlyph } else { Wrap::None });
    b.set_size(k.wrap.map(|w| w as f32), None);
    // Ask only for cuts the family has. Otherwise the shaper leaves the family.
    let fit = |w: u16| {
        let style = if k.italic { Style::Italic } else { Style::Normal };
        let db = s.fs.db();
        db.query(&fontdb::Query { families: &[fontdb::Family::Name(&k.font)], weight: Weight(w), style, ..Default::default() }).and_then(|i| db.face(i)).map(|f| (f.weight, f.style)).unwrap_or((Weight(w), style))
    };
    let (plain, bold) = (fit(k.weight), fit(k.weight.max(700)));
    let attrs = |b: bool| { let (w, st) = if b { bold } else { plain }; Attrs::new().family(Family::Name(&k.font)).weight(w).style(st) };
    let base = attrs(false);
    let sp = if k.raw { vec![Span { color: None, bold: false, text: k.text.clone() }] } else { spans(&k.text) };
    let runs: Vec<(&str, Attrs)> = sp.iter().enumerate().map(|(i, x)| (x.text.as_str(), attrs(x.bold).metadata(i))).collect();
    b.set_rich_text(runs, &base, Shaping::Advanced, None);
    b.shape_until_scroll(&mut s.fs, false);
    let mut o = Layout { line_height: lh, ..Default::default() };
    let (mut ch, mut word, mut in_word) = (0, 0, false);
    let mut para = 0;
    for (li, r) in b.layout_runs().enumerate() {
        if li > 0 && in_word && r.line_i != para {
            word += 1;
            in_word = false;
        }
        para = r.line_i;
        let (mut shift, mut right) = (0.0, 0f32);
        let first = o.glyphs.len();
        let digit = if k.tabular { r.glyphs.iter().filter(|g| r.text[g.start..g.end].chars().all(|c| c.is_ascii_digit())).map(|g| g.w).fold(0.0, f32::max) } else { 0.0 };
        for g in r.glyphs {
            let t = &r.text[g.start..g.end];
            let space = t.chars().all(char::is_whitespace);
            if space && in_word {
                word += 1;
                in_word = false;
            } else if !space {
                in_word = true;
            }
            // Equal digit widths stop counters from jittering.
            let extra = if digit > 0.0 && t.chars().all(|c| c.is_ascii_digit()) { digit.max(0.62 * EM * 0.9) - g.w } else { 0.0 };
            o.glyphs.push(Glyph { font: g.font_id, id: g.glyph_id, x: g.x + g.x_offset * g.font_size + shift + extra / 2.0, y: r.line_y - g.y_offset * g.font_size, w: g.w, ch, word, line: li, span: g.metadata, space });
            shift += extra;
            if !space {
                right = right.max(g.x + g.w + shift);
            }
            ch += 1;
        }
        // Wrapped lines end in a word break even when the space is dropped.
        if in_word {
            word += 1;
            in_word = false;
        }
        let left = o.glyphs[first..].iter().filter(|g| !g.space).map(|g| g.x).fold(f32::INFINITY, f32::min);
        o.lines.push([if left.is_finite() { left } else { 0.0 }, if left.is_finite() { right - left } else { 0.0 }, r.line_top]);
    }
    o.chars = ch;
    o.words = word;
    o.width = o.lines.iter().map(|l| l[1]).fold(0.0, f32::max);
    o.height = lh * o.lines.len() as f32;
    for g in &mut o.glyphs {
        let l = o.lines[g.line];
        g.x += (o.width - l[1]) * (k.align as f32 + 1.0) / 2.0 - l[0];
    }
    for l in &mut o.lines {
        l[0] = (o.width - l[1]) * (k.align as f32 + 1.0) / 2.0;
    }
    o
}

struct Pen(PathBuilder, f32);
impl ttf_parser::OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x * self.1, -y * self.1)
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x * self.1, -y * self.1)
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.0.quad_to(a * self.1, -b * self.1, x * self.1, -y * self.1)
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.0.cubic_to(a * self.1, -b * self.1, c * self.1, -d * self.1, x * self.1, -y * self.1)
    }
    fn close(&mut self) {
        self.0.close()
    }
}

/// Outline of a glyph at EM size, y down, baseline at zero.
pub fn outline(font: fontdb::ID, id: u16) -> Option<Arc<Path>> {
    type C = Mutex<HashMap<(fontdb::ID, u16), Option<Arc<Path>>>>;
    static CACHE: OnceLock<C> = OnceLock::new();
    let c = CACHE.get_or_init(Default::default);
    if let Some(p) = c.lock().unwrap().get(&(font, id)) {
        return p.clone();
    }
    let p = sys().lock().unwrap().fs.db().with_face_data(font, |d, i| face_outline(&ttf_parser::Face::parse(d, i).ok()?, id)).flatten().map(Arc::new);
    c.lock().unwrap().insert((font, id), p.clone());
    p
}
fn face_outline(f: &ttf_parser::Face, id: u16) -> Option<Path> {
    let mut pen = Pen(PathBuilder::new(), EM / f.units_per_em() as f32);
    f.outline_glyph(ttf_parser::GlyphId(id), &mut pen)?;
    pen.0.finish()
}

/// Glyph from the math font at EM size: outline and advance.
pub fn math_glyph(c: char) -> Option<(Option<Path>, f32)> {
    static F: OnceLock<ttf_parser::Face<'static>> = OnceLock::new();
    let f = F.get_or_init(|| ttf_parser::Face::parse(MATH, 0).expect("bundled font"));
    let g = f.glyph_index(c)?;
    Some((face_outline(f, g.0), f.glyph_hor_advance(g)? as f32 * EM / f.units_per_em() as f32))
}

/// Whole text as one path, centred. Used for extruded 3D text and masks.
pub fn text_path(text: &str, font: &str, weight: u16) -> Option<Path> {
    let l = layout(&Key { text: text.into(), font: font.into(), weight, italic: false, wrap: None, line: 1100, align: 0, tabular: false, raw: false });
    let mut b = PathBuilder::new();
    for g in &l.glyphs {
        if let Some(p) = outline(g.font, g.id).and_then(|p| (*p).clone().transform(Transform::from_translate(g.x, g.y))) {
            b.push_path(&p);
        }
    }
    crate::geom::centre(b.finish()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bundled_families_never_fall_back() {
        for (name, _) in FONTS {
            for weight in [300, 400, 700, 900] {
                for italic in [false, true] {
                    let l = layout(&Key { text: "Abc 12".into(), font: name.to_string(), weight, italic, wrap: None, line: 1100, align: 0, tabular: false, raw: false });
                    let s = sys().lock().unwrap();
                    assert!(l.glyphs.iter().all(|g| s.fs.db().face(g.font).unwrap().families[0].0 == *name), "{name} {weight}");
                }
            }
        }
    }
    #[test]
    fn markup_and_layout() {
        let s = spans("We {accent|are} {b|here} {x");
        assert_eq!(s[1], Span { color: Some("accent".into()), bold: false, text: "are".into() });
        assert!(s[3].bold && s[3].text == "here");
        assert_eq!(s.iter().map(|x| x.text.as_str()).collect::<String>(), "We are here {x");
        let k = Key { text: "Hello wide world".into(), font: "Inter".into(), weight: 400, italic: false, wrap: Some(300), line: 1200, align: 0, tabular: false, raw: false };
        let l = layout(&k);
        assert!(l.lines.len() >= 2 && l.words == 3 && l.width <= 300.0, "{:?} {}", l.lines, l.words);
        assert!(outline(l.glyphs[0].font, l.glyphs[0].id).is_some());
        assert!(math_glyph('∫').is_some());
    }
}
