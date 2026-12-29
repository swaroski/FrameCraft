//! Finds, installs and runs external programs.
use anyhow::{bail, Context, Result};
use sha2::Digest;
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::{Duration, Instant},
};

/// Folder for downloaded tools and models. Override with FRAMECRAFT_HOME.
pub fn home() -> PathBuf {
    if let Some(h) = std::env::var_os("FRAMECRAFT_HOME") {
        return h.into();
    }
    let var = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let base = if cfg!(windows) { var("LOCALAPPDATA") } else if cfg!(target_os = "macos") { var("HOME").map(|h| h.join("Library/Caches")) } else { var("XDG_CACHE_HOME").or(var("HOME").map(|h| h.join(".cache"))) };
    base.unwrap_or_else(std::env::temp_dir).join("framecraft")
}

pub fn on_path(name: &str) -> Option<PathBuf> {
    let exe = if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(&exe)).find(|p| p.is_file())
}

/// Looks for a tool in its environment variable, the tool folder, then PATH.
pub fn find(name: &str) -> Option<PathBuf> {
    let env = format!("FRAMECRAFT_{}", name.to_uppercase().replace('-', "_"));
    if let Some(p) = std::env::var_os(env).map(PathBuf::from).filter(|p| p.exists()) {
        return Some(p);
    }
    let h = home();
    let exe = |s: &str| if cfg!(windows) { format!("{s}.exe") } else { s.to_string() };
    let own = match name {
        "ffmpeg" | "ffprobe" => h.join("ffmpeg").join(exe(name)),
        "blender" => h.join("blender").join(exe("blender")),
        "sherpa" => h.join("tts/sherpa/bin").join(exe("sherpa-onnx-offline-tts")),
        "kokoro" => return Some(h.join("tts/kokoro")).filter(|p| p.join("model.onnx").is_file()),
        "chrome" => return chrome(),
        _ => h.join(name),
    };
    if own.is_file() {
        return Some(own);
    }
    if name == "blender" && cfg!(target_os = "macos") {
        let p = PathBuf::from("/Applications/Blender.app/Contents/MacOS/Blender");
        if p.is_file() {
            return Some(p);
        }
    }
    on_path(if name == "sherpa" { "sherpa-onnx-offline-tts" } else { name })
}
pub fn need(name: &str) -> Result<PathBuf> {
    find(name).with_context(|| format!("{name} is not installed. {}", how(name)))
}
fn how(name: &str) -> String {
    let auto = format!("Run `video install {}`", match name { "sherpa" | "kokoro" => "speech", "ffprobe" => "ffmpeg", n => n });
    match name {
        "chrome" => "Install Google Chrome or Chromium, or run `npx playwright install chromium`".into(),
        "node" | "npm" => "Install Node.js 20 or newer".into(),
        _ if cfg!(all(target_os = "linux", target_arch = "x86_64")) => auto,
        "ffmpeg" | "ffprobe" => "Install it with `brew install ffmpeg`, `winget install ffmpeg` or your package manager".into(),
        "blender" => "Install it from blender.org".into(),
        _ => format!("Download sherpa-onnx and kokoro-multi-lang-v1_0 from github.com/k2-fsa/sherpa-onnx into {}", home().join("tts").display()),
    }
}

fn chrome() -> Option<PathBuf> {
    let base = std::env::var_os("PLAYWRIGHT_BROWSERS_PATH").map(PathBuf::from).or_else(|| {
        let h = PathBuf::from(std::env::var_os(if cfg!(windows) { "LOCALAPPDATA" } else { "HOME" })?);
        Some(if cfg!(windows) { h.join("ms-playwright") } else if cfg!(target_os = "macos") { h.join("Library/Caches/ms-playwright") } else { h.join(".cache/ms-playwright") })
    });
    let mut dirs: Vec<(u32, PathBuf)> = base.and_then(|b| std::fs::read_dir(b).ok()).into_iter().flatten().flatten().filter_map(|e| Some((e.file_name().to_str()?.strip_prefix("chromium_headless_shell-")?.parse().ok()?, e.path()))).collect();
    dirs.sort();
    for (_, d) in dirs.iter().rev() {
        for sub in std::fs::read_dir(d).ok()?.flatten() {
            for n in ["chrome-headless-shell", "chrome-headless-shell.exe", "headless_shell"] {
                let p = sub.path().join(n);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "chrome", "msedge"].iter().find_map(|n| on_path(n)).or_else(|| ["/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe"].iter().map(PathBuf::from).find(|p| p.is_file()))
}

/// Runs a program to completion with a time limit and a readable error.
pub fn run(mut c: Command, what: &str, limit: Duration) -> Result<Output> {
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut ch = c.spawn().with_context(|| format!("cannot start {what}"))?;
    let read = |mut r: Box<dyn Read + Send>| std::thread::spawn(move || { let mut v = vec![]; let _ = r.read_to_end(&mut v); v });
    let (o, e) = (read(Box::new(ch.stdout.take().unwrap())), read(Box::new(ch.stderr.take().unwrap())));
    let t0 = Instant::now();
    let status = loop {
        if let Some(s) = ch.try_wait()? {
            break s;
        }
        if t0.elapsed() > limit {
            let _ = ch.kill();
            let _ = ch.wait();
            bail!("{what} did not finish within {} s", limit.as_secs());
        }
        std::thread::sleep(Duration::from_millis(15));
    };
    let out = Output { status, stdout: o.join().unwrap_or_default(), stderr: e.join().unwrap_or_default() };
    if !status.success() {
        bail!("{what} failed: {}", tail(&out.stderr, &out.stdout));
    }
    Ok(out)
}
pub fn tail(a: &[u8], b: &[u8]) -> String {
    let s = String::from_utf8_lossy(if a.is_empty() { b } else { a }).trim().to_string();
    let l: Vec<&str> = s.lines().rev().take(12).collect();
    l.into_iter().rev().collect::<Vec<_>>().join("\n")
}

struct Pkg {
    tool: &'static str,
    url: &'static str,
    sha256: &'static str,
    /// Destination relative to the tool folder.
    to: &'static str,
    archive: bool,
}
// Pinned downloads for 64-bit Linux. Other systems use their package manager.
const PKGS: &[Pkg] = &[
    Pkg { tool: "ffmpeg", url: "https://github.com/eugeneware/ffmpeg-static/releases/download/b6.1.1/ffmpeg-linux-x64.gz", sha256: "bfe8a8fc511530457b528c48d77b5737527b504a3797a9bc4866aeca69c2dffa", to: "ffmpeg/ffmpeg", archive: false },
    Pkg { tool: "ffmpeg", url: "https://github.com/eugeneware/ffmpeg-static/releases/download/b6.1.1/ffprobe-linux-x64.gz", sha256: "25d9b6ccb05e3d9de9e04e31e2506d8dd7f9f0418981965ac6df12e8d3afd067", to: "ffmpeg/ffprobe", archive: false },
    Pkg { tool: "speech", url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/v1.13.8/sherpa-onnx-v1.13.8-linux-x64-shared.tar.bz2", sha256: "c0bdb7907d3a74bba1d55d22bf4d9fa75586cf1530614ebe88a27b9118e015c4", to: "tts/sherpa", archive: true },
    Pkg { tool: "speech", url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/kokoro-multi-lang-v1_0.tar.bz2", sha256: "554078e536e7f426be00f3bda601307dbc26b3baa3607af962abe61fe167c25c", to: "tts/kokoro", archive: true },
    Pkg { tool: "blender", url: "https://download.blender.org/release/Blender4.5/blender-4.5.18-linux-x64.tar.xz", sha256: "1109ac2261edee8d1074283ddefc6f150a7590e1d6c73ac00144ce64cc81ffad", to: "blender", archive: true },
];
pub const INSTALLABLE: [&str; 4] = ["ffmpeg", "speech", "blender", "web"];

/// Downloads a tool, checks its published checksum and unpacks it.
pub fn install(name: &str, log: crate::Log) -> Result<()> {
    if name == "web" {
        return crate::web::install(log);
    }
    if !INSTALLABLE.contains(&name) {
        bail!("unknown tool \"{name}\". Installable: {}", INSTALLABLE.join(", "));
    }
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        bail!("{}", how(if name == "speech" { "sherpa" } else { name }));
    }
    for p in PKGS.iter().filter(|p| p.tool == name) {
        let dest = home().join(p.to);
        if dest.exists() {
            continue;
        }
        crate::stage(log, format!("downloading {}", p.url.rsplit('/').next().unwrap_or(p.url)));
        std::fs::create_dir_all(dest.parent().unwrap())?;
        let tmp = tempdir(&home())?;
        let file = tmp.0.join("download");
        let r = ureq::get(p.url).call().with_context(|| format!("cannot download {}", p.url))?;
        let (mut body, mut out, mut h) = (r.into_body().into_reader(), std::fs::File::create(&file)?, sha2::Sha256::new());
        let mut buf = vec![0u8; 1 << 16];
        loop {
            let n = body.read(&mut buf)?;
            if n == 0 {
                break;
            }
            h.update(&buf[..n]);
            std::io::Write::write_all(&mut out, &buf[..n])?;
        }
        let got: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if got != p.sha256 {
            bail!("checksum mismatch for {}: expected {}, got {got}", p.url, p.sha256);
        }
        if p.archive {
            let d = tmp.0.join("x");
            std::fs::create_dir(&d)?;
            let mut c = Command::new("tar");
            c.arg("xf").arg(&file).arg("-C").arg(&d).arg("--strip-components=1");
            run(c, "tar", Duration::from_secs(900))?;
            std::fs::rename(&d, &dest)?;
        } else {
            let x = tmp.0.join("x");
            std::io::copy(&mut flate2::read::GzDecoder::new(std::fs::File::open(&file)?), &mut std::fs::File::create(&x)?)?;
            #[cfg(unix)]
            std::fs::set_permissions(&x, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
            std::fs::rename(&x, &dest)?;
        }
    }
    Ok(())
}

/// Temporary folder removed on drop.
pub struct Tmp(pub PathBuf);
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
pub fn tempdir(base: &Path) -> Result<Tmp> {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let d = base.join(format!(".tmp-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    std::fs::create_dir_all(&d)?;
    Ok(Tmp(d))
}
