//! The versioned project format. Everything the framework can render is described by these types.
//! Unknown fields are rejected by `project::check`, so typos never pass silently.
use crate::anim::{Col, Num};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub const VERSION: u32 = 2;
type Map<T> = BTreeMap<String, T>;

macro_rules! spec {
    ($($(#[$m:meta])* $name:ident { $($(#[$fm:meta])* $f:ident : $t:ty $(= $d:expr)? ),* $(,)? })*) => {$(
        $(#[$m])*
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
        #[serde(default, rename_all = "camelCase")]
        pub struct $name { $($(#[$fm])* pub $f: $t),* }
        impl Default for $name {
            fn default() -> Self { Self { $($f: spec!(@d $($d)?)),* } }
        }
    )*};
    (@d) => { Default::default() };
    (@d $d:expr) => { $d };
}

macro_rules! names {
    ($($(#[$m:meta])* $name:ident { $($v:ident),* $(,)? })*) => {$(
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
        #[serde(rename_all = "camelCase")]
        pub enum $name { #[default] $($v),* }
    )*};
}

fn n(v: f64) -> Num {
    Num::Const(v)
}

spec! {
    /// A complete video project.
    Project {
        /// Format version. Older files are migrated on load.
        version: u32 = VERSION,
        title: String,
        description: String,
        /// BCP-47 language tag of the text and narration.
        language: String = "en".into(),
        /// Seeds every random choice, so renders are reproducible.
        seed: u64 = 1,
        output: Output,
        /// Name of a built-in style that fills in brand colours, fonts and texture.
        style: Option<String>,
        brand: Brand,
        assets: Map<Asset>,
        characters: Map<Character>,
        data: Map<Data>,
        /// Reusable layer groups. `{{name}}` inside a component is replaced by the instance's parameter.
        components: Map<Component>,
        scenes: Vec<Scene>,
        audio: Audio,
        captions: Captions,
        /// Free-form production notes kept with the project (brief, sources, decisions).
        meta: Map<Value>,
    }
    Output {
        width: u32 = 1920,
        height: u32 = 1080,
        fps: f64 = 30.0,
        /// Encoder quality, lower is better. Applies to x264, x265 and VP9.
        crf: u32 = 17,
        /// Keep transparency (MOV ProRes 4444, WebM or PNG output).
        alpha: bool = false,
        /// Integrated loudness target in LUFS.
        loudness: f64 = -14.0,
        /// Additional named sizes, for example {"vertical": {"width": 1080, "height": 1920}}.
        variants: Map<Size>,
    }
    Size { width: u32 = 1080, height: u32 = 1920 }
    /// Named colours and fonts used across the project.
    Brand {
        /// Colour names used by layers. Conventional names: bg, fg, muted, accent, accent2, surface.
        colors: Map<String>,
        /// Font roles: display, body, mono, hand.
        fonts: Map<String>,
        logo: Option<String>,
        /// Extra colours QA should accept as on-brand.
        allow: Vec<String>,
        /// When true, QA reports any colour outside the brand set.
        strict: bool = false,
    }
    /// A file used by the project, with provenance.
    Asset {
        /// Path relative to the project folder.
        src: String,
        /// SPDX identifier or a short licence statement.
        license: String,
        source: String,
        author: String,
        /// Description for accessibility and search.
        alt: String,
        /// blake3 of the file, written by `video assets lock`.
        hash: Option<String>,
    }
    /// Tabular data with provenance. Rows are inline or loaded from a CSV or JSON file.
    Data {
        src: Option<String>,
        rows: Vec<Map<Value>>,
        source: String,
        url: String,
        license: String,
        retrieved: String,
    }
    /// Persistent look of a 2D character. The same id looks the same in every scene.
    Character {
        name: String,
        /// "flat" (filled shapes), "line" (hand-drawn stick figure) or "paper" (cutout with shadows).
        style: CharStyle,
        skin: String = "#e8b48f".into(),
        hair: String = "#2b2024".into(),
        hair_style: HairStyle,
        top: String = "#3d5a80".into(),
        bottom: String = "#22303c".into(),
        shoes: String = "#1a1a1a".into(),
        /// Line colour for line characters and facial features.
        ink: String = "#1c1c1c".into(),
        /// Body build: 1 is average.
        build: f64 = 1.0,
        /// Head size relative to body, 1 is average.
        head: f64 = 1.0,
        /// Any of: glasses, hat, scarf, backpack, beard, cape, antenna, headphones, skirt.
        accessories: Vec<String>,
        /// Voice id for dialogue (see `video catalog voices`).
        voice: Option<String>,
        /// Speaking speed.
        rate: f64 = 1.0,
        /// Models, agents and automatic repair leave a locked item as it is.
        locked: bool = false,
    }
    Component {
        description: String,
        /// Default parameter values.
        params: Map<Value>,
        layers: Vec<Value>,
    }
    Scene {
        id: String,
        name: String,
        /// Models, agents and automatic repair leave a locked item as it is.
        locked: bool = false,
        /// Seconds. Omit to fit the scene to its speech.
        duration: Option<f64>,
        /// Seconds added after speech when the duration is automatic.
        pad: f64 = 0.8,
        background: Option<Paint>,
        /// 2D camera over all layers that are not `fixed`.
        camera: Camera2d,
        /// Drawn first to last.
        layers: Vec<Layer>,
        /// Applied to the finished frame.
        effects: Vec<Effect>,
        /// How this scene enters from the previous one.
        transition: Option<Transition>,
        /// Narrator text. `[mark]` records a time that layers can use as "cue:mark".
        narration: Option<String>,
        /// Character lines and extra narration.
        speech: Vec<Speech>,
        sfx: Vec<Sfx>,
        motion_blur: Option<MotionBlur>,
        /// Playback speed ramp for the picture. 1 is normal.
        speed: Option<Num>,
        /// Skills used to build the scene, for traceability.
        skills: Vec<String>,
        notes: String,
        /// Choices shown at the end of the scene by the interactive HTML export.
        choices: Vec<Choice>,
    }
    Choice { label: String, /** Scene id to jump to. */ to: String }
    Camera2d { x: Num = n(0.0), y: Num = n(0.0), zoom: Num = n(1.0), rotation: Num = n(0.0),
        /// Handheld shake amplitude in pixels.
        shake: Num = n(0.0), /** Shake speed. */ shake_speed: f64 = 1.0 }
    MotionBlur { samples: u32 = 8, /** Fraction of the frame the shutter is open. */ shutter: f64 = 0.5 }
    Transition { r#type: TransitionKind, duration: f64 = 0.6, ease: Option<String>, color: Option<String>,
        /** left, right, up or down. */ direction: Option<Direction> }
    Speech {
        /// "narrator" or a character id.
        who: String = "narrator".into(),
        text: String,
        /// Start in scene seconds. Omit to follow the previous line.
        at: Option<f64>,
        /// Silence before this line when `at` is omitted.
        gap: f64 = 0.25,
        gain: f64 = 0.0,
        pan: f64 = 0.0,
        /// Recorded audio to use instead of speech synthesis (asset id).
        asset: Option<String>,
    }
    Sfx { /** Scene seconds, or "cue:mark". */ at: f64 = 0.0, name: String, /** dB */ gain: f64 = 0.0, pan: f64 = 0.0, /** Playback pitch. */ pitch: f64 = 1.0, /** Length override in seconds. */ length: Option<f64> }
    Audio {
        /// Narrator voice id.
        voice: Option<String>,
        rate: f64 = 1.0,
        tracks: Vec<AudioTrack>,
        /// Normalise the mix to `output.loudness`.
        normalize: bool = true,
    }
    AudioTrack {
        id: String,
        /// Models, agents and automatic repair leave a locked item as it is.
        locked: bool = false,
        /// "music" (generated score), "ambience" (generated) or "file".
        kind: TrackKind,
        /// Generator preset for music or ambience.
        preset: Option<String>,
        /// Asset id when kind is "file".
        asset: Option<String>,
        bpm: Option<f64>,
        /// Such as "Am", "C", "F#m".
        key: Option<String>,
        /// 0..1 arrangement density over project time.
        intensity: Num = n(0.6),
        start: f64 = 0.0,
        end: Option<f64>,
        /// dB
        gain: f64 = 0.0,
        fade_in: f64 = 0.5,
        fade_out: f64 = 2.0,
        /// dB of reduction under speech.
        duck: f64 = 9.0,
        pan: f64 = 0.0,
        /// Limit to one scene.
        scene: Option<String>,
        muted: bool = false,
    }
    Captions {
        /// Burn captions into the picture. Subtitle files are always available from `video export`.
        burn: bool = false,
        /// "plain", "box" or "karaoke".
        style: CaptionStyle,
        size: Option<f64>,
        color: String = "#ffffff".into(),
        highlight: Option<String>,
        /// Vertical centre as a fraction of height.
        y: f64 = 0.88,
        max_words: usize = 7,
        font: Option<String>,
    }

    Mask {
        /// The mask is drawn from these layers.
        layers: Vec<Layer>,
        /// Use brightness instead of alpha.
        luma: bool = false,
        invert: bool = false,
        /// Blur of the mask edge in pixels.
        feather: Num = n(0.0),
    }
    /// Entrance or exit animation from the preset library.
    Motion {
        preset: String,
        duration: f64 = 0.7,
        delay: f64 = 0.0,
        /// Animate text by unit instead of as a block.
        by: Option<Unit>,
        /// Seconds between units.
        stagger: f64 = 0.04,
        ease: Option<String>,
        /// Unit order.
        order: Order,
    }
    LoopMotion { preset: String, speed: f64 = 1.0, amount: f64 = 1.0, phase: f64 = 0.0 }
    Stroke {
        color: Col = "fg".into(),
        width: Num = n(4.0),
        dash: Vec<f64>,
        dash_offset: Option<Num>,
        /// Draw only part of the path, 0..1.
        trim_start: Option<Num>,
        trim_end: Option<Num>,
        /// "round" (default), "butt" or "square".
        cap: Cap,
    }
    /// Makes edges look hand-drawn, redrawn a few times per second.
    Sketch { amount: f64 = 2.5, /** Redraws per second. */ boil: f64 = 6.0, /** Overlapping strokes. */ passes: u32 = 2 }

    Text {
        /// Text to draw. `{accent|words}` colours words and `{b|words}` sets them bold.
        text: String,
        /// Font family or a role: display, body, mono, hand.
        font: String = "display".into(),
        size: Num = n(96.0),
        weight: u16 = 400,
        italic: bool = false,
        color: Paint = Paint::Solid("fg".into()),
        align: Align,
        /// Wrap width in pixels or percent.
        width: Option<Num>,
        /// Most lines the text may take. Longer text gets smaller to fit. Needs `width`.
        max_lines: Option<usize>,
        line_height: f64 = 1.15,
        /// Letter spacing in em.
        tracking: Num = n(0.0),
        uppercase: bool = false,
        stroke: Option<Stroke>,
        /// Fraction of characters shown, for typing effects.
        typed: Option<Num>,
        /// Show a caret after the typed text.
        caret: bool = false,
        /// Filled plate behind the text.
        plate: Option<Plate>,
        /// Animated number inserted where the text contains `#`.
        value: Option<Num>,
        /// Decimals for `value`.
        decimals: usize = 0,
        sketch: Option<Sketch>,
    }
    Plate { color: Paint = Paint::Solid("surface".into()), pad_x: f64 = 28.0, pad_y: f64 = 16.0, radius: f64 = 12.0 }
    ShapeLayer {
        shape: ShapeKind,
        width: Num = n(200.0),
        height: Num = n(200.0),
        radius: Num = n(0.0),
        /// SVG path data for `path`, centred on its own bounding box unless `raw` is set.
        d: Option<String>,
        raw: bool = false,
        /// Second path to morph towards.
        morph_to: Option<String>,
        morph: Option<Num>,
        /// Points for `line`, `polyline`, `curve` and `arrow`, relative to the layer position.
        points: Vec<[Num; 2]>,
        /// Sides for `polygon`, points for `star`, teeth for `gear`.
        sides: u32 = 6,
        /// Inner radius ratio for `star`, `ring` and `gear`.
        inner: Num = n(0.5),
        /// Degrees for `arc` and `pie`.
        start_angle: Num = n(0.0),
        sweep: Num = n(360.0),
        fill: Option<Paint>,
        stroke: Option<Stroke>,
        sketch: Option<Sketch>,
    }
    ImageLayer {
        /// Asset id or path of a PNG, JPEG, WebP or SVG file.
        src: String,
        width: Option<Num>,
        height: Option<Num>,
        fit: Fit,
        radius: Num = n(0.0),
        /// Pan and zoom inside the frame: zoom 1 fits, focus 0..1 picks the centre.
        zoom: Num = n(1.0),
        focus_x: Num = n(0.5),
        focus_y: Num = n(0.5),
    }
    VideoLayer {
        src: String,
        width: Option<Num>,
        height: Option<Num>,
        fit: Fit,
        radius: Num = n(0.0),
        zoom: Num = n(1.0),
        focus_x: Num = n(0.5),
        focus_y: Num = n(0.5),
        /// Seconds into the source where the clip begins.
        from: f64 = 0.0,
        speed: f64 = 1.0,
        looped: bool = false,
        reverse: bool = false,
        /// Remove this colour, such as a green screen.
        key_color: Option<String>,
        key_tolerance: f64 = 0.18,
        key_softness: f64 = 0.08,
        /// Mix the clip's own audio into the scene.
        audio: bool = false,
    }
    Group { layers: Vec<Layer>, /** Clip children to this box, centred on the group. */ clip: Option<[f64; 2]>,
        /// Repeat the children; use `i` and `n` in expressions.
        repeat: Option<u32>,
        /// Seconds each repeat is delayed.
        repeat_delay: f64 = 0.0 }
    Chart {
        kind: ChartKind,
        /// Id in `data`.
        data: String,
        /// Column with category labels or x values.
        x_field: String,
        /// Column with values.
        y_field: String,
        /// Column that separates series.
        series: Option<String>,
        /// Column with the time step, for `race`.
        time: Option<String>,
        /// Keep only rows where the column equals one of the values.
        filter: Map<Vec<Value>>,
        /// Largest values first.
        sort: bool = false,
        limit: Option<usize>,
        width: Num = n(1400.0),
        height: Num = n(700.0),
        /// 0..1 build-up of the chart.
        progress: Num = n(1.0),
        /// Current position in the `time` column, for `race`; also reveals `line` and `area` up to that x value.
        at: Option<Num>,
        /// Colours by series or category. Others use the style palette.
        colors: Map<String>,
        /// Series or categories to emphasise. Others are dimmed.
        highlight: Vec<String>,
        /// Value format: "0", "0.0", "0,0", "0%", "$0,0", "0a" (1.2M).
        format: String = "0,0".into(),
        x_title: String,
        y_title: String,
        /// Fixed value range. Bars must include zero.
        min: Option<f64>,
        max: Option<f64>,
        labels: bool = true,
        grid: bool = true,
        size: f64 = 26.0,
        notes: Vec<ChartNote>,
        font: String = "body".into(),
    }
    ChartNote { x: Value, y: Option<f64>, text: String, /** Scene seconds when it appears. */ start: f64 = 0.0, dy: f64 = -60.0 }
    /// World map or globe drawn from a GeoJSON asset or the built-in public-domain country outlines.
    MapLayer {
        /// GeoJSON asset id. Empty uses the built-in world outlines.
        src: String,
        projection: Projection,
        width: Num = n(1600.0),
        height: Num = n(800.0),
        /// Longitude and latitude at the centre.
        lon: Num = n(0.0),
        lat: Num = n(0.0),
        zoom: Num = n(1.0),
        fill: Col = "surface".into(),
        line: Col = "muted".into(),
        /// Sphere colour for globes.
        ocean: Option<Col>,
        /// Shade countries by a value: data id, ISO code column and value column.
        data: Option<String>,
        code: String = "code".into(),
        value: String = "value".into(),
        low: String = "surface".into(),
        high: String = "accent".into(),
        markers: Vec<Marker>,
        routes: Vec<Route>,
        graticule: bool = false,
        size: f64 = 28.0,
    }
    Marker { lon: f64 = 0.0, lat: f64 = 0.0, label: String, color: Col = "accent".into(), start: f64 = 0.0, size: f64 = 10.0 }
    Route { from: [f64; 2] = [0.0; 2], to: [f64; 2] = [0.0; 2], color: Col = "accent".into(), progress: Num = n(1.0), width: f64 = 4.0 }
    /// Node-link diagram with an automatic force layout or fixed positions.
    Network {
        nodes: Vec<Node>,
        links: Vec<Link>,
        width: Num = n(1500.0),
        height: Num = n(800.0),
        size: f64 = 26.0,
        progress: Num = n(1.0),
        /// "force", "ring", "flow" (left to right by depth) or "tree" (top to bottom).
        layout: GraphLayout,
        color: Col = "accent".into(),
        /// Small pulses travelling along links.
        flow: bool = false,
        font: String = "body".into(),
    }
    Node { id: String, label: String, x: Option<f64>, y: Option<f64>, r: f64 = 26.0, color: Option<Col>, start: f64 = 0.0 }
    Link { from: String, to: String, label: String, weight: f64 = 1.0, start: f64 = 0.0 }
    /// Mathematical plane: axes, functions, vectors, areas and points.
    Plot {
        width: Num = n(1200.0),
        height: Num = n(800.0),
        x_min: Num = n(-5.0), x_max: Num = n(5.0), y_min: Num = n(-3.0), y_max: Num = n(3.0),
        axes: bool = true,
        grid: bool = true,
        ticks: bool = true,
        items: Vec<PlotItem>,
        size: f64 = 26.0,
        color: Col = "muted".into(),
    }
    PlotItem {
        kind: PlotKind,
        /// Function of x (or of u for `param`, using x as the parameter), with t for time.
        f: String,
        /// Second function: y(u) for `param`, vertical component for `field`, lower curve for `area`.
        g: String,
        from: Option<Num>,
        to: Option<Num>,
        /// Points for `point`, `vector`, `polygon`.
        points: Vec<[Num; 2]>,
        color: Col = "accent".into(),
        width: f64 = 5.0,
        /// 0..1 drawn.
        progress: Num = n(1.0),
        label: String,
        dash: bool = false,
        opacity: Num = n(1.0),
        /// Rectangle count for `riemann`.
        count: Num = n(20.0),
    }
    /// Formula in a small TeX subset: ^ _ \frac \sqrt \sum \int greek letters, \cdot, \vec, \text and matrices.
    Math { tex: String, size: Num = n(80.0), color: Col = "fg".into(), /** Reveal left to right, 0..1. */ progress: Num = n(1.0), align: Align }
    CharacterLayer {
        /// Id in `characters`.
        character: String,
        /// Height in pixels.
        height: Num = n(560.0),
        /// "left", "right" or "front".
        facing: Facing,
        /// What the character does over time.
        acts: Vec<Act>,
        /// Expression changes.
        faces: Vec<Face>,
        /// Point to look at in canvas pixels.
        look_x: Option<Num>,
        look_y: Option<Num>,
        /// Object in the near hand: book, phone, cup, lantern, flag, sword, flower, box, tablet, umbrella, balloon.
        holding: Option<String>,
        /// Ground shadow.
        shadow: bool = true,
        sketch: Option<Sketch>,
    }
    Act { t: f64 = 0.0, r#do: ActKind }
    Face { t: f64 = 0.0, face: FaceKind }
    Particles {
        preset: ParticleKind,
        /// Particles per second.
        rate: f64 = 40.0,
        life: f64 = 4.0,
        size: f64 = 8.0,
        speed: f64 = 1.0,
        colors: Vec<String>,
        /// Emission area. Defaults to a sensible area for the preset.
        width: Option<f64>,
        height: Option<f64>,
        wind: Num = n(0.0),
        gravity: Option<f64>,
        /// Emit everything at once at this time.
        burst: Option<f64>,
    }
    /// Full-frame or boxed procedural pattern.
    Backdrop {
        pattern: PatternKind,
        colors: Vec<String>,
        /// Pattern size multiplier.
        size: f64 = 1.0,
        speed: f64 = 1.0,
        width: Option<Num>,
        height: Option<Num>,
        /// Contrast of the pattern, 0..1.
        amount: Num = n(1.0),
        angle: f64 = 0.0,
    }
    Waveform {
        /// Audio track id, "speech", "mix" or a character id.
        track: String = "mix".into(),
        mode: WaveMode,
        width: Num = n(1200.0),
        height: Num = n(260.0),
        bars: usize = 64,
        color: Paint = Paint::Solid("accent".into()),
        radius: Num = n(180.0),
    }
    /// Pixel art from rows of characters. Each character maps to a palette colour; '.' and space are empty.
    PixelArt { frames: Vec<Vec<String>>, palette: Map<String>, size: Num = n(12.0), fps: f64 = 6.0 }
    /// Isometric boxes.
    Iso { boxes: Vec<IsoBox>, tile: Num = n(60.0), /** Rotation of the view in quarter turns. */ turn: f64 = 0.0 }
    IsoBox { x: Num = n(0.0), y: Num = n(0.0), z: Num = n(0.0), w: Num = n(1.0), d: Num = n(1.0), h: Num = n(1.0), color: Col = "accent".into(), label: String, windows: bool = false }
    /// Source code with syntax colours, typed or highlighted by line.
    Code { code: String, lang: String = "rust".into(), size: f64 = 30.0, width: Num = n(1200.0), typed: Num = n(1.0), /** Emphasised lines, 1-based: [[time, first, last]]. */ focus: Vec<[f64; 3]>, title: String, numbers: bool = true, frame: bool = true }
    /// Rigid bodies simulated by Rapier with a fixed step.
    Physics {
        gravity: f64 = 980.0,
        bodies: Vec<Body>,
        /// Static walls at the canvas edges: any of floor, left, right, ceiling.
        walls: Vec<String> = vec!["floor".into()],
        bounce: f64 = 0.35,
        friction: f64 = 0.6,
    }
    Body {
        shape: BodyShape, x: f64 = 0.0, y: f64 = 0.0, width: f64 = 80.0, height: f64 = 80.0, rotation: f64 = 0.0,
        vx: f64 = 0.0, vy: f64 = 0.0, spin: f64 = 0.0, fixed: bool = false, color: Col = "accent".into(), text: String,
        /// Scene seconds when the body appears.
        start: f64 = 0.0, density: f64 = 1.0,
        /// Stack this many copies upward.
        count: u32 = 1,
    }
    /// Hanging cloth, flag or banner, simulated with Verlet integration.
    Cloth { width: f64 = 700.0, height: f64 = 420.0, /** "left" (flag), "top" (curtain) or "corners". */ pin: Pin, wind: f64 = 1.0, colors: Vec<String> = vec!["accent".into(), "accent2".into()], /** stripes, solid, checker */ pattern: ClothPattern, text: String }

    /// 3D scene of procedural solids rendered on the GPU: reflections, soft shadows, fog, depth of field.
    World {
        camera: Camera3d,
        sky: Sky,
        fog: Fog,
        lights: Vec<Light>,
        materials: Map<Material>,
        objects: Vec<Object>,
        /// Samples per pixel at final quality.
        samples: u32 = 24,
        /// Reflection bounces.
        bounces: u32 = 2,
        exposure: Num = n(1.0),
        bloom: Num = n(0.35),
        /// Leave the sky transparent.
        transparent: bool = false,
        /// Shutter as a fraction of the frame.
        shutter: f64 = 0.4,
        /// Drifting height fog banks and light shafts, 0 disables.
        volumetrics: Num = n(0.0),
        max_distance: f64 = 200.0,
        /// Gravitational lens: bends light and draws an accretion disc.
        black_hole: Option<BlackHole>,
    }
    BlackHole { pos: [Num; 3] = [n(0.0), n(0.0), n(0.0)], /** Schwarzschild radius. */ radius: Num = n(1.0), disc_inner: f64 = 2.6, disc_outer: f64 = 9.0, brightness: Num = n(1.0), color: String = "#ffb070".into(), tilt: f64 = 0.0, spin: f64 = 1.0 }
    Camera3d {
        pos: [Num; 3] = [n(0.0), n(2.0), n(8.0)],
        target: [Num; 3] = [n(0.0), n(0.0), n(0.0)],
        /// Vertical field of view in degrees.
        fov: Num = n(38.0),
        roll: Num = n(0.0),
        /// Lens opening. 0 keeps everything sharp.
        aperture: Num = n(0.0),
        /// Focus distance. Omit to focus on the target.
        focus: Option<Num>,
        shake: Num = n(0.0),
    }
    Sky {
        kind: SkyKind,
        top: Col = "#0b1026".into(),
        horizon: Col = "#3a4a7a".into(),
        ground: Col = "#101014".into(),
        /// Direction towards the sun: azimuth and elevation in degrees.
        sun_azimuth: Num = n(40.0),
        sun_elevation: Num = n(30.0),
        sun_color: Col = "#fff1d6".into(),
        sun: Num = n(2.5),
        /// Brightness of the environment as a light.
        ambient: Num = n(1.0),
        stars: f64 = 0.0,
        clouds: f64 = 0.0,
        /// Milky-way style nebula strength.
        nebula: f64 = 0.0,
    }
    Fog { color: Col = "#8090b0".into(), density: Num = n(0.0), /** Fog thins out above this height. */ height: f64 = 1000.0 }
    Light {
        /// "point", "area" (softbox facing the target) or "spot".
        kind: LightKind,
        pos: [Num; 3] = [n(3.0), n(5.0), n(3.0)],
        target: [Num; 3] = [n(0.0), n(0.0), n(0.0)],
        color: Col = "#ffffff".into(),
        intensity: Num = n(30.0),
        /// Radius of the source; larger gives softer shadows.
        size: f64 = 1.0,
        /// Half-angle for spots.
        angle: f64 = 30.0,
        shadows: bool = true,
    }
    Material {
        color: Col = "#c0c0c0".into(),
        /// Second colour used by patterns.
        color2: Col = "#404040".into(),
        roughness: f64 = 0.5,
        metal: f64 = 0.0,
        /// Glow strength.
        emission: Num = n(0.0),
        emission_color: Option<Col>,
        /// Clear lacquer layer, 0..1.
        coat: f64 = 0.0,
        /// See-through amount, 0..1, with refraction.
        glass: f64 = 0.0,
        ior: f64 = 1.45,
        pattern: SurfaceKind,
        /// Pattern size in world units.
        scale: f64 = 1.0,
        bump: f64 = 0.0,
    }
    Object {
        id: String,
        shape: Solid,
        /// Half-extents for boxes; [radius, height/2, _] for cylinders, cones and capsules; [radius, tube, _] for a torus; [radius,_,_] for a sphere.
        size: [Num; 3] = [n(1.0), n(1.0), n(1.0)],
        pos: [Num; 3] = [n(0.0), n(0.0), n(0.0)],
        /// Euler degrees applied Y, X, Z.
        rot: [Num; 3] = [n(0.0), n(0.0), n(0.0)],
        scale: Num = n(1.0),
        /// Rounded edges.
        round: f64 = 0.0,
        /// Hollow shell thickness, 0 is solid.
        shell: f64 = 0.0,
        material: String,
        /// How it combines with the previous solids in the same group.
        op: SolidOp,
        /// Blend radius for smooth operations.
        blend: f64 = 0.2,
        /// Children combined as one solid. Children use the parent's transform.
        children: Vec<Object>,
        /// Radius profile from bottom to top for `lathe`, as [radius, height] pairs.
        profile: Vec<[f64; 2]>,
        /// Text, SVG path or character outline for `extrude`.
        text: Option<String>,
        font: String = "display".into(),
        d: Option<String>,
        /// Model for `mesh`: a .glb, .obj or .stl file, as an asset id or path. It is centred and scaled to fit `size`. Give an open surface a `shell`.
        src: Option<String>,
        /// Repeat on a grid. Used for cities, forests and crowds.
        repeat: Option<Repeat>,
        /// Surface displacement strength and size, for rocks, ice and terrain.
        displace: Num = n(0.0),
        displace_scale: f64 = 1.0,
        /// Twist in degrees per unit of height.
        twist: Num = n(0.0),
        hidden: bool = false,
    }
    Repeat {
        /// Cell size on x and z.
        every: [f64; 2] = [4.0, 4.0],
        /// Limit in cells either side of the origin, 0 is endless.
        count: [u32; 2] = [0, 0],
        /// Random height multiplier range.
        height: [f64; 2] = [1.0, 1.0],
        /// Random horizontal offset, 0..1 of the free space.
        jitter: f64 = 0.0,
        /// Leave cells empty with this probability.
        gaps: f64 = 0.0,
        /// Move whole rows along x at this speed; alternate rows run in opposite directions.
        flow: f64 = 0.0,
        /// Keep this many units clear around the z axis, for a street or valley.
        corridor: f64 = 0.0,
        /// Random turn around the vertical axis.
        spin: bool = false,
    }
    /// Custom WGSL fragment: `fn image(uv: vec2f, px: vec2f) -> vec4f` with `u.time`, `u.size`, `u.p0..p3`.
    Shader { code: String, params: Vec<Num>, colors: Vec<Col>, width: Option<Num>, height: Option<Num> }
    /// HTML, JavaScript or TSX page rendered in headless Chromium on a frame-accurate clock.
    Web { /** Entry file in the project: .html, .js, .ts or .tsx. */ src: String, /** npm packages made available by name. */ libs: Vec<String>, props: Map<Value>, width: Option<f64>, height: Option<f64> }
    /// Scene rendered by Blender: a script that builds the scene, or a `world` description.
    Blender { script: Option<String>, file: Option<String>, world: Option<World>, engine: BlenderEngine, samples: u32 = 64, props: Map<Value>, transparent: bool = false }
    /// Any program that writes frames, such as Manim. Requires `--allow-exec`.
    Command { run: Vec<String>, /** File or `%05d.png` pattern the program writes, relative to `{out}`. */ output: String, version: String }
    /// Picture or clip from a generative provider. Falls back to `fallback` when no provider is configured.
    Generated { provider: Option<String>, task: GenTask, prompt: String, params: Map<Value>, fallback: Option<Box<Layer>>, width: Option<Num>, height: Option<Num>, fit: Fit }
    ComponentRef { /** Component id from the project or the built-in library. */ r#use: String, params: Map<Value> }
}

names! {
    CharStyle { Flat, Line, Paper }
    HairStyle { Short, Long, Bun, Bald, Curly, Spiky, Bob, Ponytail }
    CaptionStyle { Plain, Box, Karaoke }
    TrackKind { Music, Ambience, File }
    Unit { Char, Word, Line }
    Order { Forward, Reverse, Center, Random }
    Cap { Round, Butt, Square }
    Align { Center, Left, Right }
    Direction { Left, Right, Up, Down }
    Fit { Cover, Contain, Fill }
    Facing { Right, Left, Front }
    ShapeKind { Rect, Ellipse, Polygon, Star, Ring, Arc, Pie, Line, Polyline, Curve, Arrow, Path, Gear, Heart, Cross, Check, Bubble }
    ChartKind { Column, Bar, Line, Area, Scatter, Donut, Race, Timeline, Stacked }
    Projection { Natural, Mercator, Globe }
    GraphLayout { Force, Ring, Flow, Tree }
    PlotKind { Function, Param, Area, Riemann, Point, Vector, Polygon, Field, Tangent }
    ActKind { Idle, Walk, Run, Wave, Point, Talk, Jump, Sit, Nod, Shake, Think, Cheer, Sad, Shrug, Reach, Dance, Clap, Fall, Lookup }
    FaceKind { Neutral, Happy, Sad, Angry, Surprised, Worried, Laugh, Wink, Sleepy, Smirk }
    ParticleKind { Dust, Snow, Rain, Confetti, Sparks, Embers, Bubbles, Smoke, Stars, Petals, Fireflies, Burst }
    PatternKind { Gradient, Mesh, Noise, Grid, Dots, Stripes, Rays, Paper, Waves, Hex, Topo, Halftone, Plaid, Aurora, Circuit, Checker }
    WaveMode { Bars, Line, Circle, Mirror }
    BodyShape { Box, Ball, Text }
    Pin { Left, Top, Corners }
    ClothPattern { Stripes, Solid, Checker }
    SkyKind { Gradient, Studio, Day, Sunset, Night, Space }
    LightKind { Point, Area, Spot }
    SurfaceKind { Plain, Noise, Checker, Grid, Windows, Brushed, Wood, Marble, Bricks, Panels, Water, Sand, Grass, Rock, Snow, Stripes, Hazard, Leather, Dial }
    Solid { Sphere, Box, Cylinder, Cone, Torus, Capsule, Plane, Lathe, Extrude, Group, Ellipsoid, HexPrism, Terrain, Ocean, Tower, Gear, Link, Octahedron, Mesh }
    SolidOp { Union, Subtract, Intersect, Smooth, SmoothSubtract }
    BlenderEngine { Cycles, Eevee }
    GenTask { Image, Video, Upscale, RemoveBackground, Interpolate }
    TransitionKind { Crossfade, Cut, FadeColor, Push, Slide, Wipe, Iris, Zoom, Whip, Glitch, Blinds, Clock, Pixelate, Dissolve, Ripple, Flash, Morph, Curtain, Cube, Ink }
    Blend { Normal, Multiply, Screen, Overlay, Add, Darken, Lighten, Difference, SoftLight, HardLight, ColorDodge, ColorBurn, Exclusion, Color, Luminosity }
}

/// A colour or gradient.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Paint {
    Solid(Col),
    Gradient(Gradient),
}
spec! {
    Gradient { kind: GradientKind, colors: Vec<Col>, /** 0..1 stops; evenly spaced when omitted. */ stops: Vec<f64>, /** Degrees, 0 runs left to right. */ angle: Num = n(90.0) }
}
names! { GradientKind { Linear, Radial } }

macro_rules! kinds {
    ($(#[$m:meta])* $en:ident { $($v:ident($t:ty) = $s:literal),* $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
        #[serde(tag = "type")]
        pub enum $en { $(#[serde(rename = $s)] $v($t)),* }
        impl $en {
            pub const NAMES: &'static [&'static str] = &[$($s),*];
            pub fn name(&self) -> &'static str { match self { $(Self::$v(_) => $s),* } }
        }
    };
}

kinds! {
    /// What a layer draws, chosen by `type`.
    Kind {
        Text(Text) = "text", Shape(ShapeLayer) = "shape", Image(ImageLayer) = "image", Video(VideoLayer) = "video",
        Group(Group) = "group", Component(ComponentRef) = "component", Chart(Chart) = "chart", Map(MapLayer) = "map",
        Network(Network) = "network", Plot(Plot) = "plot", Math(Math) = "math", Character(CharacterLayer) = "character",
        Particles(Particles) = "particles", Backdrop(Backdrop) = "backdrop", Waveform(Waveform) = "waveform",
        PixelArt(PixelArt) = "pixelArt", Iso(Iso) = "iso", Code(Code) = "code", Physics(Physics) = "physics", Cloth(Cloth) = "cloth",
        World(World) = "world", Shader(Shader) = "shader", Web(Web) = "web", Blender(Blender) = "blender",
        Command(Command) = "command", Generated(Generated) = "generated",
    }
}

kinds! {
    /// Image effect.
    Effect {
        Blur(Amount) = "blur", Glow(Glow) = "glow", Shadow(Shadow) = "shadow", Outline(Outline) = "outline",
        Grade(Grade) = "grade", Pixelate(Amount) = "pixelate", Chromatic(Amount) = "chromatic", Grain(Amount) = "grain",
        Vignette(Amount) = "vignette", Glitch(Amount) = "glitch", Wave(Wave) = "wave", Posterize(Amount) = "posterize",
        Halftone(Amount) = "halftone", Scanlines(Amount) = "scanlines", Duotone(Duotone) = "duotone", Bloom(Amount) = "bloom",
        Rough(Amount) = "rough", Sharpen(Amount) = "sharpen", Letterbox(Amount) = "letterbox", StepTime(Amount) = "stepTime",
        Shine(Shine) = "shine", LightLeak(Amount) = "lightLeak",
    }
}
spec! {
    /// Strength of an effect. For stepTime this is frames per second, for letterbox the picture ratio.
    Amount { amount: Num = n(1.0) }
    Glow { radius: Num = n(24.0), color: Option<Col>, strength: Num = n(1.0) }
    Shadow { x: Num = n(0.0), y: Num = n(12.0), blur: Num = n(24.0), color: Col = "#00000080".into() }
    Outline { width: f64 = 6.0, color: Col = "#ffffff".into() }
    /// Colour correction. 0 means unchanged.
    Grade { exposure: Num = n(0.0), contrast: Num = n(0.0), saturation: Num = n(0.0), temperature: Num = n(0.0), tint: Num = n(0.0), hue: Num = n(0.0), lift: Num = n(0.0),
        /// Named look: tealOrange, noir, vintage, bleach, cool, warm, matrix, dream.
        look: Option<String>, mix: Num = n(1.0) }
    Wave { amount: Num = n(8.0), length: f64 = 160.0, speed: f64 = 1.0 }
    Duotone { dark: Col = "bg".into(), light: Col = "accent".into(), mix: Num = n(1.0) }
    Shine { /** Position of the light sweep, 0..1. */ at: Num = n(0.5), width: f64 = 0.12, strength: f64 = 0.8, angle: f64 = 20.0 }
}

spec! {
    /// Properties shared by every layer type.
    Common {
        id: String,
        name: String,
        /// Scene seconds, or "cue:mark" with an optional offset such as "cue:mark+0.5".
        start: f64 = 0.0,
        end: Option<f64>,
        /// Canvas position in pixels or percent. Defaults to the centre.
        x: Option<Num>,
        y: Option<Num>,
        scale: Num = n(1.0),
        scale_x: Num = n(1.0),
        scale_y: Num = n(1.0),
        rotation: Num = n(0.0),
        skew_x: Num = n(0.0),
        opacity: Num = n(1.0),
        /// Fraction of the layer box that sits on the position.
        anchor: [f64; 2] = [0.5, 0.5],
        blend: Blend,
        mask: Option<Box<Mask>>,
        effects: Vec<Effect>,
        r#in: Option<Motion>,
        out: Option<Motion>,
        r#loop: Option<LoopMotion>,
        /// Parallax: 0 sticks to the camera, 1 is the subject plane, above 1 is foreground.
        depth: f64 = 1.0,
        /// Ignore the scene camera.
        fixed: bool = false,
        hidden: bool = false,
        /// Models, agents and automatic repair leave a locked item as it is.
        locked: bool = false,
        /// "decor" layers are skipped by readability checks.
        role: Option<String>,
        /// Description for accessibility.
        alt: String,
        /// Overrides used when the output is taller than it is wide.
        portrait: Option<Map<Value>>,
    }
}

/// A layer: common properties plus the fields of its type.
#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    pub common: Common,
    pub kind: Kind,
}

impl<'de> Deserialize<'de> for Layer {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let v = Value::deserialize(d)?;
        let id = v.get("id").and_then(Value::as_str).unwrap_or("(no id)").to_string();
        let ty = v.get("type").and_then(Value::as_str).unwrap_or_default().to_string();
        if !Kind::NAMES.contains(&ty.as_str()) {
            return Err(D::Error::custom(format!("layer '{id}': unknown type \"{ty}\". Available: {}", Kind::NAMES.join(", "))));
        }
        let e = |e: serde_json::Error| D::Error::custom(format!("layer '{id}' ({ty}): {e}"));
        Ok(Layer { common: serde_json::from_value(v.clone()).map_err(e)?, kind: serde_json::from_value(v).map_err(e)? })
    }
}
impl Serialize for Layer {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::Error;
        let mut a = serde_json::to_value(&self.common).map_err(S::Error::custom)?;
        let b = serde_json::to_value(&self.kind).map_err(S::Error::custom)?;
        if let (Value::Object(a), Value::Object(b)) = (&mut a, b) {
            a.extend(b);
        }
        a.serialize(s)
    }
}
impl JsonSchema for Layer {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Layer".into()
    }
    fn json_schema(g: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let (a, b) = (g.subschema_for::<Common>(), g.subschema_for::<Kind>());
        schemars::json_schema!({"description": "Common properties plus the fields of the chosen type.", "allOf": [a, b]})
    }
}

impl Default for Layer {
    fn default() -> Self {
        Layer { common: Common::default(), kind: Kind::Group(Group::default()) }
    }
}

impl Layer {
    /// Direct children of groups, masks and fallbacks.
    pub fn children(&self) -> Vec<&Layer> {
        let mut v: Vec<&Layer> = vec![];
        if let Kind::Group(g) = &self.kind {
            v.extend(&g.layers);
        }
        if let Kind::Generated(Generated { fallback: Some(f), .. }) = &self.kind {
            v.push(f);
        }
        if let Some(m) = &self.common.mask {
            v.extend(&m.layers);
        }
        v
    }
    pub fn walk<'a>(&'a self, f: &mut dyn FnMut(&'a Layer)) {
        f(self);
        for c in self.children() {
            c.walk(f);
        }
    }
}
impl Scene {
    pub fn walk<'a>(&'a self, f: &mut dyn FnMut(&'a Layer)) {
        for l in &self.layers {
            l.walk(f);
        }
    }
}

impl World {
    /// Every model file the objects use.
    pub fn models(&self) -> Vec<&str> {
        fn go<'a>(o: &'a Object, out: &mut Vec<&'a str>) {
            out.extend(o.src.as_deref().filter(|_| o.shape == Solid::Mesh));
            o.children.iter().for_each(|c| go(c, out));
        }
        let mut out = vec![];
        self.objects.iter().for_each(|o| go(o, &mut out));
        out
    }
}
