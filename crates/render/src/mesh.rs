//! Model files for 3D worlds: reads GLB, OBJ and STL, and turns them into distance volumes.
use anyhow::{bail, ensure, Context, Result};
use serde_json::Value;
use std::path::Path;

type V3 = [f32; 3];
type Tri = [V3; 3];
type M4 = [[f32; 4]; 3];

/// Voxels along the longest side of a model.
const RES: usize = 160;
const MAX_BYTES: u64 = 256 << 20;
const MAX_TRIS: usize = 4_000_000;

/// Triangles centred on the origin and scaled so the longest half-extent is 1.
pub struct Mesh {
    pub tris: Vec<Tri>,
    pub half: V3,
    pub key: String,
}
pub struct Grid {
    pub dim: [usize; 3],
    /// Half-extents of the box spanned by the voxel centres.
    pub ext: V3,
    pub step: f32,
}

fn sub(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Runs `f` for 0..n on plain threads and joins the results in order. Safe while a lock is
/// held, unlike rayon, whose waiting threads may pick up a job that wants the same lock.
pub fn spread<T: Send>(n: usize, f: impl Fn(usize) -> Vec<T> + Sync) -> Vec<T> {
    let k = std::thread::available_parallelism().map_or(4, |k| k.get());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut parts: Vec<(usize, Vec<T>)> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..k).map(|_| s.spawn(|| {
            let mut out = vec![];
            loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if i >= n { return out }
                out.push((i, f(i)));
            }
        })).collect();
        hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    parts.sort_by_key(|p| p.0);
    parts.into_iter().flat_map(|p| p.1).collect()
}

pub fn load(path: &Path) -> Result<Mesh> {
    ensure!(std::fs::metadata(path)?.len() <= MAX_BYTES, "the model is larger than {} MB", MAX_BYTES >> 20);
    parse(&path.extension().unwrap_or_default().to_string_lossy().to_lowercase(), &std::fs::read(path)?)
}
pub fn parse(ext: &str, b: &[u8]) -> Result<Mesh> {
    let mut t = match ext {
        "glb" => glb(b)?,
        "obj" => obj(b)?,
        "stl" => stl(b)?,
        "gltf" => bail!("export the model as .glb, which keeps everything in one file"),
        _ => bail!("models must be .glb, .obj or .stl"),
    };
    ensure!(!t.is_empty(), "the model has no triangles");
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for p in t.iter().flatten() {
        ensure!(p.iter().all(|v| v.is_finite() && v.abs() < 1e15), "the model has a broken vertex");
        (0..3).for_each(|i| { lo[i] = lo[i].min(p[i]); hi[i] = hi[i].max(p[i]) });
    }
    let half: V3 = std::array::from_fn(|i| (hi[i] - lo[i]) / 2.0);
    let m = half.into_iter().fold(0.0, f32::max);
    ensure!(m > 0.0, "the model has no size");
    t.iter_mut().flatten().for_each(|p| *p = std::array::from_fn(|i| (p[i] - (lo[i] + hi[i]) / 2.0) / m));
    Ok(Mesh { tris: t, half: half.map(|v| v / m), key: vf_core::hash(&[ext.as_bytes(), b]) })
}

fn push(out: &mut Vec<Tri>, t: Tri) -> Result<()> {
    ensure!(out.len() < MAX_TRIS, "the model has more than {MAX_TRIS} triangles; simplify it first");
    out.push(t);
    Ok(())
}
fn f32s(b: &[u8], at: usize) -> Option<V3> {
    let b = b.get(at..at.checked_add(12)?)?;
    Some(std::array::from_fn(|i| f32::from_le_bytes(b[i * 4..i * 4 + 4].try_into().unwrap())))
}
fn u32le(b: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().unwrap()) as usize)
}

fn stl(b: &[u8]) -> Result<Vec<Tri>> {
    let mut out = vec![];
    // Some binary files also begin with "solid", so the length decides.
    if u32le(b, 80).and_then(|n| n.checked_mul(50)?.checked_add(84)).is_some_and(|n| n == b.len()) {
        for f in b[84..].chunks_exact(50) {
            push(&mut out, std::array::from_fn(|i| f32s(f, 12 + i * 12).unwrap()))?;
        }
        return Ok(out);
    }
    let s = std::str::from_utf8(b).ok().filter(|s| s.trim_start().starts_with("solid")).context("this is not a complete STL file")?;
    let mut v = vec![];
    for l in s.lines().filter_map(|l| l.trim().strip_prefix("vertex")) {
        v.push(vec3(l).context("an STL vertex is not three numbers")?);
    }
    v.chunks_exact(3).try_for_each(|t| push(&mut out, [t[0], t[1], t[2]]))?;
    Ok(out)
}
fn vec3(s: &str) -> Option<V3> {
    let mut i = s.split_whitespace().map(|x| x.parse().ok());
    Some([i.next()??, i.next()??, i.next()??])
}

fn obj(b: &[u8]) -> Result<Vec<Tri>> {
    let s = String::from_utf8_lossy(b);
    let (mut v, mut out) = (vec![], vec![]);
    for (n, l) in s.lines().enumerate() {
        let l = l.trim();
        if let Some(r) = l.strip_prefix("v ") {
            v.push(vec3(r).with_context(|| format!("line {}: a vertex needs three numbers", n + 1))?);
        } else if let Some(r) = l.strip_prefix("f ") {
            let f = r.split_whitespace().map(|w| {
                let i: i64 = w.split('/').next()?.parse().ok()?;
                // Negative numbers count back from the newest vertex.
                v.get(usize::try_from(if i < 0 { v.len() as i64 + i } else { i - 1 }).ok()?).copied()
            }).collect::<Option<Vec<V3>>>().with_context(|| format!("line {}: a face uses a vertex that does not exist", n + 1))?;
            for i in 2..f.len() { push(&mut out, [f[0], f[i - 1], f[i]])?; }
        }
    }
    Ok(out)
}

fn mul(a: &M4, b: &M4) -> M4 {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum::<f32>() + if j == 3 { a[i][3] } else { 0.0 }))
}
fn node_matrix(n: &Value) -> M4 {
    let list = |k: &str, d: &[f32]| -> Vec<f32> {
        n[k].as_array().filter(|a| a.len() == d.len()).map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0) as f32).collect()).unwrap_or(d.to_vec())
    };
    if n["matrix"].is_array() {
        let m = list("matrix", &[1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.]);
        return std::array::from_fn(|i| std::array::from_fn(|j| m[j * 4 + i]));
    }
    let (t, q, s) = (list("translation", &[0.; 3]), list("rotation", &[0., 0., 0., 1.]), list("scale", &[1.; 3]));
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    let r = [[1. - 2. * (y * y + z * z), 2. * (x * y - z * w), 2. * (x * z + y * w)], [2. * (x * y + z * w), 1. - 2. * (x * x + z * z), 2. * (y * z - x * w)], [2. * (x * z - y * w), 2. * (y * z + x * w), 1. - 2. * (x * x + y * y)]];
    std::array::from_fn(|i| std::array::from_fn(|j| if j == 3 { t[i] } else { r[i][j] * s[j] }))
}

struct Glb<'a> {
    j: Value,
    bin: &'a [u8],
}
impl Glb<'_> {
    /// Start, spacing, count and component type of an accessor.
    fn accessor(&self, i: &Value, kind: &str, width: impl Fn(u64) -> Option<usize>) -> Result<(usize, usize, usize, u64)> {
        let get = |v: &Value, k: &str| v[k].as_u64().unwrap_or(0) as usize;
        let a = i.as_u64().map(|i| &self.j["accessors"][i as usize]).filter(|a| a.is_object()).context("the model refers to data it does not have")?;
        ensure!(a["sparse"].is_null(), "sparse glTF data is not supported");
        let c = a["componentType"].as_u64().unwrap_or(0);
        let w = width(c).filter(|_| a["type"] == kind).context("the model stores its vertices in a compact form that is not supported; export it without quantization")?;
        let view = a["bufferView"].as_u64().map(|v| &self.j["bufferViews"][v as usize]).filter(|v| v.is_object()).context("the model's data is missing or compressed; export it without compression")?;
        ensure!(get(view, "buffer") == 0 && self.j["buffers"][0]["uri"].is_null(), "the model keeps its data in another file; export it as one .glb");
        let (at, n) = (get(view, "byteOffset").saturating_add(get(a, "byteOffset")), get(a, "count"));
        let stride = match get(view, "byteStride") { 0 => w, s => s };
        let end = n.saturating_sub(1).checked_mul(stride).and_then(|x| x.checked_add(at)?.checked_add(w));
        ensure!(n == 0 || end.is_some_and(|e| e <= self.bin.len()), "the model file is cut short");
        Ok((at, stride, n, c))
    }
    fn mesh(&self, m: &Value, tf: &M4, out: &mut Vec<Tri>) -> Result<()> {
        // A mirrored part would otherwise be inside out.
        let flip = dot([tf[0][0], tf[1][0], tf[2][0]], {
            let (b, c) = ([tf[0][1], tf[1][1], tf[2][1]], [tf[0][2], tf[1][2], tf[2][2]]);
            [b[1] * c[2] - b[2] * c[1], b[2] * c[0] - b[0] * c[2], b[0] * c[1] - b[1] * c[0]]
        }) < 0.0;
        for p in m["primitives"].as_array().into_iter().flatten() {
            match p["mode"].as_u64().unwrap_or(4) {
                4 => {}
                0..=3 => continue,
                _ => bail!("triangle strips are not supported; export plain triangles"),
            }
            let (at, st, n, _) = self.accessor(&p["attributes"]["POSITION"], "VEC3", |c| (c == 5126).then_some(12))?;
            let pt = |i: usize| -> Result<V3> {
                ensure!(i < n, "a triangle uses a vertex that does not exist");
                let v = f32s(self.bin, at + i * st).context("the model file is cut short")?;
                Ok(std::array::from_fn(|r| dot([tf[r][0], tf[r][1], tf[r][2]], v) + tf[r][3]))
            };
            let mut tri = |a: usize, b: usize, c: usize| push(out, if flip { [pt(a)?, pt(c)?, pt(b)?] } else { [pt(a)?, pt(b)?, pt(c)?] });
            if p["indices"].is_null() {
                (0..n / 3).try_for_each(|i| tri(i * 3, i * 3 + 1, i * 3 + 2))?;
            } else {
                let (at, st, n, c) = self.accessor(&p["indices"], "SCALAR", |c| match c { 5121 => Some(1), 5123 => Some(2), 5125 => Some(4), _ => None })?;
                let ix = |i: usize| { let o = at + i * st; match c { 5121 => self.bin[o] as usize, 5123 => u16::from_le_bytes([self.bin[o], self.bin[o + 1]]) as usize, _ => u32le(self.bin, o).unwrap() } };
                (0..n / 3).try_for_each(|i| tri(ix(i * 3), ix(i * 3 + 1), ix(i * 3 + 2)))?;
            }
        }
        Ok(())
    }
}
fn glb(b: &[u8]) -> Result<Vec<Tri>> {
    ensure!(b.starts_with(b"glTF") && u32le(b, 4) == Some(2), "this is not a glTF 2 binary file");
    let (mut at, mut json, mut bin) = (12, None, &b[..0]);
    while let (Some(n), Some(kind)) = (u32le(b, at), b.get(at + 4..at + 8)) {
        let d = (at + 8).checked_add(n).and_then(|e| b.get(at + 8..e)).context("the model file is cut short")?;
        match kind { b"JSON" => json = Some(d), b"BIN\0" => bin = d, _ => {} }
        at += 8 + n;
    }
    let g = Glb { j: serde_json::from_slice(json.context("the model file is cut short")?).context("the model's description is damaged")?, bin };
    if let Some(e) = g.j["extensionsRequired"].as_array().into_iter().flatten().filter_map(|e| e.as_str()).find(|e| ["KHR_draco_mesh_compression", "EXT_meshopt_compression", "KHR_mesh_quantization"].contains(e)) {
        bail!("the model needs {e}; export it without compression");
    }
    let ids = |v: &Value| -> Vec<usize> { v.as_array().into_iter().flatten().filter_map(|x| x.as_u64().map(|x| x as usize)).collect() };
    let one: M4 = std::array::from_fn(|i| std::array::from_fn(|j| (i == j) as u8 as f32));
    let mut todo: Vec<(usize, M4)> = ids(&g.j["scenes"][g.j["scene"].as_u64().unwrap_or(0) as usize]["nodes"]).into_iter().map(|i| (i, one)).collect();
    let (mut out, mut seen) = (vec![], 0);
    let total = g.j["nodes"].as_array().map_or(0, |n| n.len());
    while let Some((i, up)) = todo.pop() {
        // Each node has one parent, so visiting more than there are means a loop.
        seen += 1;
        ensure!(seen <= total, "the model's parts contain each other");
        let n = &g.j["nodes"][i];
        let tf = mul(&up, &node_matrix(n));
        if let Some(m) = n["mesh"].as_u64() {
            // A skinned mesh is placed by its bones, not by its node; this is its rest pose.
            g.mesh(&g.j["meshes"][m as usize], if n["skin"].is_null() { &tf } else { &one }, &mut out)?;
        }
        todo.extend(ids(&n["children"]).into_iter().map(|c| (c, tf)));
    }
    Ok(out)
}

/// Box tree for nearest-triangle searches. A leaf has `count` triangles from `at`;
/// otherwise the children are the next node and the node `at`.
struct Node {
    lo: V3,
    hi: V3,
    at: usize,
    count: usize,
}
fn tree(t: &mut [Tri], base: usize, out: &mut Vec<Node>) {
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    t.iter().flatten().for_each(|p| (0..3).for_each(|i| { lo[i] = lo[i].min(p[i]); hi[i] = hi[i].max(p[i]) }));
    let me = out.len();
    out.push(Node { lo, hi, at: base, count: t.len() });
    if t.len() > 4 {
        let s = sub(hi, lo);
        let ax = (0..3).max_by(|a, b| s[*a].total_cmp(&s[*b])).unwrap();
        let m = t.len() / 2;
        let c = |t: &Tri| t[0][ax] + t[1][ax] + t[2][ax];
        t.select_nth_unstable_by(m, |a, b| c(a).total_cmp(&c(b)));
        let (l, r) = t.split_at_mut(m);
        tree(l, base, out);
        let at = out.len();
        tree(r, base + m, out);
        (out[me].at, out[me].count) = (at, 0);
    }
}
/// Squared distance from a point to a triangle.
fn tri_dist(p: V3, [a, b, c]: &Tri) -> f32 {
    let edge = |a: &V3, b: &V3| {
        let (e, q) = (sub(*b, *a), sub(p, *a));
        let k = (dot(q, e) / dot(e, e).max(1e-20)).clamp(0.0, 1.0);
        let d = sub(q, e.map(|v| v * k));
        dot(d, d)
    };
    let (u, v, w) = (sub(*b, *a), sub(*c, *a), sub(p, *a));
    let (uu, uv, vv, wu, wv) = (dot(u, u), dot(u, v), dot(v, v), dot(w, u), dot(w, v));
    let det = uu * vv - uv * uv;
    if det > 1e-20 {
        let (s, t) = ((vv * wu - uv * wv) / det, (uu * wv - uv * wu) / det);
        if s >= 0.0 && t >= 0.0 && s + t <= 1.0 {
            let d: V3 = std::array::from_fn(|i| w[i] - u[i] * s - v[i] * t);
            return dot(d, d);
        }
    }
    edge(a, b).min(edge(b, c)).min(edge(c, a))
}
fn nearest(p: V3, nodes: &[Node], t: &[Tri], mut best: f32) -> f32 {
    let far = |n: &Node| (0..3).map(|i| (n.lo[i] - p[i]).max(p[i] - n.hi[i]).max(0.0).powi(2)).sum::<f32>();
    let mut st = vec![(0usize, far(&nodes[0]))];
    while let Some((i, d)) = st.pop() {
        if d >= best { continue }
        let n = &nodes[i];
        if n.count > 0 {
            t[n.at..n.at + n.count].iter().for_each(|t| best = best.min(tri_dist(p, t)));
        } else {
            let (a, b) = ((i + 1, far(&nodes[i + 1])), (n.at, far(&nodes[n.at])));
            if a.1 < b.1 { st.extend([b, a]) } else { st.extend([a, b]) }
        }
    }
    best
}

impl Mesh {
    /// Scale that makes the model fit inside these half-extents.
    pub fn fit(&self, size: V3) -> f32 {
        (0..3).filter(|i| self.half[*i] > 1e-6).map(|i| size[i].abs() / self.half[i]).fold(f32::MAX, f32::min).max(1e-4)
    }
    pub fn grid(&self) -> Grid {
        let step = 2.0 / (RES - 5) as f32;
        let dim = self.half.map(|h| (2.0 * h / step).ceil() as usize + 5);
        Grid { dim, ext: dim.map(|n| (n - 1) as f32 / 2.0 * step), step }
    }
    /// Signed distances at the voxel centres, x fastest. A `sheet` has no inside, for open surfaces.
    pub fn volume(&self, sheet: bool) -> Result<Vec<f32>> {
        let g = self.grid();
        let [nx, ny, nz] = g.dim;
        let mut t = self.tris.clone();
        let mut nodes = vec![];
        tree(&mut t, 0, &mut nodes);
        let mut d = spread(nz, |z| {
            let mut out = Vec::with_capacity(nx * ny);
            for y in 0..ny {
                // The distance changes by at most one step between neighbours, which prunes the search.
                let mut near = 10.0f32;
                for x in 0..nx {
                    let p = [x as f32 * g.step - g.ext[0], y as f32 * g.step - g.ext[1], z as f32 * g.step - g.ext[2]];
                    near = nearest(p, &nodes, &t, ((near + g.step) * 1.001).powi(2)).sqrt();
                    out.push(near);
                }
            }
            out
        });
        if !sheet {
            let votes = spread(3, |ax| vec![self.inside(ax, &g)]);
            for (i, v) in d.iter_mut().enumerate() {
                if votes.iter().map(|a| a[i] as i32).sum::<i32>() > 0 { *v = -*v }
            }
            ensure!(self.lost(&d, &g) < 0.1, "much of the model is an open or very thin surface, so it has no inside; give the object a `shell` thickness to draw it");
        }
        Ok(d)
    }
    /// Share of the surface with no inside next to it. That part would vanish or come out wrong.
    fn lost(&self, d: &[f32], g: &Grid) -> f32 {
        let (mut all, mut bad) = (0.0, 0.0);
        for t in &self.tris {
            let (u, v) = (sub(t[1], t[0]), sub(t[2], t[0]));
            let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
            let area = dot(n, n).sqrt();
            if area <= 0.0 { continue }
            let solid = [-1.5, -0.75, 0.75, 1.5].iter().any(|k| {
                let i: [usize; 3] = std::array::from_fn(|a| (((t[0][a] + t[1][a] + t[2][a]) / 3.0 + n[a] / area * k * g.step + g.ext[a]) / g.step).round().clamp(0.0, (g.dim[a] - 1) as f32) as usize);
                d[i[0] + g.dim[0] * (i[1] + g.dim[1] * i[2])] < 0.0
            });
            all += area;
            if !solid { bad += area }
        }
        if all > 0.0 { bad / all } else { 1.0 }
    }
    /// Looks along one axis: 1 inside, -1 outside, 0 where a hole makes the count of crossings useless.
    fn inside(&self, ax: usize, g: &Grid) -> Vec<i8> {
        let (b, c) = ((ax + 1) % 3, (ax + 2) % 3);
        // Shifted off the voxel centres so columns rarely meet an edge exactly.
        let (jb, jc) = (0.137 * g.step as f64, 0.219 * g.step as f64);
        let at = |i: usize, k: usize, j: f64| i as f64 * g.step as f64 - g.ext[k] as f64 + j;
        let mut hits: Vec<(u32, f32, i32)> = vec![];
        for t in &self.tris {
            let q = t.map(|p| [p[b] as f64, p[c] as f64]);
            let area = (q[1][0] - q[0][0]) * (q[2][1] - q[0][1]) - (q[1][1] - q[0][1]) * (q[2][0] - q[0][0]);
            if area == 0.0 { continue }
            let range = |k: usize, e: usize, j: f64| {
                let (lo, hi) = q.iter().fold((f64::MAX, f64::MIN), |r, p| (r.0.min(p[k]), r.1.max(p[k])));
                let f = |v: f64| (v - j + g.ext[e] as f64) / g.step as f64;
                (f(lo).ceil().max(0.0) as usize)..((f(hi).floor() + 1.0).clamp(0.0, g.dim[e] as f64) as usize)
            };
            for v in range(1, c, jc) {
                for u in range(0, b, jb) {
                    let p = [at(u, b, jb), at(v, c, jc)];
                    // Both triangles at an edge compare it in the same direction, so exactly one is hit.
                    let side = |a: [f64; 2], b: [f64; 2]| {
                        let f = |a: [f64; 2], b: [f64; 2]| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]) >= 0.0;
                        if a < b { f(a, b) } else { !f(b, a) }
                    };
                    let s = side(q[0], q[1]);
                    if s != side(q[1], q[2]) || s != side(q[2], q[0]) { continue }
                    let w = |i: usize, k: usize| ((q[k][0] - q[i][0]) * (p[1] - q[i][1]) - (q[k][1] - q[i][1]) * (p[0] - q[i][0])) / area;
                    let h = w(1, 2) * t[0][ax] as f64 + w(2, 0) * t[1][ax] as f64 + w(0, 1) * t[2][ax] as f64;
                    hits.push(((v * g.dim[b] + u) as u32, h as f32, if area > 0.0 { -1 } else { 1 }));
                }
            }
        }
        hits.sort_unstable_by(|x, y| x.0.cmp(&y.0).then(x.1.total_cmp(&y.1)));
        let mul = [1, g.dim[0], g.dim[0] * g.dim[1]];
        let mut out = vec![-1i8; g.dim.iter().product()];
        for col in hits.chunk_by(|x, y| x.0 == y.0) {
            let (u, v) = (col[0].0 as usize % g.dim[b], col[0].0 as usize / g.dim[b]);
            let open = col.iter().map(|h| h.2).sum::<i32>() != 0;
            let (mut k, mut wind) = (0, 0);
            for i in 0..g.dim[ax] {
                let z = at(i, ax, 0.0) as f32;
                while k < col.len() && col[k].1 <= z { wind += col[k].2; k += 1 }
                out[u * mul[b] + v * mul[c] + i * mul[ax]] = if open { 0 } else if wind != 0 { 1 } else { -1 };
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const CUBE: &str = "v -2 0 0\nv 2 0 0\nv 2 2 0\nv -2 2 0\nv -2 0 2\nv 2 0 2\nv 2 2 2\nv -2 2 2\nf 1 4 3 2\nf 5 6 7 8\nf 1/1 2/2/2 6//3 5\nf 3 4 8 7\nf -8 -4 -1 -5\nf 2 3 7 6\n";
    fn at(m: &Mesh, d: &[f32], p: V3) -> f32 {
        let g = m.grid();
        let i: [usize; 3] = std::array::from_fn(|k| ((p[k] + g.ext[k]) / g.step).round() as usize);
        d[i[0] + g.dim[0] * (i[1] + g.dim[1] * i[2])]
    }
    /// The box as a GLB, moved and mirrored by its node.
    fn cube_glb(m: &Mesh, node: Value) -> Vec<u8> {
        let mut bin: Vec<u8> = m.tris.iter().flatten().flatten().flat_map(|v| v.to_le_bytes()).collect();
        let n = m.tris.len() * 3;
        (0..n as u16).for_each(|i| bin.extend(i.to_le_bytes()));
        let mut j = serde_json::json!({"scenes": [{"nodes": [0]}], "nodes": [node], "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1}]}], "buffers": [{"byteLength": bin.len()}],
            "accessors": [{"bufferView": 0, "componentType": 5126, "type": "VEC3", "count": n}, {"bufferView": 1, "componentType": 5123, "type": "SCALAR", "count": n}], "bufferViews": [{"buffer": 0}, {"buffer": 0, "byteOffset": n * 12}]}).to_string().into_bytes();
        while j.len() % 4 > 0 { j.push(b' ') }
        let mut b = b"glTF\x02\0\0\0\0\0\0\0".to_vec();
        for (k, d) in [(b"JSON", &j), (b"BIN\0", &bin)] { b.extend((d.len() as u32).to_le_bytes()); b.extend(k); b.extend(d); }
        b
    }
    #[test]
    fn models_become_distances() {
        let m = parse("obj", CUBE.as_bytes()).unwrap();
        assert_eq!((m.tris.len(), m.half), (12, [1.0, 0.5, 0.5]));
        let check = |m: &Mesh| {
            let d = m.volume(false).unwrap();
            assert!((at(m, &d, [0.0; 3]) + 0.5).abs() < 0.02, "{}", at(m, &d, [0.0; 3]));
            assert!(at(m, &d, [0.9, 0.0, 0.0]) < -0.08 && d[0] > 0.0);
            assert!(at(m, &m.volume(true).unwrap(), [0.0; 3]) > 0.4);
        };
        check(&m);
        let mut s = vec![0u8; 80];
        s.extend((m.tris.len() as u32).to_le_bytes());
        m.tris.iter().for_each(|t| { s.extend([0; 12]); t.iter().flatten().for_each(|v| s.extend(v.to_le_bytes())); s.extend([0; 2]) });
        check(&parse("stl", &s).unwrap());
        check(&parse("glb", &cube_glb(&m, serde_json::json!({"mesh": 0, "scale": [-3, 3, 3], "translation": [5, 0, 0]}))).unwrap());
    }
    #[test]
    fn a_hole_is_closed_and_an_open_sheet_is_refused() {
        // Without one of its end faces, the other two directions still find the inside.
        let m = parse("obj", CUBE.replace("f 2 3 7 6\n", "").as_bytes()).unwrap();
        assert!(at(&m, &m.volume(false).unwrap(), [0.0; 3]) < -0.4);
        let flat = parse("obj", b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3").unwrap();
        assert!(flat.volume(false).unwrap_err().to_string().contains("shell") && flat.volume(true).is_ok());
        // A wavy sheet looks closed from some directions.
        let p = |i: usize| i as f32 / 12.0 - 1.0;
        let mut wavy: String = (0..625).map(|k| { let (x, z) = (p(k / 25), p(k % 25)); format!("v {x} {} {z}\n", 0.25 * (3.0 * x).sin() * (2.0 * z).cos()) }).collect();
        (0..576).for_each(|k| { let a = k / 24 * 25 + k % 24 + 1; wavy += &format!("f {a} {} {} {}\n", a + 1, a + 26, a + 25) });
        assert!(parse("obj", wavy.as_bytes()).unwrap().volume(false).is_err());
    }
    #[test]
    fn damaged_files_are_refused() {
        let m = parse("obj", CUBE.as_bytes()).unwrap();
        let g = cube_glb(&m, serde_json::json!({"mesh": 0}));
        // Cutting a file anywhere must give an error, never a crash.
        (0..g.len()).step_by(7).for_each(|n| assert!(parse("glb", &g[..n]).is_err(), "{n}"));
        assert!(parse("glb", &cube_glb(&m, serde_json::json!({"mesh": 0, "children": [0]}))).is_err());
        for (e, b) in [("obj", "v 0 0 0\nf 1 2 3"), ("obj", "v 0 0 nan\nv 1 0 0\nv 0 1 0\nf 1 2 3"), ("obj", ""), ("stl", "hello"), ("gltf", "{}"), ("fbx", "")] {
            assert!(parse(e, b.as_bytes()).is_err(), "{e} {b}");
        }
    }
}
