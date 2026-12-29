//! Language models behind one small interface. Everything here is optional.
use anthropic::{
    types::beta::messages::{BetaContentBlockParam, BetaEffortLevel, BetaFallbacksParam, BetaImageBlockParam, BetaBase64ImageSourceMediaType, BetaJsonOutputFormat, BetaMessageParam, BetaOutputConfig, BetaTextBlockParam, BetaCacheControl, BetaThinkingConfigAdaptive, MessageCreateParams},
    Client,
};
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeMap, io::{Read, Write}, path::PathBuf, process::{Command, Stdio}, time::{Duration, Instant}};

pub const DEFAULT_MODEL: &str = "claude-opus-5-6";

#[derive(Debug, Clone)]
pub enum Part {
    Text(String),
    Png(Vec<u8>),
}
#[derive(Debug, Clone, Default)]
pub struct Ask {
    /// Who is asking; used to route to a model.
    pub role: String,
    pub system: String,
    pub parts: Vec<Part>,
    pub schema: Value,
    /// low, medium, high, xhigh or max
    pub effort: String,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Usage {
    pub role: String,
    pub model: String,
    pub input: i64,
    pub cached: i64,
    pub output: i64,
    /// US dollars, when the price is known.
    pub cost: Option<f64>,
}
pub trait Model: Send + Sync {
    fn ask(&self, q: &Ask) -> Result<(Value, Usage)>;
}

/// Who can answer: id, name, the variable that holds its key or the program it runs, and its address.
/// Programs use the account the user already signed in to with that program.
pub const PROVIDERS: &[(&str, &str, How)] = &[
    ("claude", "Claude (API key)", How::Claude),
    ("openai", "OpenAI (API key)", How::Http("OPENAI_API_KEY", "https://api.openai.com/v1")),
    ("gemini", "Gemini (API key)", How::Http("GEMINI_API_KEY", "https://generativelanguage.googleapis.com/v1beta/openai")),
    ("openrouter", "OpenRouter (API key)", How::Http("OPENROUTER_API_KEY", "https://openrouter.ai/api/v1")),
    ("claude-code", "Claude Code", How::Program("claude")),
    ("codex", "Codex", How::Program("codex")),
    ("gemini-cli", "Gemini CLI", How::Program("gemini")),
    ("local", "Local server", How::Local),
    ("command", "Your own program", How::Command),
];
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum How { Claude, Http(&'static str, &'static str), Program(&'static str), Local, Command }

/// Finds a program on the search path.
pub fn program(name: &str) -> Option<PathBuf> {
    let ends: &[&str] = if cfg!(windows) { &[".exe", ".cmd"] } else { &[""] };
    std::env::split_paths(&std::env::var_os("PATH")?).flat_map(|d| ends.iter().map(move |e| d.join(format!("{name}{e}")))).find(|p| p.is_file())
}
fn env(k: &str) -> Option<String> { std::env::var(k).ok().filter(|v| !v.is_empty()) }
fn claude_ready() -> bool {
    env("ANTHROPIC_API_KEY").or(env("ANTHROPIC_AUTH_TOKEN")).is_some() || if cfg!(windows) { std::env::var_os("APPDATA").map(|h| PathBuf::from(h).join("Anthropic")) } else { std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config/anthropic")) }.is_some_and(|p| p.is_dir())
}

/// `~/.config/framecraft/agent.json`
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// An id from `PROVIDERS`.
    pub provider: Option<String>,
    /// For the `command` provider: a program that reads the request on standard input and prints JSON.
    /// `{model}` and `{dir}`, the folder with the pictures, are filled in.
    pub command: Vec<String>,
    /// Variable that holds the key for `url`, when the server needs one.
    pub key_env: Option<String>,
    pub model: Option<String>,
    /// Model by role, such as {"critic": "claude-haiku-5-5"}.
    pub roles: BTreeMap<String, String>,
    /// Address of a local server with the chat completions format, such as http://localhost:11434/v1
    pub url: Option<String>,
    /// Dollars per million tokens [input, output], for models without a built-in price.
    pub prices: BTreeMap<String, [f64; 2]>,
}
impl Config {
    pub fn load() -> Result<Self> {
        let f = vf_media::gen::config_file().with_file_name("agent.json");
        let mut c: Config = match std::fs::read(&f) { Ok(b) => serde_json::from_slice(&b).with_context(|| f.display().to_string())?, Err(_) => Default::default() };
        if let Some(u) = env("FRAMECRAFT_LLM_URL") { c.url = Some(u); c.provider = Some("local".into()) }
        if let Some(p) = env("FRAMECRAFT_LLM") { c = c.using(&p)? }
        if let Some(m) = env("FRAMECRAFT_LLM_MODEL") { c.model = Some(m) }
        Ok(c)
    }
    /// Switches provider. A model name belongs to one provider, so it is dropped when that changes.
    pub fn using(mut self, name: &str) -> Result<Self> {
        // People say "claude" or "gemini" for both; use the key when there is one, else the program.
        let name = match name { "claude" if !claude_ready() && program("claude").is_some() => "claude-code", "gemini" if env("GEMINI_API_KEY").is_none() && program("gemini").is_some() => "gemini-cli", n => n };
        if !PROVIDERS.iter().any(|p| p.0 == name) { bail!("unknown provider \"{name}\"; use one of {}", PROVIDERS.iter().map(|p| p.0).collect::<Vec<_>>().join(", ")) }
        if self.provider.as_deref().unwrap_or("claude") != name { self.model = None; self.roles.clear() }
        self.provider = Some(name.into());
        Ok(self)
    }
    /// Every provider with what is missing, if anything.
    pub fn choices(&self) -> Vec<Value> {
        PROVIDERS.iter().map(|(id, name, how)| {
            let need = match how {
                How::Claude => (!claude_ready()).then(|| "Set ANTHROPIC_API_KEY".to_string()),
                How::Http(k, _) => env(k).is_none().then(|| format!("Set {k}")).or((self.provider.as_deref() != Some(id) || self.model.is_none()).then(|| "Name a model".into())),
                How::Program(p) => program(p).is_none().then(|| format!("Install the {p} program and sign in")),
                How::Local => self.url.is_none().then(|| "Set `url` in agent.json".into()),
                How::Command => self.command.is_empty().then(|| "Set `command` in agent.json".into()),
            };
            // A missing model name can be given with the request.
            json!({"id": id, "name": name, "ready": need.as_deref().is_none_or(|n| n == "Name a model"), "need": need})
        }).collect()
    }
    /// The chosen model; None leaves it to the provider.
    fn named(&self, role: &str) -> Option<&String> { self.roles.get(role).or(self.model.as_ref()) }
    fn pick(&self, role: &str) -> String { self.named(role).cloned().unwrap_or(DEFAULT_MODEL.into()) }
    fn cost(&self, m: &str, input: i64, cached: i64, output: i64) -> Option<f64> {
        // List prices per million tokens: input, output, cache read.
        let p = match self.prices.get(m) { Some(p) => (p[0], p[1], p[0] * 0.1), None => match m { "claude-opus-5-6" => (4.0, 20.0, 0.2), "claude-sonnet-5-6" => (2.0, 10.0, 0.1), "claude-fable-5-2" => (8.0, 40.0, 0.2), _ => return None } };
        Some((input as f64 * p.0 + output as f64 * p.1 + cached as f64 * p.2) / 1e6)
    }
    /// The configured model, or None when nothing is set up.
    pub fn connect(self) -> Result<Option<Box<dyn Model>>> {
        let id = self.provider.clone();
        let how = match &id { None if !claude_ready() => return Ok(None), None => How::Claude, Some(i) => PROVIDERS.iter().find(|p| p.0 == i).map(|p| p.2).with_context(|| format!("unknown provider \"{i}\""))? };
        Ok(Some(match how {
            How::Claude => Box::new(Claude { client: Client::from_env().map_err(|e| anyhow!("Claude sign-in: {e}"))?, config: self }),
            How::Http(..) | How::Local => {
                let (key, url) = match how { How::Http(k, u) => (Some(env(k).with_context(|| format!("set {k} first"))?), u.to_string()), _ => (self.key_env.as_deref().map(|k| env(k).with_context(|| format!("set {k} first"))).transpose()?, self.url.clone().context("agent.json needs a `url` for the local provider")?) };
                if self.model.is_none() && self.roles.is_empty() { bail!("name a model with --model, FRAMECRAFT_LLM_MODEL or `model` in agent.json") }
                Box::new(Http { url, key, config: self })
            }
            How::Program(p) => Box::new(Program { kind: p, path: program(p).with_context(|| format!("the {p} program is not installed"))?, config: self }),
            How::Command => { let c = self.command.first().context("agent.json needs a `command`")?; Box::new(Program { kind: "command", path: program(c).unwrap_or(c.into()), config: self }) }
        }))
    }
}

pub struct Claude {
    pub client: Client,
    pub config: Config,
}
impl Model for Claude {
    fn ask(&self, q: &Ask) -> Result<(Value, Usage)> {
        let model = self.config.pick(&q.role);
        let mut parts: Vec<BetaContentBlockParam> = vec![];
        for p in &q.parts {
            parts.push(match p {
                Part::Text(t) => BetaContentBlockParam::text(t.as_str()),
                Part::Png(b) => BetaImageBlockParam::from_bytes(b, BetaBase64ImageSourceMediaType::Png).into(),
            });
        }
        let effort = match q.effort.as_str() { "low" => BetaEffortLevel::Low, "high" => BetaEffortLevel::High, "xhigh" => BetaEffortLevel::XHigh, "max" => BetaEffortLevel::Max, _ => BetaEffortLevel::Medium };
        let schema = anthropic::json_schema::transform(q.schema.clone());
        let params = MessageCreateParams::new(model.as_str(), [BetaMessageParam::user(parts)], 64000)
            .system([BetaTextBlockParam::new(q.system.as_str()).cache_control(BetaCacheControl::ephemeral())])
            .thinking(BetaThinkingConfigAdaptive::new())
            .output_config(BetaOutputConfig::new().effort(effort).format(BetaJsonOutputFormat::new(schema)))
            // A declined request moves to another model instead of failing.
            .add_beta("server-side-fallback-2026-07-01")
            .fallbacks(BetaFallbacksParam::Default);
        // The SDK is async; callers here are not, and may already be inside a runtime.
        let m = std::thread::scope(|s| s.spawn(|| -> Result<_> {
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
            rt.block_on(async {
                let mut last = None;
                for _ in 0..2 {
                    let m = self.client.beta().messages().create_stream(&params).accumulate().await?.final_message().await?;
                    // The reply missed the schema; asking again usually works.
                    if m.stop_reason.as_ref().is_some_and(|r| r.as_str() == "schema_enforcement_failed") { last = Some(m); continue }
                    return Ok(m);
                }
                last.context("no reply")
            })
        }).join().map_err(|_| anyhow!("the model request crashed"))?)?;
        let u = &m.usage;
        let cached = u.cache_read_input_tokens.unwrap_or(0);
        // Cache writes cost a quarter more than plain input.
        let input = u.input_tokens + u.cache_creation_input_tokens.unwrap_or(0) * 5 / 4;
        let usage = Usage { role: q.role.clone(), cost: self.config.cost(&m.model.to_string(), input, cached, u.output_tokens), model: m.model.to_string(), input, cached, output: u.output_tokens };
        let v = m.parse_output::<Value>().map_err(|e| anyhow!("the model gave no usable answer: {e}"))?;
        Ok((v, usage))
    }
}

/// Reads the JSON object in a reply, with or without words or a code fence around it.
fn read(t: &str) -> Result<Value> {
    let t = t.trim();
    serde_json::from_str(t).or_else(|e| match (t.find('{'), t.rfind('}')) { (Some(a), Some(b)) if a < b => serde_json::from_str(&t[a..=b]), _ => Err(e) }).ok().filter(Value::is_object).with_context(|| format!("the model did not answer with JSON: {}", t.chars().take(200).collect::<String>()))
}

/// Any server that speaks the chat completions format.
pub struct Http {
    pub url: String,
    pub key: Option<String>,
    pub config: Config,
}
impl Model for Http {
    fn ask(&self, q: &Ask) -> Result<(Value, Usage)> {
        use base64::{engine::general_purpose::STANDARD, Engine};
        let model = self.config.pick(&q.role);
        let parts: Vec<Value> = q.parts.iter().map(|p| match p { Part::Text(t) => json!({"type": "text", "text": t}), Part::Png(b) => json!({"type": "image_url", "image_url": {"url": format!("data:image/png;base64,{}", STANDARD.encode(b))}}) }).collect();
        let body = json!({"model": model, "messages": [{"role": "system", "content": q.system}, {"role": "user", "content": parts}], "response_format": {"type": "json_schema", "json_schema": {"name": "answer", "schema": q.schema}}});
        let a: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(PATIENCE)).http_status_as_error(false).build().into();
        let mut p = a.post(format!("{}/chat/completions", self.url.trim_end_matches('/')));
        if let Some(k) = &self.key { p = p.header("Authorization", format!("Bearer {k}")) }
        let mut r = p.send_json(&body).with_context(|| format!("cannot reach {}", self.url))?;
        if !r.status().is_success() { bail!("{} answered {}: {}", self.url, r.status(), r.body_mut().read_to_string().unwrap_or_default().chars().take(300).collect::<String>()) }
        let v: Value = r.body_mut().read_json()?;
        let t = v["choices"][0]["message"]["content"].as_str().context("the model returned no text")?;
        let (i, o) = (v["usage"]["prompt_tokens"].as_i64().unwrap_or(0), v["usage"]["completion_tokens"].as_i64().unwrap_or(0));
        Ok((read(t)?, Usage { role: q.role.clone(), cost: self.config.cost(&model, i, 0, o), model, input: i, cached: 0, output: o }))
    }
}

const PATIENCE: Duration = Duration::from_secs(900);

/// An agent program such as Codex, run once per question in an empty folder without permission to change anything.
pub struct Program {
    pub kind: &'static str,
    pub path: PathBuf,
    pub config: Config,
}
impl Program {
    fn once(&self, q: &Ask, again: &str) -> Result<(Value, Usage)> {
        let dir = vf_media::tools::tempdir(&std::env::temp_dir())?;
        let (mut text, mut pics) = (String::new(), vec![]);
        for p in &q.parts {
            match p {
                Part::Text(t) => { text.push_str(t); text.push_str("\n\n") }
                Part::Png(b) => { let n = format!("picture{}.png", pics.len() + 1); std::fs::write(dir.0.join(&n), b)?; text.push_str(&format!("[{n} is in the current folder. Look at it.]\n\n")); pics.push(n) }
            }
        }
        text.push_str(&format!("Answer with one JSON object and nothing else. It must follow this JSON Schema:\n{}\n{again}", q.schema));
        let model = self.config.named(&q.role);
        let mut c = Command::new(&self.path);
        c.current_dir(&dir.0);
        let system = dir.0.join("system.txt");
        // Claude Code takes the system text apart from the question; the others read one text.
        if self.kind == "claude" { std::fs::write(&system, &q.system)? } else { text = format!("{}\n\n{text}", q.system) }
        match self.kind {
            "claude" => { c.args(["-p", "--output-format", "json", "--tools", "Read", "--restricted", "--strict-mcp-config", "--no-session-persistence", "--system-prompt-file"]).arg(&system); }
            "codex" => { c.arg("exec"); for p in &pics { c.arg(format!("--image={p}")); } c.args(["--ephemeral", "--ignore-user-config", "--skip-git-repo-check", "--sandbox", "read-only", "--output-last-message", "answer.txt"]); }
            "gemini" => { let at: String = pics.iter().map(|p| format!("@{p} ")).collect(); c.args(["--output-format", "json", "--approval-mode", "plan", "--skip-trust", "--allowed-mcp-server-names", "none", "--prompt"]).arg(format!("{at}Answer the request above.")); }
            _ => { let d = dir.0.to_string_lossy(); c.args(self.config.command.iter().skip(1).map(|a| a.replace("{model}", model.map_or("", |m| m)).replace("{dir}", &d))); }
        }
        if let Some(m) = model.filter(|_| self.kind != "command") { c.args(["--model", m]); }
        let name = self.path.file_stem().unwrap_or_default().to_string_lossy().to_string();
        let mut child = c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().with_context(|| format!("cannot start {name}"))?;
        let (mut i, mut o, mut e) = (child.stdin.take().unwrap(), child.stdout.take().unwrap(), child.stderr.take().unwrap());
        // All three pipes move at once, or a long request and a long answer block each other.
        let (out, err, code) = std::thread::scope(|s| -> Result<_> {
            s.spawn(move || { let _ = i.write_all(text.as_bytes()); });
            let o = s.spawn(move || { let mut v = vec![]; let _ = o.read_to_end(&mut v); v });
            let e = s.spawn(move || { let mut v = vec![]; let _ = e.read_to_end(&mut v); v });
            let t = Instant::now();
            let code = loop {
                if let Some(c) = child.try_wait()? { break Some(c) }
                if t.elapsed() > PATIENCE { let _ = child.kill(); let _ = child.wait(); break None }
                std::thread::sleep(Duration::from_millis(50));
            };
            Ok((String::from_utf8_lossy(&o.join().unwrap_or_default()).to_string(), String::from_utf8_lossy(&e.join().unwrap_or_default()).to_string(), code))
        })?;
        let v: Value = serde_json::from_str(&out).unwrap_or_default();
        let said = match self.kind { "claude" => v["result"].as_str().map(String::from), "gemini" => v["response"].as_str().map(String::from), "codex" => std::fs::read_to_string(dir.0.join("answer.txt")).ok(), _ => Some(out.clone()) };
        if !code.is_some_and(|c| c.success()) || v["is_error"] == true {
            let why = [said.as_deref().unwrap_or(""), v["error"]["message"].as_str().unwrap_or(""), &err, &out].into_iter().map(str::trim).find(|s| !s.is_empty()).unwrap_or("no reason given").to_string();
            let tail: String = why.chars().rev().take(400).collect::<Vec<_>>().into_iter().rev().collect();
            bail!("{name} {}: {tail}", if code.is_none() { "took too long" } else { "failed; open it once to check that you are signed in" });
        }
        let u = &v["usage"];
        let n = |k: &str| u[k].as_i64().unwrap_or(0);
        let usage = Usage { role: q.role.clone(), model: model.cloned().unwrap_or(name.clone()), input: n("input_tokens") + n("cache_creation_input_tokens"), cached: n("cache_read_input_tokens"), output: n("output_tokens"), cost: v["total_cost_usd"].as_f64() };
        Ok((read(said.as_deref().unwrap_or("")).with_context(|| format!("{name} gave no usable answer"))?, usage))
    }
}
impl Model for Program {
    fn ask(&self, q: &Ask) -> Result<(Value, Usage)> {
        // These programs do not enforce a schema, so a reply that is not JSON gets a second try.
        match self.once(q, "") { Err(e) if format!("{e:#}").contains("did not answer with JSON") => self.once(q, "Your last answer could not be read as JSON."), r => r }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[test]
    fn agent_programs_answer_through_their_own_formats() {
        use std::os::unix::fs::PermissionsExt;
        let d = vf_media::tools::tempdir(&std::env::temp_dir()).unwrap();
        // Stand-ins that check what they are given and reply in each program's real format.
        for (kind, body) in [
            ("claude", r#"grep -q Question && test -f system.txt && test -f picture1.png && echo '{"type":"result","is_error":false,"result":"Sure: {\"n\": 3}","total_cost_usd":0.5,"usage":{"input_tokens":7,"output_tokens":2}}'"#),
            ("codex", r#"grep -q Rules && echo "$@" | grep -q -- '--image=picture1.png' && printf '```json\n{"n": 3}\n```' > answer.txt"#),
            ("gemini", r#"grep -q Rules && echo "$@" | grep -q '@picture1.png' && echo '{"response":"{\"n\": 3}"}'"#),
            ("command", r#"test "$1" = m1 && grep -q schema-mark && echo '{"n": 3}'"#),
        ] {
            let f = d.0.join(kind);
            std::fs::write(&f, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
            let config = Config { model: Some("m1".into()), command: vec!["x".into(), "{model}".into()], ..Default::default() };
            let q = Ask { system: "Rules".into(), parts: vec![Part::Text("Question".into()), Part::Png(vec![1])], schema: json!({"title": "schema-mark"}), ..Default::default() };
            let (v, u) = Program { kind, path: f.clone(), config: config.clone() }.ask(&q).unwrap_or_else(|e| panic!("{kind}: {e:#}"));
            assert_eq!((v["n"].as_i64(), u.model.as_str()), (Some(3), "m1"), "{kind}");
            std::fs::write(&f, "#!/bin/sh\ncat >/dev/null; echo not signed in >&2; exit 1\n").unwrap();
            let e = Program { kind, path: f, config }.ask(&q).unwrap_err().to_string();
            assert!(e.contains("not signed in"), "{e}");
        }
        assert!(Config::default().using("nobody").is_err());
    }
}
