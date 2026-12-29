//! Registers FrameCraft with agent apps, and gives them a guide to making videos.
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use vf_agent::llm::program;

const GUIDE: &str = include_str!("../../../agents/framecraft/SKILL.md");

fn home() -> Result<PathBuf> { std::env::var_os("HOME").or(std::env::var_os("USERPROFILE")).map(PathBuf::from).context("no home folder") }

/// Adds one entry to a JSON settings file and keeps everything else in it.
fn merge(file: &Path, list: &str, entry: Value) -> Result<()> {
    let mut v: Value = match std::fs::read(file) {
        Ok(b) => serde_json::from_slice(&b).with_context(|| format!("{} is not plain JSON, so it was left alone. Add this under \"{list}\" yourself: \"framecraft\": {entry}", file.display()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({}),
        Err(e) => return Err(e).with_context(|| file.display().to_string()),
    };
    if !v.is_object() || v.get(list).is_some_and(|l| !l.is_object()) { bail!("{} has an unexpected shape, so it was left alone", file.display()) }
    v[list]["framecraft"] = entry;
    std::fs::create_dir_all(file.parent().context("no folder")?)?;
    let t = file.with_extension("framecraft-tmp");
    std::fs::write(&t, serde_json::to_string_pretty(&v)? + "\n")?;
    std::fs::rename(&t, file)?;
    Ok(())
}
fn guide(dir: &str) -> Result<PathBuf> {
    let d = home()?.join(dir).join("framecraft");
    std::fs::create_dir_all(&d)?;
    std::fs::write(d.join("SKILL.md"), GUIDE)?;
    Ok(d)
}

pub fn connect(agents: &[String], folder: Option<&Path>) -> Result<()> {
    let exe = std::env::current_exe()?.to_string_lossy().to_string();
    let at = folder.map(|f| f.canonicalize().map(vf_core::project::plain).with_context(|| format!("no folder {}", f.display()))).transpose()?.map(|f| f.to_string_lossy().to_string());
    let mut run = vec![exe.clone(), "mcp".into()];
    run.extend(at.clone());
    // Editors start tools in a folder of their own, so they need to say which project is open.
    let editor = json!({"command": exe, "args": ["mcp", at.unwrap_or("${workspaceFolder}".into())]});
    for a in agents {
        let (prog, before, skills): (&str, &[&str], &str) = match a.as_str() {
            "claude" | "claude-code" => ("claude", &["mcp", "add", "--scope", "user", "framecraft", "--"], ".claude/skills"),
            "codex" => ("codex", &["mcp", "add", "framecraft", "--"], ".agents/skills"),
            "gemini" | "gemini-cli" => ("gemini", &["mcp", "add", "--scope", "user", "framecraft"], ".agents/skills"),
            "opencode" => ("opencode", &["mcp", "add", "--global", "framecraft", "--"], ".agents/skills"),
            "cursor" => { let f = home()?.join(".cursor/mcp.json"); merge(&f, "mcpServers", editor.clone())?; println!("cursor: added to {}", f.display()); continue }
            "vscode" => { let f = std::env::current_dir()?.join(".vscode/mcp.json"); merge(&f, "servers", editor.clone())?; println!("vscode: added to {}", f.display()); continue }
            "other" => { println!("Add this to your agent's MCP servers:\n{}", serde_json::to_string_pretty(&json!({"mcpServers": {"framecraft": {"command": run[0], "args": run[1..]}}}))?); continue }
            a => bail!("unknown agent \"{a}\"; use claude, codex, gemini, opencode, cursor, vscode or other"),
        };
        let path = program(prog).with_context(|| format!("the {prog} program is not installed"))?;
        // An older entry of ours would make `add` fail.
        if prog == "claude" { let _ = Command::new(&path).args(["mcp", "remove", "--scope", "user", "framecraft"]).stdin(Stdio::null()).output(); }
        let o = Command::new(&path).args(before).args(&run).stdin(Stdio::null()).output().with_context(|| format!("cannot start {prog}"))?;
        if !o.status.success() { bail!("{prog} refused: {}{}", String::from_utf8_lossy(&o.stderr).trim(), String::from_utf8_lossy(&o.stdout).trim()) }
        println!("{a}: tools added, guide in {}", guide(skills)?.display());
    }
    println!("Restart the agent, then ask it for a video.");
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn settings_of_other_tools_survive() {
        let d = vf_media::tools::tempdir(&std::env::temp_dir()).unwrap();
        let f = d.0.join("a/mcp.json");
        super::merge(&f, "mcpServers", serde_json::json!({"command": "v"})).unwrap();
        std::fs::write(&f, r#"{"mcpServers": {"mine": {"command": "x"}}, "theme": 1}"#).unwrap();
        super::merge(&f, "mcpServers", serde_json::json!({"command": "v"})).unwrap();
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&f).unwrap()).unwrap();
        assert_eq!((&v["mcpServers"]["mine"]["command"], &v["theme"], &v["mcpServers"]["framecraft"]["command"]), (&"x".into(), &1.into(), &"v".into()));
        std::fs::write(&f, "// notes\n{}").unwrap();
        assert!(super::merge(&f, "mcpServers", 1.into()).is_err());
        assert!(std::fs::read_to_string(&f).unwrap().starts_with("// notes"));
    }
}
