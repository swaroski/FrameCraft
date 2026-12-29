//! Background work: progress, results, cancelling, webhooks, and a record that survives a restart.
use crate::actions::{Action, Cx, Ready};
use anyhow::{bail, Context, Result};
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::net::{IpAddr, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use vf_media::Event;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Info {
    pub id: String,
    pub action: String,
    pub project: String,
    /// queued, running, done, failed, cancelled or interrupted
    pub status: String,
    pub created: u64,
    pub started: Option<u64>,
    pub finished: Option<u64>,
    pub done: u64,
    pub total: u64,
    pub stage: String,
    pub warnings: Vec<String>,
    pub result: Value,
    pub error: String,
}
struct Job {
    info: Mutex<Info>,
    cancel: AtomicBool,
}

pub struct Jobs {
    pub root: PathBuf,
    pub local: bool,
    pub allow_exec: bool,
    pub ready: Ready,
    pub workers: Vec<crate::worker::Remote>,
    pub secret: String,
    /// Allow webhooks to private addresses.
    pub private_hooks: bool,
    pub limit: usize,
    map: Mutex<BTreeMap<String, Arc<Job>>>,
    running: Mutex<usize>,
    turn: Condvar,
    next: AtomicU64,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Jobs {
    pub fn new(root: PathBuf, local: bool, allow_exec: bool, workers: Vec<crate::worker::Remote>, secret: String, private_hooks: bool, limit: usize) -> Arc<Self> {
        let mut map = BTreeMap::new();
        for mut i in std::fs::read(root.join(".framecraft/jobs.json")).ok().and_then(|b| serde_json::from_slice::<Vec<Info>>(&b).ok()).unwrap_or_default() {
            // Finished chunks are cached, so running the same action again continues the work.
            if matches!(i.status.as_str(), "queued" | "running") { i.status = "interrupted".into(); i.error = "FrameCraft stopped before this finished. Start it again to continue.".into() }
            map.insert(i.id.clone(), Arc::new(Job { info: Mutex::new(i), cancel: AtomicBool::new(false) }));
        }
        Arc::new(Jobs { root, local, allow_exec, ready: Ready::default(), workers, secret, private_hooks, limit: limit.max(1), map: Mutex::new(map), running: Mutex::new(0), turn: Condvar::new(), next: AtomicU64::new(0) })
    }
    pub fn cx<'a>(&'a self, log: vf_media::Log<'a>, cancel: &'a AtomicBool) -> Cx<'a> {
        Cx { root: Some(self.root.clone()), local: self.local, allow_exec: self.allow_exec, log, cancel, ready: &self.ready, workers: &self.workers }
    }
    fn save(&self) {
        let v: Vec<Info> = self.list();
        let d = self.root.join(".framecraft");
        // Losing this record loses no work, so a failure only gets logged.
        let r = std::fs::create_dir_all(&d).and_then(|_| std::fs::write(d.join("jobs.tmp"), serde_json::to_vec(&v[v.len().saturating_sub(100)..]).unwrap_or_default())).and_then(|_| std::fs::rename(d.join("jobs.tmp"), d.join("jobs.json")));
        if let Err(e) = r { eprintln!("cannot record jobs: {e}") }
    }
    pub fn list(&self) -> Vec<Info> {
        let mut v: Vec<Info> = self.map.lock().unwrap().values().map(|j| j.info.lock().unwrap().clone()).collect();
        v.sort_by_key(|i| (i.created, i.id.clone()));
        v
    }
    pub fn get(&self, id: &str) -> Option<Info> {
        self.map.lock().unwrap().get(id).map(|j| j.info.lock().unwrap().clone())
    }
    pub fn cancel(&self, id: &str) -> bool {
        self.map.lock().unwrap().get(id).map(|j| j.cancel.store(true, Ordering::Relaxed)).is_some()
    }
    pub fn start(self: &Arc<Self>, a: &'static Action, args: Value, hook: Option<String>) -> Result<Info> {
        if a.local && !self.local { bail!("{} is only available on the computer that runs FrameCraft", a.name) }
        if let Some(h) = &hook { target(h, self.private_hooks)?; }
        if self.list().iter().filter(|i| i.status == "queued").count() >= 200 { bail!("too many jobs are waiting") }
        let id = format!("{:x}-{:x}", now(), self.next.fetch_add(1, Ordering::Relaxed));
        let info = Info { id: id.clone(), action: a.name.into(), project: args["project"].as_str().unwrap_or_default().into(), status: "queued".into(), created: now(), ..Default::default() };
        let j = Arc::new(Job { info: Mutex::new(info.clone()), cancel: AtomicBool::new(false) });
        {
            let mut m = self.map.lock().unwrap();
            m.insert(id, j.clone());
            while m.len() > 300 { let Some(k) = m.iter().find(|(_, j)| j.info.lock().unwrap().finished.is_some()).map(|x| x.0.clone()) else { break }; m.remove(&k); }
        }
        let me = self.clone();
        std::thread::spawn(move || {
            let mut n = me.running.lock().unwrap();
            while *n >= me.limit && !j.cancel.load(Ordering::Relaxed) { n = me.turn.wait_timeout(n, Duration::from_millis(500)).unwrap().0 }
            *n += 1;
            drop(n);
            { let mut i = j.info.lock().unwrap(); i.status = "running".into(); i.started = Some(now()) }
            me.save();
            let log = |e: Event| { let mut i = j.info.lock().unwrap(); match e {
                Event::Stage { message } => i.stage = message,
                Event::Progress { done, total, .. } => { i.done = i.done.max(done); if i.total != total { i.done = done; i.total = total } }
                Event::Warning { message } => if i.warnings.len() < 100 { i.warnings.push(message) },
            } };
            let r = if j.cancel.load(Ordering::Relaxed) { Err(anyhow::anyhow!("cancelled")) } else {
                // A crash in one job must not take the server down.
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| a.call(&me.cx(&log, &j.cancel), args))).unwrap_or_else(|p| Err(anyhow::anyhow!("internal error: {}", p.downcast_ref::<String>().cloned().or(p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default())))
            };
            let done = {
                let mut i = j.info.lock().unwrap();
                i.finished = Some(now());
                match r {
                    Ok(o) => { i.status = "done".into(); if let Some(p) = o.value["project"].as_str() { i.project = p.into() } i.result = o.value }
                    Err(e) => { i.status = if j.cancel.load(Ordering::Relaxed) { "cancelled" } else { "failed" }.into(); i.error = format!("{e:#}") }
                }
                i.clone()
            };
            *me.running.lock().unwrap() -= 1;
            me.turn.notify_all();
            me.save();
            eprintln!("{}", json!({"time": now(), "job": done.id, "action": done.action, "project": done.project, "status": done.status, "seconds": done.finished.unwrap_or(0) - done.started.unwrap_or(0), "error": done.error}));
            if let Some(h) = hook { me.notify(&h, &done) }
        });
        Ok(info)
    }
    /// Waits until the job ends or the time is up.
    pub fn wait(&self, id: &str, limit: Duration) -> Option<Info> {
        let t = std::time::Instant::now();
        loop {
            let i = self.get(id)?;
            if i.finished.is_some() || i.status == "interrupted" || t.elapsed() >= limit { return Some(i) }
            std::thread::sleep(Duration::from_millis(60));
        }
    }
    fn notify(&self, url: &str, i: &Info) {
        let body = serde_json::to_vec(i).unwrap_or_default();
        let mut m = Hmac::<sha2::Sha256>::new_from_slice(self.secret.as_bytes()).expect("any key length works");
        m.update(&body);
        let sig: String = m.finalize().into_bytes().iter().map(|b| format!("{b:02x}")).collect();
        let a: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(15))).max_redirects(0).build().into();
        for n in 0..4 {
            // Checked again here because the name may resolve differently now.
            let r = target(url, self.private_hooks).and_then(|_| Ok(a.post(url).header("Content-Type", "application/json").header("X-FrameCraft-Signature", format!("sha256={sig}")).send(&body[..])?));
            match r { Ok(_) => return, Err(e) => eprintln!("webhook for job {}: {e:#}", i.id) }
            std::thread::sleep(Duration::from_secs(1 << (2 * n)));
        }
    }
}

/// Refuses webhook addresses inside the private network, so a request cannot use the server to reach it.
fn target(url: &str, private: bool) -> Result<()> {
    let rest = url.strip_prefix("https://").map(|r| (r, 443)).or(url.strip_prefix("http://").map(|r| (r, 80))).context("a webhook must be an http or https address")?;
    let host = rest.0.split(['/', '?', '#']).next().unwrap_or_default();
    if host.contains('@') || host.is_empty() { bail!("bad webhook address") }
    if private { return Ok(()) }
    let host = if host.rsplit(']').next().unwrap_or(host).contains(':') { host.to_string() } else { format!("{host}:{}", rest.1) };
    let v: Vec<_> = host.to_socket_addrs().with_context(|| format!("cannot find {host}"))?.collect();
    if v.is_empty() || v.iter().any(|a| !public(a.ip())) { bail!("webhooks may not point into a private network; start the server with --allow-private-webhooks to permit it") }
    Ok(())
}
fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => { let o = a.octets(); !(a.is_loopback() || a.is_private() || a.is_link_local() || a.is_unspecified() || a.is_broadcast() || a.is_multicast() || a.is_documentation() || o[0] == 0 || (o[0] == 100 && (64..128).contains(&o[1])) || (o[0] == 198 && (18..20).contains(&o[1])) || o[0] >= 240) }
        IpAddr::V6(a) => { if let Some(v) = a.to_ipv4_mapped().or(a.to_ipv4()) { return public(v.into()) } let s = a.segments(); !(a.is_loopback() || a.is_unspecified() || a.is_multicast() || (s[0] & 0xfe00) == 0xfc00 || (s[0] & 0xffc0) == 0xfe80 || (s[0] == 0x64 && s[1] == 0xff9b) || s[0] == 0x2002) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn webhooks_stay_out_of_private_networks() {
        for u in ["http://127.0.0.1/x", "http://10.1.2.3:80/", "http://169.254.169.254/latest", "http://[::1]/", "http://[::ffff:192.168.0.1]/", "http://0.0.0.0/", "ftp://example.com", "http://u@8.8.8.8/"] { assert!(target(u, false).is_err(), "{u}") }
        assert!(target("http://8.8.8.8/hook", false).is_ok());
        assert!(target("http://127.0.0.1:9/x", true).is_ok());
    }
}
