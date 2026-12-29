//! Renders stills without audio or external engines: still <project> <out-dir> [scale] [scene@time ...]
use std::{path::Path, sync::Arc};
use vf_render::{NoEnv, Quality, Renderer};
fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let l = vf_core::Loaded::open(Path::new(&a[1]))?;
    l.check().iter().for_each(|i| eprintln!("{:?} {} {}: {}", i.severity, i.code, i.path, i.message));
    let p = Arc::new(l.project()?);
    let r = Renderer::new(l, p.clone(), Box::new(NoEnv));
    std::fs::create_dir_all(&a[2])?;
    let scale: f32 = a.get(3).map(|s| s.parse().unwrap()).unwrap_or(0.5);
    let want: Vec<(String, f64)> = if a.len() > 4 { a[4..].iter().map(|s| { let (i, t) = s.split_once('@').unwrap(); (i.into(), t.parse().unwrap()) }).collect() } else { p.scenes.iter().map(|s| (s.id.clone(), s.duration.unwrap_or(4.0) * 0.6)).collect() };
    use rayon::prelude::*;
    want.par_iter().try_for_each(|(id, t)| {
        let (_, s) = p.scene(id).unwrap();
        let st = std::time::Instant::now();
        let f = r.frame(s, *t, s.duration.unwrap_or(4.0), *t, Quality { scale, ..Default::default() })?;
        println!("{id}@{t}: {:.0} ms", st.elapsed().as_secs_f64() * 1e3);
        f.save_png(format!("{}/{id}@{t}.png", a[2]))?;
        anyhow::Ok(())
    })
}
