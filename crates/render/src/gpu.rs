//! GPU rendering: 3D worlds as generated ray marchers, and custom WGSL layers.
use crate::{geom::*, mesh, text, Cx};
use anyhow::{anyhow, bail, Context, Result};
use std::{
    collections::HashMap,
    fmt::Write,
    sync::{Arc, Mutex, OnceLock},
};
use tiny_skia::Pixmap;
use vf_core::{anim::Rgba, *};

const TILE: usize = 512;
const MAX_VEC4: usize = 3600;
const ACC: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const OUT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

struct Gpu {
    dev: wgpu::Device,
    queue: wgpu::Queue,
    pipes: HashMap<String, wgpu::RenderPipeline>,
    atlases: HashMap<String, (wgpu::TextureView, wgpu::TextureView)>,
    targets: Option<(u32, u32, wgpu::TextureView, wgpu::Texture, wgpu::Buffer)>,
}
static GPU: OnceLock<Result<(Mutex<Gpu>, String), String>> = OnceLock::new();

fn gpu() -> Result<&'static (Mutex<Gpu>, String)> {
    GPU.get_or_init(|| pollster::block_on(open()).map_err(|e| format!("{e:#}"))).as_ref().map_err(|e| anyhow!("{e}"))
}
/// Name of the adapter in use, for reports.
pub fn adapter() -> Result<String> {
    gpu().map(|g| g.1.clone())
}
async fn open() -> Result<(Mutex<Gpu>, String)> {
    let inst = wgpu::Instance::default();
    let want = std::env::var("FRAMECRAFT_GPU").unwrap_or_default().to_lowercase();
    let mut all = inst.enumerate_adapters(wgpu::Backends::all()).await;
    let rank = |a: &wgpu::Adapter| {
        let i = a.get_info();
        let named = !want.is_empty() && format!("{} {:?}", i.name, i.device_type).to_lowercase().contains(&want);
        let kind = match i.device_type { wgpu::DeviceType::DiscreteGpu => 4, wgpu::DeviceType::IntegratedGpu => 3, wgpu::DeviceType::Cpu => 0, _ => 2 };
        named as i32 * 10 + kind
    };
    all.sort_by_key(|a| -rank(a));
    let mut errs = String::new();
    for a in all {
        let i = a.get_info();
        let lim = wgpu::Limits { max_uniform_buffer_binding_size: 65536, ..wgpu::Limits::downlevel_webgl2_defaults().using_resolution(a.limits()) };
        match a.request_device(&wgpu::DeviceDescriptor { required_limits: lim, ..Default::default() }).await {
            Ok((dev, queue)) => {
                // Errors are reported through scopes; anything else must not abort the process.
                dev.on_uncaptured_error(std::sync::Arc::new(|e| eprintln!("gpu: {e}")));
                return Ok((Mutex::new(Gpu { dev, queue, pipes: HashMap::new(), atlases: HashMap::new(), targets: None }), format!("{} ({:?})", i.name, i.backend)));
            }
            Err(e) => { let _ = write!(errs, "{}: {e}; ", i.name); }
        }
    }
    bail!("no usable GPU or software adapter was found. {errs}")
}

impl Gpu {
    fn pipe(&mut self, src: &str, fmt: wgpu::TextureFormat, add: bool) -> Result<wgpu::RenderPipeline> {
        let key = hash(&[src.as_bytes(), &[add as u8]]);
        if let Some(p) = self.pipes.get(&key) {
            return Ok(p.clone());
        }
        let scope = self.dev.push_error_scope(wgpu::ErrorFilter::Validation);
        let m = self.dev.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(src.into()) });
        if pollster::block_on(scope.pop()).is_some() {
            let i = pollster::block_on(m.get_compilation_info());
            bail!("shader error: {}", i.messages.iter().map(|m| format!("{}{}", m.location.map(|l| format!("line {}: ", l.line_number)).unwrap_or_default(), m.message)).collect::<Vec<_>>().join("; "));
        }
        // Worlds always bind the same four resources, even when a scene leaves some unused.
        let layout = add.then(|| {
            let tex = |view_dimension| wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension, multisampled: false };
            let e = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: wgpu::ShaderStages::FRAGMENT, ty, count: None };
            let b = self.dev.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &[
                e(0, wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }),
                e(1, tex(wgpu::TextureViewDimension::D2)),
                e(2, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
                e(3, tex(wgpu::TextureViewDimension::D3)),
            ] });
            self.dev.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&b)], immediate_size: 0 })
        });
        let scope = self.dev.push_error_scope(wgpu::ErrorFilter::Validation);
        let one = wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add };
        let p = self.dev.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: layout.as_ref(),
            vertex: wgpu::VertexState { module: &m, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState { module: &m, entry_point: Some("fs"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: fmt, blend: add.then_some(wgpu::BlendState { color: one, alpha: one }), write_mask: wgpu::ColorWrites::ALL })] }),
            multiview_mask: None,
            cache: None,
        });
        if let Some(e) = pollster::block_on(scope.pop()) {
            bail!("shader error: {e}");
        }
        self.pipes.insert(key, p.clone());
        Ok(p)
    }
    fn buffer(&self, data: &[u8]) -> wgpu::Buffer {
        let b = self.dev.create_buffer(&wgpu::BufferDescriptor { label: None, size: data.len() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        self.queue.write_buffer(&b, 0, data);
        b
    }
    fn targets(&mut self, w: u32, h: u32) -> (wgpu::TextureView, wgpu::Texture, wgpu::Buffer) {
        if !self.targets.as_ref().is_some_and(|t| (t.0, t.1) == (w, h)) {
            let tex = |f, u| self.dev.create_texture(&wgpu::TextureDescriptor { label: None, size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: f, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | u, view_formats: &[], texture_binding_view_dimension: None });
            let acc = tex(ACC, wgpu::TextureUsages::TEXTURE_BINDING).create_view(&Default::default());
            let out = tex(OUT, wgpu::TextureUsages::COPY_SRC);
            let row = (w * 4).next_multiple_of(256);
            let rb = self.dev.create_buffer(&wgpu::BufferDescriptor { label: None, size: (row * h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
            self.targets = Some((w, h, acc, out, rb));
        }
        let t = self.targets.as_ref().unwrap();
        (t.2.clone(), t.3.clone(), t.4.clone())
    }
    fn draw(&self, enc: &mut wgpu::CommandEncoder, p: &wgpu::RenderPipeline, bg: &wgpu::BindGroup, to: &wgpu::TextureView, clear: bool) {
        let load = if clear { wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT) } else { wgpu::LoadOp::Load };
        let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor { color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: to, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load, store: wgpu::StoreOp::Store } })], ..Default::default() });
        rp.set_pipeline(p);
        rp.set_bind_group(0, bg, &[]);
        rp.draw(0..3, 0..1);
    }
    fn wait(&self) -> Result<()> {
        self.dev.poll(wgpu::PollType::Wait { submission_index: None, timeout: Some(std::time::Duration::from_secs(120)) }).map(|_| ()).context("the GPU stopped responding")
    }
    fn read(&self, mut enc: wgpu::CommandEncoder, out: &wgpu::Texture, rb: &wgpu::Buffer, w: u32, h: u32) -> Result<Pixmap> {
        let row = (w * 4).next_multiple_of(256);
        enc.copy_texture_to_buffer(out.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: rb, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } }, wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 });
        self.queue.submit([enc.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        rb.slice(..).map_async(wgpu::MapMode::Read, move |r| { let _ = tx.send(r); });
        self.wait()?;
        rx.recv()?.context("reading the GPU image back")?;
        let mut p = crate::effects::new(w, h);
        {
            let v = rb.slice(..).get_mapped_range().map_err(|e| anyhow!("{e:?}"))?;
            for (d, s) in p.data_mut().chunks_exact_mut(w as usize * 4).zip(v.chunks_exact(row as usize)) {
                d.copy_from_slice(&s[..w as usize * 4]);
            }
        }
        rb.unmap();
        // tiny-skia requires colour <= alpha.
        for c in p.data_mut().chunks_exact_mut(4) {
            let a = c[3];
            c[..3].iter_mut().for_each(|v| *v = (*v).min(a));
        }
        Ok(p)
    }
}

type V3 = [f32; 3];
type M3 = [V3; 3];
fn v3(v: &[Num; 3], c: &Ctx) -> V3 {
    std::array::from_fn(|i| v[i].get(c) as f32)
}
fn sub(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn norm(a: V3) -> V3 {
    let l = dot(a, a).sqrt().max(1e-9);
    a.map(|v| v / l)
}
/// Display colours are gamma encoded; lighting needs linear values.
fn lin(c: Rgba) -> V3 {
    std::array::from_fn(|i| if c[i] <= 0.04045 { c[i] / 12.92 } else { ((c[i] + 0.055) / 1.055).powf(2.4) })
}
/// World-from-object rotation for Y, X, Z Euler degrees.
fn euler(r: V3) -> M3 {
    let [(sx, cx), (sy, cy), (sz, cz)] = r.map(|v| v.to_radians().sin_cos());
    let m = |a: M3, b: M3| -> M3 { std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum())) };
    m(m([[cy, 0.0, sy], [0.0, 1.0, 0.0], [-sy, 0.0, cy]], [[1.0, 0.0, 0.0], [0.0, cx, -sx], [0.0, sx, cx]]), [[cz, -sz, 0.0], [sz, cz, 0.0], [0.0, 0.0, 1.0]])
}

/// Everything about a world that is fixed for the whole scene.
struct Gen<'a> {
    w: &'a World,
    objs: Vec<&'a Object>,
    mats: Vec<&'a String>,
    /// Slot of each object's data, and of its repeat data and its tile or model.
    slot: Vec<(usize, Option<usize>, Option<(usize, usize)>)>,
    n: usize,
    tiles: Vec<Vec<Poly>>,
    /// Models, and whether each is drawn as an open sheet.
    models: Vec<(Arc<mesh::Mesh>, bool)>,
    keys: String,
}
fn hw(k: Solid) -> &'static str {
    use Solid::*;
    match k { Sphere => "(length(q) - s.x)", Box => "sBox(q, s - r)", Cylinder => "sCyl(q, s - r)", Cone => "sCone(q, s)", Torus => "sTorus(q, s)", Capsule => "sCap(q, s)", Plane => "q.y", Ellipsoid => "sEll(q, s)", HexPrism => "sHex(q, s - r)", Terrain => "sTerrain(q, s)", Ocean => "sOcean(q, s)", Tower => "sTower(q, s, l_c)", Gear => "sGear(q, s)", Link => "sLink(q, s)", Octahedron => "sOct(q, s)", Extrude | Lathe | Group | Mesh => "" }
}
/// Radius of a sphere around the object's origin that contains it, or None for endless solids.
fn bound(o: &Object, c: &Ctx) -> Option<f32> {
    use Solid::*;
    let s = v3(&o.size, c).map(f32::abs);
    let r = match o.shape {
        Sphere => s[0],
        Torus => s[0] + s[1],
        Capsule => s[0] + s[1],
        Cylinder | Cone | HexPrism => (s[0] * 1.2).hypot(s[1]),
        Gear => s[0].hypot(s[1]),
        Link => s[0] + s[1] + s[2],
        Tower => (s[0].hypot(s[2])).hypot(s[1] * 1.3),
        Lathe => o.profile.iter().map(|p| (p[0] as f32).hypot(p[1] as f32)).fold(0.0, f32::max),
        Plane | Terrain | Ocean => return None,
        Group => o.children.iter().try_fold(0f32, |m, k| { let p = v3(&k.pos, c); Some(m.max(dot(p, p).sqrt() + bound(k, c)? * k.scale.get(c).abs() as f32)) })?,
        Mesh => dot(s, s).sqrt() + o.round as f32 + o.shell as f32 / 2.0,
        _ => dot(s, s).sqrt(),
    };
    Some((r + o.displace.get(c).abs() as f32 + if o.shape == Group { o.children.iter().map(|k| k.blend as f32 * 0.25).fold(0.0, f32::max) } else { 0.0 }) * 1.02 + 0.01)
}

impl<'a> Gen<'a> {
    fn new(cx: &Cx, w: &'a World) -> Result<Self> {
        let mut g = Gen { w, objs: vec![], mats: w.materials.keys().collect(), slot: vec![], n: 0, tiles: vec![], models: vec![], keys: String::new() };
        for o in &w.objects {
            g.add(cx, o)?;
        }
        Ok(g)
    }
    fn add(&mut self, cx: &Cx, o: &'a Object) -> Result<()> {
        let at = self.n;
        self.n += 5;
        let rep = o.repeat.as_ref().map(|_| { self.n += 3; self.n - 3 });
        let polys = match o.shape {
            Solid::Lathe => {
                let mut p: Vec<Pt> = o.profile.iter().map(|p| [p[0] as f32, p[1] as f32]).collect();
                if p[0][0] > 0.0 { p.insert(0, [0.0, p[0][1]]) }
                if p[p.len() - 1][0] > 0.0 { p.push([0.0, p[p.len() - 1][1]]) }
                // Mirror so distances near the axis stay correct.
                let m: Vec<Pt> = p.iter().rev().map(|q| [-q[0], q[1]]).collect();
                p.extend(m);
                Some(vec![(p, true)])
            }
            Solid::Extrude => {
                let path = match (&o.text, &o.d) {
                    (Some(t), _) => text::text_path(t, cx.r.project.font(&o.font), 700),
                    (_, Some(d)) => svg_path(d).and_then(centre),
                    _ => None,
                }.with_context(|| format!("object '{}' has nothing to extrude", o.id))?;
                let b = path.bounds();
                let s = v3(&o.size, &cx.c);
                let k = (2.0 * s[0] / b.width()).min(2.0 * s[1] / b.height());
                Some(flatten(&path).into_iter().map(|(p, _)| (p.into_iter().map(|q| [q[0] * k, -q[1] * k]).collect(), true)).collect())
            }
            _ => None,
        };
        let tile = polys.map(|p| {
            let _ = write!(self.keys, "{:?}{:?}{:?}{:?}{:?};", o.text, o.d, o.profile, o.size, cx.r.project.font(&o.font));
            self.n += 2;
            (self.n - 2, share(&mut self.tiles, p))
        });
        let tile = match &o.src {
            Some(src) if o.shape == Solid::Mesh => {
                let m = (model(cx, src)?, o.shell > 0.0);
                let i = self.models.iter().position(|x| x.0.key == m.0.key && x.1 == m.1).unwrap_or_else(|| {
                    let _ = write!(self.keys, "{}{};", m.0.key, m.1);
                    self.models.push(m);
                    self.models.len() - 1
                });
                self.n += 2;
                Some((self.n - 2, i))
            }
            _ => tile,
        };
        self.objs.push(o);
        self.slot.push((at, rep, tile));
        o.children.iter().try_for_each(|c| self.add(cx, c))
    }
    fn idx(&self, o: &Object) -> usize {
        self.objs.iter().position(|x| std::ptr::eq(*x, o)).unwrap()
    }
    /// Emits a function for one object. `id` variants also track material and local position.
    fn emit(&self, out: &mut String, o: &Object, mat: usize, id: bool, c: &Ctx, top: bool) {
        let i = self.idx(o);
        let (at, rep, tile) = self.slot[i];
        let own = self.mats.iter().position(|m| **m == o.material).unwrap_or(mat);
        o.children.iter().for_each(|k| self.emit(out, k, own, id, c, false));
        let x = if id { "i" } else { "" };
        let b = bound(o, c);
        let _ = write!(out, "fn o{i}{x}(p: vec3f) -> vec2f {{ var q = xf(p, {at}u); var s = u.d[{}u].xyz; let r = u.d[{}u].w; let k = u.d[{}u]; var sc = k.x;\n", at + 3, at + 3, at + 4);
        if let Some(r) = rep {
            let hm = o.repeat.as_ref().map(|r| r.height[1].max(r.height[0])).unwrap_or(1.0) as f32;
            let _ = write!(out, "let ce = cell(q, {at}u, {r}u, {:.4}); if (ce.w < 0.0) {{ g_edge = min(g_edge, ce.y * sc + 0.01); return vec2f(1e5, {own}.0); }} if (ce.w == 0.0) {{ return vec2f(1e5, {own}.0); }} q = ce.xyz;\n", b.unwrap_or(1.0) * hm.max(1.0) * 1.05);
            if matches!(o.shape, Solid::Box | Solid::Tower | Solid::Cylinder | Solid::Capsule | Solid::Cone | Solid::HexPrism) {
                out.push_str("q.y += s.y - s.y * ce.w; s.y *= ce.w;\n");
            } else {
                out.push_str("q /= ce.w; sc *= ce.w;\n");
            }
        } else if let Some(b) = b.filter(|_| top && !id && (o.shape == Solid::Group || tile.is_some() || !o.displace.is_static() || o.displace.get(c) != 0.0)) {
            // Far away, the distance to the enclosing sphere is enough. Closer than the
            // reach of ambient occlusion it would draw false shadow rings.
            let _ = write!(out, "let bd = length(q) - {b:.4}; if (bd * sc > max({:.4} * sc, 1.8)) {{ return vec2f(bd * sc, {own}.0); }}\n", b * 0.12);
        }
        let tw = !o.twist.is_static() || o.twist.get(c) != 0.0;
        if tw {
            out.push_str("q = rotY(q, q.y * k.z);\n");
        }
        if o.shape == Solid::Group {
            let _ = write!(out, "var d = 1e5; var m = {own}.0; var lq = q;\n");
            for k in &o.children {
                let j = self.idx(k);
                let km = self.mats.iter().position(|m| **m == k.material).is_some();
                let b = k.blend;
                let take = if id { "m = c.y; lq = l_q;" } else { "" };
                let cut = if id && km { "m = c.y; lq = l_q;" } else { "" };
                let _ = write!(out, "{{ let c = o{j}{x}(q); ");
                let _ = match k.op {
                    SolidOp::Union => write!(out, "if (c.x < d) {{ d = c.x; {take} }}"),
                    SolidOp::Smooth => write!(out, "if (c.x < d) {{ {take} }} d = smin(d, c.x, {b:.4});"),
                    SolidOp::Subtract => write!(out, "if (-c.x > d) {{ d = -c.x; {cut} }}"),
                    SolidOp::SmoothSubtract => write!(out, "if (-c.x > d) {{ {cut} }} d = -smin(-d, c.x, {b:.4});"),
                    SolidOp::Intersect => write!(out, "if (c.x > d) {{ d = c.x; {cut} }}"),
                };
                out.push_str(" }\n");
            }
            if id {
                out.push_str("l_q = lq; l_e *= sc;\n");
            }
        } else {
            let e = match (o.shape, tile) {
                (Solid::Extrude, Some((t, _))) => format!("sExtrude(q, s, r, {t}u)"),
                (Solid::Mesh, Some((t, _))) => format!("(sMesh(q, {t}u) - r)"),
                (Solid::Lathe, Some((t, _))) => format!("(sLathe(q, {t}u) - r)"),
                (k, _) => hw(k).to_string() + if matches!(k, Solid::Box | Solid::Cylinder | Solid::HexPrism) { " - r" } else { "" },
            };
            let _ = write!(out, "var d = {e}; let m = {own}.0;\n");
            if id {
                out.push_str("l_q = q;\n");
            }
        }
        if o.shell > 0.0 {
            out.push_str("d = abs(d) - k.w;\n");
        }
        if !o.displace.is_static() || o.displace.get(c) != 0.0 {
            let _ = write!(out, "if (d < abs(k.y) * 2.5) {{ d = (d + (fbm3(q / {:.4}, 5) - 0.5) * 2.0 * k.y) * 0.6; }}\n", o.displace_scale.max(0.001));
        }
        if let (true, Solid::Mesh, Some((t, _))) = (id, o.shape, tile) {
            let _ = write!(out, "let ve = u.d[{t}u].w * u.d[{}u].y; if (abs(d) < ve) {{ l_e = ve * sc; }}\n", t + 1);
        }
        let _ = write!(out, "return vec2f(d * sc{}, m); }}\n", if tw { " * 0.6" } else { "" });
    }
    fn source(&self, c: &Ctx) -> String {
        let live: Vec<&Object> = self.w.objects.iter().filter(|o| !o.hidden).collect();
        let mut f = String::new();
        for id in [false, true] {
            live.iter().for_each(|o| self.emit(&mut f, o, 0, id, c, true));
        }
        f.push_str("fn map(p: vec3f) -> f32 { var d = 1e5;\n");
        live.iter().for_each(|o| { let _ = write!(f, "d = min(d, o{}(p).x);\n", self.idx(o)); });
        f.push_str("return d; }\nfn mapi(p: vec3f) -> vec2f { var d = vec2f(1e5, 0.0); var q = p; var c = vec2f(0.0); var ne = 0.0;\n");
        live.iter().for_each(|o| { let _ = write!(f, "{{ l_c = vec2f(0.0); l_e = 0.0; let e = o{}i(p); if (e.x < d.x) {{ d = e; q = l_q; c = l_c; ne = l_e; }} }}\n", self.idx(o)); });
        f.push_str("l_q = q; l_c = c; l_e = ne; return d; }\n");
        let m = self.n;
        let l = m + self.mats.len().max(1) * 5;
        include_str!("world.wgsl").replace("/*MAP*/", &f).replace("/*NL*/", &self.w.lights.len().to_string()).replace("/*N*/", &(l + self.w.lights.len() * 3).max(1).to_string()).replace("/*M*/", &m.to_string()).replace("/*L*/", &l.to_string())
    }
    fn uniforms(&self, cx: &Cx, w: u32, h: u32, k: u32, n: u32) -> Vec<[f32; 4]> {
        let wd = self.w;
        let c = &cx.c;
        let v4 = |a: V3, w: f32| [a[0], a[1], a[2], w];
        let cam = &wd.camera;
        let sh = cam.shake.get(c);
        let nz = |s: u64| (noise1(c.seed ^ s, c.t * 1.3) + 0.4 * noise1(c.seed ^ s, c.t * 4.1)) as f32 * sh as f32;
        let mut pos = v3(&cam.pos, c);
        let mut tgt = v3(&cam.target, c);
        (0..3).for_each(|i| { pos[i] += nz(i as u64 + 11) * 0.5; tgt[i] += nz(i as u64 + 31) });
        let fwd = norm(sub(tgt, pos));
        let up0 = if fwd[1].abs() > 0.999 { [0.0, 0.0, 1.0] } else { [0.0, 1.0, 0.0] };
        let (r0, ro) = (norm(cross(fwd, up0)), (cam.roll.get(c) as f32).to_radians());
        let u0 = cross(r0, fwd);
        let (s, q) = ro.sin_cos();
        let right: V3 = std::array::from_fn(|i| r0[i] * q + u0[i] * s);
        let up: V3 = std::array::from_fn(|i| u0[i] * q - r0[i] * s);
        let dist = dot(sub(tgt, pos), sub(tgt, pos)).sqrt();
        let focus = cam.focus.as_ref().map(|f| f.get(c) as f32).unwrap_or(dist).max(0.05);
        let sk = &wd.sky;
        let d = Sky::default();
        // Colours left at their defaults follow the chosen kind of sky.
        let pal: [&str; 4] = match sk.kind { SkyKind::Gradient => ["", "", "", ""], SkyKind::Studio => ["#3a3c42", "#8d9098", "#2a2a2e", ""], SkyKind::Day => ["#2f6fc4", "#bcd7ee", "#7d7768", "#fff4df"], SkyKind::Sunset => ["#33416e", "#f2935a", "#2c2026", "#ffb070"], SkyKind::Night => ["#04071a", "#141d3d", "#05060a", "#a8bfe8"], SkyKind::Space => ["#010104", "#020208", "#010104", "#fff6e8"] };
        let col = |v: &Col, dv: &Col, p: &str| lin(if v == dv && !p.is_empty() { anim::hex(p).unwrap() } else { cx.col(v) });
        let (az, el) = ((sk.sun_azimuth.get(c) as f32).to_radians(), (sk.sun_elevation.get(c) as f32).to_radians());
        let sun_on = !(matches!(sk.kind, SkyKind::Studio) && sk.sun == d.sun);
        let sun = [az.sin() * el.cos(), el.sin(), -az.cos() * el.cos()];
        let g = |v: &Num| v.get(c) as f32;
        let stars = if sk.stars == 0.0 && matches!(sk.kind, SkyKind::Night | SkyKind::Space) { 1.0 } else { sk.stars as f32 };
        let bh = wd.black_hole.as_ref();
        let mut o = vec![
            v4(pos, (g(&cam.fov).clamp(1.0, 170.0).to_radians() / 2.0).tan()), v4(right, g(&cam.aperture).max(0.0)), v4(up, focus), v4(fwd, c.t as f32),
            [w as f32, h as f32, k as f32, n as f32],
            [(c.seed % 65521) as f32 + (c.t * 997.0).round() as f32, g(&wd.exposure), wd.max_distance as f32, g(&wd.fog.density).max(0.0)],
            v4(lin(cx.col(&wd.fog.color)), wd.fog.height.max(0.01) as f32),
            v4(col(&sk.top, &d.top, pal[0]), sk.kind as i32 as f32), v4(col(&sk.horizon, &d.horizon, pal[1]), stars), v4(col(&sk.ground, &d.ground, pal[2]), sk.clouds as f32),
            v4(sun, if sun_on { g(&sk.sun).max(0.0) } else { 0.0 }), v4(col(&sk.sun_color, &d.sun_color, pal[3]), g(&sk.ambient).max(0.0)),
            [sk.nebula as f32, g(&wd.volumetrics).max(0.0), wd.transparent as i32 as f32, wd.bounces.min(6) as f32],
            bh.map(|b| v4(v3(&b.pos, c), g(&b.radius).max(1e-3))).unwrap_or_default(),
            bh.map(|b| [b.disc_inner as f32, b.disc_outer as f32, g(&b.brightness), b.spin as f32]).unwrap_or_default(),
            bh.map(|b| v4(lin(cx.name(&b.color)), (b.tilt as f32).to_radians())).unwrap_or_default(),
        ];
        let base = o.len();
        for (ob, (_, rep, tile)) in self.objs.iter().zip(&self.slot) {
            let (p, m, s) = (v3(&ob.pos, c), euler(v3(&ob.rot, c)), (g(&ob.scale).abs()).max(1e-4));
            // Inverse transform: rotate back, then undo the scale.
            for j in 0..3 {
                let col = [m[0][j] / s, m[1][j] / s, m[2][j] / s];
                o.push(v4(col, -dot(col, p)));
            }
            o.push(v4(v3(&ob.size, c), ob.round as f32));
            o.push([s, g(&ob.displace), g(&ob.twist).to_radians(), ob.shell as f32 / 2.0]);
            if let (Some(_), Some(r)) = (rep, &ob.repeat) {
                o.push([r.every[0].max(0.01) as f32, r.every[1].max(0.01) as f32, r.count[0] as f32, r.count[1] as f32]);
                o.push([r.height[0] as f32, r.height[1] as f32, r.jitter as f32, r.gaps as f32]);
                o.push([r.flow as f32, r.corridor as f32, r.spin as i32 as f32, 0.0]);
            }
            if let (Some((_, t)), Solid::Mesh) = (tile, ob.shape) {
                let m = &self.models[*t].0;
                let (gr, fit) = (m.grid(), m.fit(v3(&ob.size, c)));
                o.push(v4(gr.ext, gr.step));
                o.push([self.models[..*t].iter().map(|m| m.0.grid().dim[2]).sum::<usize>() as f32, fit, 0.0, 0.0]);
            } else if let Some((_, t)) = tile {
                let (cn, he) = tile_box(&self.tiles[*t]);
                o.push([cn[0], cn[1], he[0], he[1]]);
                o.push([*t as f32, self.tiles.len() as f32, TILE as f32, 0.0]);
            }
        }
        debug_assert_eq!(o.len() - base, self.n);
        for name in &self.mats {
            let m = &wd.materials[*name];
            let e = g(&m.emission);
            let ec = lin(m.emission_color.as_ref().map(|c| cx.col(c)).unwrap_or(cx.col(&m.color)));
            o.push(v4(lin(cx.col(&m.color)), (m.roughness as f32).clamp(0.02, 1.0)));
            o.push(v4(lin(cx.col(&m.color2)), m.metal as f32));
            o.push(v4(ec.map(|v| v * e), m.coat as f32));
            o.push([m.glass as f32, m.ior.max(1.0) as f32, m.scale.max(1e-3) as f32, m.bump as f32]);
            o.push([m.pattern as i32 as f32, 0.0, 0.0, 0.0]);
        }
        if self.mats.is_empty() {
            o.extend([[0.6, 0.6, 0.6, 0.6], [0.0; 4], [0.0; 4], [0.0, 1.45, 1.0, 0.0], [0.0; 4]]);
        }
        for l in &wd.lights {
            let (p, t) = (v3(&l.pos, c), v3(&l.target, c));
            let i = g(&l.intensity).max(0.0);
            o.push(v4(p, l.size.max(0.01) as f32));
            o.push(v4(norm(sub(t, p)), match l.kind { LightKind::Spot => (l.angle as f32).to_radians().cos(), _ => if l.shadows { 0.0 } else { -2.0 } }));
            o.push(v4(lin(cx.col(&l.color)).map(|v| v * i), match l.kind { LightKind::Point => 0.0, LightKind::Spot => 1.0, LightKind::Area => 2.0 }));
        }
        o
    }
}

/// The tile of an outline. Copies of one outline share it.
fn share(tiles: &mut Vec<Vec<Poly>>, p: Vec<Poly>) -> usize {
    tiles.iter().position(|x| *x == p).unwrap_or_else(|| { tiles.push(p); tiles.len() - 1 })
}
/// Centre and half-extents of a tile, with a margin around the outline.
fn tile_box(p: &[Poly]) -> (Pt, Pt) {
    let b = p.iter().flat_map(|x| &x.0).fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, q| [b[0].min(q[0]), b[1].min(q[1]), b[2].max(q[0]), b[3].max(q[1])]);
    let m = 0.04 * (b[2] - b[0]).max(b[3] - b[1]);
    ([(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0], [(b[2] - b[0]) / 2.0 + m, (b[3] - b[1]) / 2.0 + m])
}
/// Exact signed distances to an outline, nonzero winding.
fn distances(p: &[Poly]) -> Vec<f32> {
    let (c, h) = tile_box(p);
    let segs: Vec<[f32; 4]> = p.iter().flat_map(|(v, _)| (0..v.len()).map(move |i| { let (a, b) = (v[i], v[(i + 1) % v.len()]); [a[0], a[1], b[0], b[1]] })).collect();
    mesh::spread(TILE, |row| (row * TILE..(row + 1) * TILE).map(|i| {
        let (x, y) = (c[0] - h[0] + 2.0 * h[0] * (i % TILE) as f32 / (TILE - 1) as f32, c[1] + h[1] - 2.0 * h[1] * (i / TILE) as f32 / (TILE - 1) as f32);
        let (mut d, mut w) = (f32::MAX, 0);
        for s in &segs {
            let (ex, ey, px, py) = (s[2] - s[0], s[3] - s[1], x - s[0], y - s[1]);
            let t = ((px * ex + py * ey) / (ex * ex + ey * ey).max(1e-12)).clamp(0.0, 1.0);
            d = d.min((px - ex * t).powi(2) + (py - ey * t).powi(2));
            let k = ex * py - ey * px;
            if s[1] <= y { if s[3] > y && k > 0.0 { w += 1 } } else if s[3] <= y && k < 0.0 { w -= 1 }
        }
        d.sqrt() * if w != 0 { -1.0 } else { 1.0 }
    }).collect())
}
/// Loads a model once per renderer.
fn model(cx: &Cx, src: &str) -> Result<Arc<mesh::Mesh>> {
    let path = cx.r.loaded.file(&cx.r.project, src)?;
    let mut all = cx.r.meshes.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(m) = all.get(&path) {
        return Ok(m.clone());
    }
    let m = Arc::new(mesh::load(&path).with_context(|| format!("model {src}"))?);
    all.insert(path, m.clone());
    Ok(m)
}
/// All models of a world in one 3D texture, stacked along z.
fn volume(g: &Gpu, models: &[(Arc<mesh::Mesh>, bool)]) -> Result<wgpu::TextureView> {
    let dims: Vec<[usize; 3]> = models.iter().map(|m| m.0.grid().dim).collect();
    let max = |i: usize| dims.iter().map(|d| d[i]).max().unwrap_or(1) as u32;
    let size = wgpu::Extent3d { width: max(0), height: max(1), depth_or_array_layers: dims.iter().map(|d| d[2]).sum::<usize>().max(1) as u32 };
    if size.depth_or_array_layers > g.dev.limits().max_texture_dimension_3d {
        bail!("this world has too many different models for the graphics card; use fewer or join some in one file");
    }
    let t = g.dev.create_texture(&wgpu::TextureDescriptor { label: None, size, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D3, format: wgpu::TextureFormat::R16Float, usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST, view_formats: &[], texture_binding_view_dimension: None });
    let mut z = 0;
    for ((m, sheet), d) in models.iter().zip(&dims) {
        let data: Vec<u16> = m.volume(*sheet)?.into_iter().map(half).collect();
        let to = wgpu::TexelCopyTextureInfo { origin: wgpu::Origin3d { x: 0, y: 0, z }, ..t.as_image_copy() };
        g.queue.write_texture(to, bytemuck::cast_slice(&data), wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(d[0] as u32 * 2), rows_per_image: Some(d[1] as u32) }, wgpu::Extent3d { width: d[0] as u32, height: d[1] as u32, depth_or_array_layers: d[2] as u32 });
        z += d[2] as u32;
    }
    Ok(t.create_view(&Default::default()))
}

fn half(v: f32) -> u16 {
    let b = v.to_bits();
    let (s, e, m) = ((b >> 16) & 0x8000, ((b >> 23) & 0xff) as i32 - 112, (b >> 13) & 0x3ff);
    (s | if e <= 0 { 0 } else if e >= 31 { 0x7bff } else { ((e as u32) << 10) | m }) as u16
}

pub fn world(cx: &Cx, l: &Layer, w: &World, pw: u32, ph: u32) -> Result<Pixmap> {
    let gen = Gen::new(cx, w)?;
    if gen.tiles.len() > 16 {
        bail!("a world can hold at most 16 different extruded or turned outlines; copies of one size are free, so vary `scale`");
    }
    // Structure is generated once per layer; motion only changes uniforms.
    let c0 = Ctx { t: l.common.start, ..cx.c };
    let src = cx.r.worlds.lock().unwrap().entry(l as *const Layer as usize).or_insert_with(|| gen.source(&c0)).clone();
    let n = ((w.samples as f32 * cx.q.samples).round() as u32).clamp(1, 512);
    let g = &mut *gpu()?.0.lock().map_err(|_| anyhow!("the GPU was lost in an earlier frame"))?;
    let pipe = g.pipe(&src, ACC, true)?;
    let key = hash(&[gen.keys.as_bytes()]);
    if !g.atlases.contains_key(&key) {
        let rows = gen.tiles.len().max(1);
        let data: Vec<u16> = if gen.tiles.is_empty() { vec![0; TILE * TILE] } else { gen.tiles.iter().flat_map(|t| distances(t)).map(half).collect() };
        let size = wgpu::Extent3d { width: TILE as u32, height: (TILE * rows) as u32, depth_or_array_layers: 1 };
        let t = g.dev.create_texture(&wgpu::TextureDescriptor { label: None, size, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: wgpu::TextureFormat::R16Float, usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST, view_formats: &[], texture_binding_view_dimension: None });
        g.queue.write_texture(t.as_image_copy(), bytemuck::cast_slice(&data), wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(TILE as u32 * 2), rows_per_image: None }, size);
        let vol = volume(g, &gen.models)?;
        g.atlases.insert(key.clone(), (t.create_view(&Default::default()), vol));
    }
    let (view, vol) = g.atlases[&key].clone();
    let smp = g.dev.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
    let (acc, out, rb) = g.targets(pw, ph);
    let layout = pipe.get_bind_group_layout(0);
    let shutter = if cx.q.motion_blur { w.shutter / cx.r.project.output.fps } else { 0.0 };
    for k in 0..n {
        let t = cx.c.t + ((k as f64 * 0.618_034 + 0.5).fract() - 0.5) * shutter;
        let data = gen.uniforms(&Cx { c: cx.c.at(t.max(0.0)), ..*cx }, pw, ph, k, n);
        if data.len() > MAX_VEC4 {
            bail!("the world is too large: {} of {MAX_VEC4} data slots", data.len());
        }
        let buf = g.buffer(bytemuck::cast_slice(&data));
        let bg = g.dev.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: buf.as_entire_binding() }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view) }, wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&smp) }, wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&vol) }] });
        let mut enc = g.dev.create_command_encoder(&Default::default());
        g.draw(&mut enc, &pipe, &bg, &acc, k == 0);
        // One submission per sample keeps each GPU job short enough for driver watchdogs.
        g.queue.submit([enc.finish()]);
        if k % 4 == 3 {
            g.wait()?;
        }
    }
    let post = g.pipe(include_str!("post.wgsl"), OUT, false)?;
    let kb = g.buffer(bytemuck::cast_slice(&[w.exposure.get(&cx.c) as f32, 0.95 / (n as f32).sqrt(), 0.0, 0.0]));
    let bg = g.dev.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &post.get_bind_group_layout(0), entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&acc) }, wgpu::BindGroupEntry { binding: 1, resource: kb.as_entire_binding() }] });
    let mut enc = g.dev.create_command_encoder(&Default::default());
    g.draw(&mut enc, &post, &bg, &out.create_view(&Default::default()), true);
    let mut p = g.read(enc, &out, &rb, pw, ph)?;
    let b = w.bloom.get(&cx.c) as f32;
    if b > 0.0 {
        crate::effects::bloom(&mut p, b, cx.q.scale);
    }
    cx.mark("world", &cx.tf, [0.0, 0.0, cx.c.w as f32, cx.c.h as f32], "", [0.0; 4], 0.0, vec![]);
    Ok(p)
}

const CUSTOM: &str = "struct Uni { size: vec2f, time: f32, dur: f32, p0: f32, p1: f32, p2: f32, p3: f32, c0: vec4f, c1: vec4f, c2: vec4f, c3: vec4f }
@group(0) @binding(0) var<uniform> u: Uni;
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f { return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0); }
@fragment fn fs(@builtin(position) p: vec4f) -> @location(0) vec4f { let c = image(p.xy / u.size, p.xy); let a = clamp(c.a, 0.0, 1.0); return vec4f(clamp(c.rgb, vec3f(0.0), vec3f(1.0)) * a, a) + u.dur * 0.0; }
";
pub fn shader(cx: &Cx, s: &vf_core::Shader, w: u32, h: u32) -> Result<Pixmap> {
    let (w, h) = (w.clamp(1, 8192), h.clamp(1, 8192));
    let mut d = vec![w as f32, h as f32, cx.c.t as f32, cx.c.dur as f32];
    d.extend((0..4).map(|i| s.params.get(i).map(|v| v.get(&cx.c) as f32).unwrap_or(0.0)));
    (0..4).for_each(|i| d.extend(s.colors.get(i).map(|v| cx.col(v)).unwrap_or(cx.name(["bg", "accent", "accent2", "fg"][i]))));
    let g = &mut *gpu()?.0.lock().map_err(|_| anyhow!("the GPU was lost in an earlier frame"))?;
    let p = g.pipe(&format!("{CUSTOM}{}", s.code), OUT, false)?;
    let b = g.buffer(bytemuck::cast_slice(&d));
    let bg = g.dev.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &p.get_bind_group_layout(0), entries: &[wgpu::BindGroupEntry { binding: 0, resource: b.as_entire_binding() }] });
    let (_, out, rb) = g.targets(w, h);
    let mut enc = g.dev.create_command_encoder(&Default::default());
    g.draw(&mut enc, &p, &bg, &out.create_view(&Default::default()), true);
    g.read(enc, &out, &rb, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn copies_of_an_outline_share_a_tile() {
        let tri = |h: f32| vec![(vec![[0.0, h], [1.0, 0.0], [-1.0, 0.0]], true)];
        let mut t = vec![];
        assert_eq!([1.0, 2.0, 1.0, 2.0].map(|h| share(&mut t, tri(h))), [0, 1, 0, 1]);
        assert_eq!(t.len(), 2);
    }
    #[test]
    fn outline_distances_and_half_floats() {
        let sq = vec![(vec![[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]], true)];
        let d = distances(&sq);
        let mid = d[(TILE / 2) * TILE + TILE / 2];
        assert!((mid + 1.0).abs() < 0.01 && d[0] > 0.0);
        assert_eq!((half(1.0), half(-2.0), half(0.0)), (0x3c00, 0xc000, 0));
        let m = euler([90.0, 0.0, 0.0]);
        assert!((m[2][1] - 1.0).abs() < 1e-6);
    }
}
