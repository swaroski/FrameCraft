//! Developer check: `render <project> <out.mp4> [preview]`.
use std::{path::Path, sync::atomic::AtomicBool};
use vf_media::{ffmpeg::Format, render::*, Event};
fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let log = |e: Event| if !matches!(e, Event::Progress { .. }) { eprintln!("{}", serde_json::to_string(&e).unwrap()) };
    let o = Options { allow_exec: true, ..if a.len() > 3 { Options::preview() } else { Default::default() } };
    let p = Production::prepare(&vf_core::Loaded::open(Path::new(&a[1]))?, &o, &log)?;
    p.notes.iter().for_each(|n| eprintln!("{}", n.message));
    let out = Path::new(&a[2]);
    let r = p.render(out, Format::parse(out.extension().unwrap().to_str().unwrap())?, &[], &log, &AtomicBool::new(false))?;
    println!("{}", serde_json::to_string(&r)?);
    Ok(())
}
