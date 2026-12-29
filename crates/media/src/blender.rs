//! Blender engine: renders a `world` description, a .blend file, or a project script.
use crate::{ffmpeg, stage, tools, Log};
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::{path::Path, process::Command, time::Duration};
use vf_core::{anim::Rgba, Blender, BlenderEngine, Ctx, Loaded, Num, Project, Solid};

pub struct Job<'a> {
    pub b: &'a Blender,
    pub ctx: Ctx<'a>,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub frames: usize,
    pub samples: f32,
    pub allow_exec: bool,
}

pub fn render(l: &Loaded, p: &Project, j: &Job, out: &Path, log: Log) -> Result<()> {
    let exe = tools::need("blender")?;
    stage(log, format!("blender: {} frames", j.frames));
    let mut c = Command::new(exe);
    let samples = ((j.b.samples as f32 * j.samples) as u32).max(4);
    let t = tools::tempdir(out.parent().context("no output folder")?)?;
    // Scripts embedded in .blend files never run.
    c.args(["-b", "--factory-startup", "--disable-autoexec"]);
    if let Some(s) = &j.b.script {
        if !j.allow_exec {
            bail!("this layer runs a Blender Python script, which can do anything your account can. Read {s}, then allow it with --allow-exec");
        }
        if let Some(f) = &j.b.file {
            c.arg(l.file(p, f)?);
        }
        let info = t.0.join("job.json");
        std::fs::write(&info, json!({"out": out, "width": j.width, "height": j.height, "fps": j.fps, "frames": j.frames, "samples": samples, "props": j.b.props, "transparent": j.b.transparent}).to_string())?;
        c.arg("--python-exit-code").arg("3").arg("--python").arg(l.file(p, s)?).arg("--").arg(info);
    } else if let Some(f) = &j.b.file {
        // Without autoexec and without a script, a .blend is only data.
        c.arg(l.file(p, f)?).args(["--python-expr", &format!("import bpy; s=bpy.context.scene; s.render.resolution_x={}; s.render.resolution_y={}; s.render.resolution_percentage=100; s.render.fps={}; s.render.image_settings.file_format='PNG'; s.render.film_transparent={}", j.width, j.height, j.fps.round(), if j.b.transparent { "True" } else { "False" })]);
        c.arg("-o").arg(out.join("f#####")).args(["-s", "0", "-e", &(j.frames - 1).to_string(), "-a"]);
    } else {
        let w = j.b.world.as_ref().context("a blender layer needs `world`, `file` or `script`")?;
        let info = t.0.join("job.json");
        std::fs::write(&info, describe(l, p, w, j, samples, &t.0, out)?.to_string())?;
        let py = t.0.join("world.py");
        std::fs::write(&py, include_str!("blender.py"))?;
        c.arg("--python-exit-code").arg("3").arg("--python").arg(py).arg("--").arg(info);
    }
    let r = tools::run(c, "blender", Duration::from_secs(6 * 3600))?;
    for i in 0..j.frames {
        let (a, b) = (out.join(format!("f{i:05}.png")), out.join(format!("{i:05}.png")));
        if a.is_file() {
            std::fs::rename(a, &b)?;
        }
        if !b.is_file() {
            bail!("blender wrote no frame {i}: {}", tools::tail(&r.stderr, &r.stdout));
        }
    }
    Ok(())
}

fn describe(l: &Loaded, p: &Project, w: &vf_core::World, j: &Job, samples: u32, tmp: &Path, out: &Path) -> Result<Value> {
    let lin = |c: Rgba| -> [f32; 3] { std::array::from_fn(|i| if c[i] <= 0.04045 { c[i] / 12.92 } else { ((c[i] + 0.055) / 1.055).powf(2.4) }) };
    let c0 = j.ctx;
    let col = |c: &vf_core::Col| lin(c.get(&c0, &|s| p.color(s).unwrap_or([1.0, 0.0, 1.0, 1.0])));
    let v = |a: &[Num; 3], c: &Ctx| [a[0].get(c), a[1].get(c), a[2].get(c)];
    if w.objects.iter().any(|o| o.shape == Solid::Group || o.repeat.is_some()) {
        bail!("the Blender adapter renders simple solids; groups and repeats need the built-in `world` layer");
    }
    let mut objects = vec![];
    for (i, o) in w.objects.iter().enumerate() {
        let mut font = None;
        if o.shape == Solid::Extrude {
            if o.text.is_none() {
                bail!("the Blender adapter extrudes text only");
            }
            if let Some(b) = vf_render::text::font_file(p.font(&o.font), 700) {
                let f = tmp.join(format!("font{i}.ttf"));
                std::fs::write(&f, b)?;
                font = Some(f);
            }
        }
        let mut mesh = None;
        if let (Solid::Mesh, Some(src)) = (o.shape, &o.src) {
            let m = vf_render::mesh::load(&l.file(p, src)?).with_context(|| format!("model {src}"))?;
            let k = m.fit(v(&o.size, &c0).map(|s| s as f32));
            let f = tmp.join(format!("mesh{i}.bin"));
            // Blender is Z-up.
            std::fs::write(&f, m.tris.iter().flatten().flat_map(|q| [q[0] * k, -q[2] * k, q[1] * k]).flat_map(f32::to_le_bytes).collect::<Vec<u8>>())?;
            mesh = Some(f);
        }
        objects.push(json!({"mesh": mesh, "shape": o.shape, "size": v(&o.size, &c0), "round": o.round, "material": o.material, "profile": o.profile, "text": o.text, "font": font}));
    }
    let frames: Vec<Value> = (0..j.frames).map(|f| {
        let c = c0.at(c0.t + f as f64 / j.fps);
        let (pos, target) = (v(&w.camera.pos, &c), v(&w.camera.target, &c));
        let dist = (0..3).map(|i| (pos[i] - target[i]).powi(2)).sum::<f64>().sqrt();
        json!({
            "camera": {"pos": pos, "target": target, "fov": w.camera.fov.get(&c), "roll": w.camera.roll.get(&c), "aperture": w.camera.aperture.get(&c), "focus": w.camera.focus.as_ref().map(|f| f.get(&c)).unwrap_or(dist)},
            "objects": w.objects.iter().map(|o| json!({"pos": v(&o.pos, &c), "rot": v(&o.rot, &c), "scale": o.scale.get(&c)})).collect::<Vec<_>>(),
            "lights": w.lights.iter().map(|l| json!({"pos": v(&l.pos, &c), "target": v(&l.target, &c), "intensity": l.intensity.get(&c)})).collect::<Vec<_>>(),
        })
    }).collect();
    let (az, el) = (w.sky.sun_azimuth.get(&c0).to_radians(), w.sky.sun_elevation.get(&c0).to_radians());
    let studio = w.sky.kind == vf_core::SkyKind::Studio;
    Ok(json!({
        "out": out, "width": j.width, "height": j.height, "engine": if j.b.engine == BlenderEngine::Cycles { "cycles" } else { "eevee" }, "samples": samples, "seed": c0.seed % 100_000, "transparent": j.b.transparent, "exposure": w.exposure.get(&c0).max(0.01).log2(),
        "materials": w.materials.iter().map(|(k, m)| json!({"name": k, "color": col(&m.color), "color2": col(&m.color2), "roughness": m.roughness, "metal": m.metal, "coat": m.coat, "glass": m.glass, "ior": m.ior, "pattern": m.pattern, "scale": m.scale, "emission": m.emission.get(&c0), "emissionColor": col(m.emission_color.as_ref().unwrap_or(&m.color))})).collect::<Vec<_>>(),
        "objects": objects, "frames": frames,
        "lights": w.lights.iter().map(|l| json!({"kind": l.kind, "color": col(&l.color), "size": l.size, "angle": l.angle})).collect::<Vec<_>>(),
        "sky": {"top": col(&w.sky.top), "horizon": col(&w.sky.horizon), "ground": col(&w.sky.ground), "ambient": w.sky.ambient.get(&c0), "sun": if studio { 0.0 } else { w.sky.sun.get(&c0) }, "sunColor": col(&w.sky.sun_color), "dir": [az.sin() * el.cos(), el.sin(), -az.cos() * el.cos()]},
    }))
}

/// Runs a program that writes frames, such as Manim.
pub fn command(l: &Loaded, k: &vf_core::Command, w: u32, h: u32, fps: f64, frames: usize, out: &Path, allow: bool, log: Log) -> Result<()> {
    let line = k.run.join(" ");
    if k.run.is_empty() {
        bail!("a command layer needs `run`");
    }
    if !allow {
        bail!("this layer runs a program: {line}\nCheck it, then allow it with --allow-exec");
    }
    stage(log, format!("running {line}"));
    let t = tools::tempdir(out.parent().context("no output folder")?)?;
    let fill = |s: &str| [("{out}", t.0.display().to_string()), ("{width}", w.to_string()), ("{height}", h.to_string()), ("{fps}", fps.to_string()), ("{frames}", frames.to_string()), ("{duration}", (frames as f64 / fps).to_string())].iter().fold(s.to_string(), |s, (a, b)| s.replace(a, b));
    let mut c = Command::new(fill(&k.run[0]));
    c.current_dir(&l.dir).args(k.run[1..].iter().map(|a| fill(a)));
    tools::run(c, &k.run[0], Duration::from_secs(3600))?;
    let f = t.0.join(k.output.replace("{out}/", ""));
    let mut c = ffmpeg::cmd()?;
    c.args(ffmpeg::LOCAL);
    if k.output.contains('%') {
        c.args(["-framerate", &fps.to_string()]);
    } else if !f.is_file() {
        bail!("{} finished but did not write {}", k.run[0], k.output);
    }
    c.arg("-i").arg(&f).args(["-vf", &format!("fps={fps}"), "-frames:v", &frames.to_string(), "-start_number", "0"]).arg(out.join("%05d.png"));
    ffmpeg::run(c, "reading the program's frames").map(|_| ())
}
