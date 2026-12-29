//! Reading and writing media through ffmpeg.
use crate::tools;
use anyhow::{bail, Context, Result};
use serde::Serialize;
use std::{
    io::Write,
    path::Path,
    process::{Child, Command, Stdio},
    time::Duration,
};

#[derive(Debug, Clone, Default, Serialize)]
pub struct Info {
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub frames: u64,
    pub video: bool,
    pub audio: bool,
    pub alpha: bool,
    pub codec: String,
}

/// ffmpeg with network protocols disabled, so a media file cannot fetch anything.
pub fn cmd() -> Result<Command> {
    let mut c = Command::new(tools::need("ffmpeg")?);
    c.args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"]);
    Ok(c)
}
pub const LOCAL: [&str; 2] = ["-protocol_whitelist", "file,pipe,data"];
pub fn run(c: Command, what: &str) -> Result<Vec<u8>> {
    Ok(tools::run(c, what, Duration::from_secs(3600))?.stdout)
}

pub fn probe(p: &Path) -> Result<Info> {
    let mut c = Command::new(tools::need("ffprobe")?);
    c.args(["-v", "error"]).args(LOCAL).args(["-show_streams", "-show_format", "-of", "json"]).arg(p);
    let v: serde_json::Value = serde_json::from_slice(&tools::run(c, "ffprobe", Duration::from_secs(60)).with_context(|| format!("cannot read {}", p.display()))?.stdout)?;
    let mut i = Info { duration: v["format"]["duration"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0.0), ..Default::default() };
    for s in v["streams"].as_array().into_iter().flatten() {
        match s["codec_type"].as_str() {
            Some("video") if !i.video => {
                let rate = |k: &str| s[k].as_str().and_then(|r| { let (a, b) = r.split_once('/')?; Some(a.parse::<f64>().ok()? / b.parse::<f64>().ok()?) }).filter(|f| f.is_finite() && *f > 0.0);
                i.video = true;
                i.width = s["width"].as_u64().unwrap_or(0) as u32;
                i.height = s["height"].as_u64().unwrap_or(0) as u32;
                i.fps = rate("avg_frame_rate").or(rate("r_frame_rate")).unwrap_or(0.0);
                i.frames = s["nb_frames"].as_str().and_then(|s| s.parse().ok()).unwrap_or((i.duration * i.fps).round() as u64);
                i.codec = s["codec_name"].as_str().unwrap_or_default().into();
                let f = s["pix_fmt"].as_str().unwrap_or_default();
                i.alpha = f.contains("yuva") || f.contains("rgba") || f.contains("argb") || f.contains("bgra") || s["tags"]["alpha_mode"] == "1";
            }
            Some("audio") => i.audio = true,
            _ => {}
        }
    }
    Ok(i)
}

/// Output formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Mp4,
    Hevc,
    Webm,
    Mov,
    Gif,
    Png,
    Wav,
}
impl Format {
    pub fn parse(s: &str) -> Result<Self> {
        Ok(match s.trim_start_matches('.').to_lowercase().as_str() { "mp4" | "h264" => Self::Mp4, "hevc" | "h265" => Self::Hevc, "webm" | "vp9" => Self::Webm, "mov" | "prores" => Self::Mov, "gif" => Self::Gif, "png" => Self::Png, "wav" => Self::Wav, o => bail!("unknown format \"{o}\". Use mp4, hevc, webm, mov, gif, png or wav") })
    }
    pub fn ext(self) -> &'static str {
        match self { Self::Mp4 | Self::Hevc => "mp4", Self::Webm => "webm", Self::Mov => "mov", Self::Gif => "gif", Self::Png => "png", Self::Wav => "wav" }
    }
    /// Container used for cached chunks.
    pub fn chunk(self) -> &'static str {
        match self { Self::Webm => "webm", Self::Mov => "mov", _ => "mp4" }
    }
    pub fn alpha(self) -> bool {
        matches!(self, Self::Webm | Self::Mov | Self::Png)
    }
}

/// Hardware H.264 encoder that works on this machine, if any.
pub fn hardware() -> Option<&'static str> {
    static HW: std::sync::OnceLock<Option<&'static str>> = std::sync::OnceLock::new();
    *HW.get_or_init(|| {
        ["h264_nvenc", "h264_videotoolbox", "h264_qsv", "h264_amf"].into_iter().find(|e| {
            let Ok(mut c) = cmd() else { return false };
            c.args(["-f", "lavfi", "-i", "color=size=320x240:duration=0.1", "-c:v", e, "-f", "null", "-"]);
            tools::run(c, "encoder test", Duration::from_secs(20)).is_ok()
        })
    })
}

pub fn codec_args(f: Format, crf: u32, fps: f64, alpha: bool, hw: bool) -> Vec<String> {
    let g = ((fps * 2.0).round() as u32).max(1).to_string();
    let c = crf.min(51).to_string();
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    match f {
        Format::Mp4 if hw && hardware().is_some() => match hardware().unwrap() {
            e @ "h264_videotoolbox" => s(&["-c:v", e, "-q:v", "70", "-pix_fmt", "yuv420p", "-g", &g]),
            e => s(&["-c:v", e, "-b:v", "0", "-cq", &c, "-pix_fmt", "yuv420p", "-g", &g]),
        },
        Format::Hevc => s(&["-c:v", "libx265", "-preset", "medium", "-crf", &c, "-pix_fmt", "yuv420p", "-tag:v", "hvc1", "-x265-params", "log-level=error:open-gop=0"]),
        Format::Webm => s(&["-c:v", "libvpx-vp9", "-crf", &(crf + 13).min(63).to_string(), "-b:v", "0", "-row-mt", "1", "-deadline", "good", "-cpu-used", "4", "-g", &g, "-pix_fmt", if alpha { "yuva420p" } else { "yuv420p" }]),
        Format::Mov => s(&["-c:v", "prores_ks", "-profile:v", if alpha { "4444" } else { "hq" }, "-pix_fmt", if alpha { "yuva444p10le" } else { "yuv422p10le" }, "-vendor", "apl0"]),
        Format::Gif => s(&["-c:v", "libx264", "-preset", "fast", "-crf", "8", "-pix_fmt", "yuv444p", "-g", &g]),
        _ => s(&["-c:v", "libx264", "-preset", "medium", "-crf", &c, "-pix_fmt", "yuv420p", "-g", &g, "-flags", "+cgop"]),
    }
}

/// Streams RGBA frames into a file.
pub struct Encoder {
    child: Child,
    err: Option<std::thread::JoinHandle<Vec<u8>>>,
}
impl Encoder {
    pub fn new(out: &Path, w: u32, h: u32, fps: f64, args: &[String]) -> Result<Self> {
        let mut c = Command::new(tools::need("ffmpeg")?);
        c.args(["-hide_banner", "-loglevel", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgba", "-s", &format!("{w}x{h}"), "-r", &fps.to_string(), "-i", "-", "-an", "-vf", "scale=in_range=full:out_range=tv:out_color_matrix=bt709:flags=accurate_rnd+full_chroma_int", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv"]);
        c.args(args);
        if matches!(out.extension().and_then(|e| e.to_str()), Some("mp4" | "mov")) {
            c.args(["-video_track_timescale", "90000"]);
        }
        let mut child = c.arg(out).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().context("cannot start ffmpeg")?;
        let mut e = child.stderr.take().unwrap();
        let err = Some(std::thread::spawn(move || { let mut v = vec![]; let _ = std::io::Read::read_to_end(&mut e, &mut v); v }));
        Ok(Encoder { child, err })
    }
    pub fn write(&mut self, rgba: &[u8]) -> Result<()> {
        if self.child.stdin.as_mut().unwrap().write_all(rgba).is_err() {
            return self.end();
        }
        Ok(())
    }
    fn end(&mut self) -> Result<()> {
        drop(self.child.stdin.take());
        let s = self.child.wait()?;
        let e = self.err.take().and_then(|j| j.join().ok()).unwrap_or_default();
        if !s.success() {
            bail!("encoding failed: {}", tools::tail(&e, b"ffmpeg stopped"));
        }
        Ok(())
    }
    pub fn finish(mut self) -> Result<()> {
        self.end()
    }
}
impl Drop for Encoder {
    fn drop(&mut self) {
        if self.err.is_some() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
