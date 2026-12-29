//! Tests skills and writes one still of each: `skills <folder> [id …]`
use vf_agent::{crew, Registry};
fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    std::fs::create_dir_all(&a[0])?;
    let r = Registry::builtin();
    r.problems.iter().for_each(|p| println!("PROBLEM {p}"));
    let mut bad = 0;
    for s in r.skills.values().filter(|s| a.len() < 2 || a[1..].contains(&s.id)) {
        let t = std::time::Instant::now();
        match s.test(&vf_media::quiet) {
            Ok(q) => println!("{} {:.0} {:.1}s {}", s.id, q.score, t.elapsed().as_secs_f64(), q.issues.iter().filter(|i| i.severity != vf_core::Severity::Info).map(|i| format!("\n    {} {}: {}", i.code, i.path, i.message)).collect::<String>()),
            Err(e) => { bad += 1; println!("FAIL {}: {e:#}", s.id) }
        }
        let d = vf_media::tools::tempdir(&std::env::temp_dir())?;
        let go = || -> anyhow::Result<()> {
            let l = s.demo(d.0.clone())?;
            let p = vf_media::render::Production::prepare(&l, &vf_media::render::Options::preview(), &vf_media::quiet)?;
            for (i, (_, b)) in crew::stills(&p, None, 1, 640)?.into_iter().enumerate() { std::fs::write(format!("{}/{}{}.png", a[0], s.id, if i > 0 { "b" } else { "" }), b)? }
            Ok(())
        };
        if let Err(e) = go() { println!("    still: {e:#}") }
    }
    println!("{} skills, {bad} failed", r.skills.len());
    Ok(())
}
