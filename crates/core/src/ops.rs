//! Edits addressed by id, such as `scenes.intro.layers.title.size`. Used by every interface.
use crate::project::{Issue, Loaded, Severity};
use anyhow::{bail, Context, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeMap, path::PathBuf};

/// One edit. Path parts are object keys, list indexes or item ids.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Op {
    /// Set a value, creating the field if needed.
    Set { path: String, value: Value },
    /// Remove a field or list item.
    Remove { path: String },
    /// Insert into a list, at the end or before `index`.
    Insert { path: String, value: Value, #[serde(default, skip_serializing_if = "Option::is_none")] index: Option<usize> },
    /// Move a list item to a new index.
    Move { path: String, index: usize },
    /// Copy a list item under a new id, directly after the original.
    Duplicate { path: String, id: String },
}

fn step<'a>(v: &'a mut Value, part: &str) -> Option<&'a mut Value> {
    match v {
        Value::Object(o) => o.get_mut(part),
        Value::Array(a) => {
            let i = a.iter().position(|x| x.get("id").and_then(Value::as_str) == Some(part)).or_else(|| part.parse().ok())?;
            a.get_mut(i)
        }
        _ => None,
    }
}

/// Finds a value by id path.
pub fn find<'a>(v: &'a mut Value, path: &str) -> Result<&'a mut Value> {
    let mut cur = v;
    for part in path.split('.').filter(|p| !p.is_empty()) {
        cur = step(cur, part).with_context(|| format!("\"{part}\" not found in path \"{path}\""))?;
    }
    Ok(cur)
}

fn item<'a>(root: &'a mut Value, path: &str) -> Result<(&'a mut Vec<Value>, usize)> {
    let (dir, last) = path.rsplit_once('.').context("path must point at a list item")?;
    let a = find(root, dir)?.as_array_mut().with_context(|| format!("\"{dir}\" is not a list"))?;
    let i = a.iter().position(|x| x.get("id").and_then(Value::as_str) == Some(last)).or_else(|| last.parse().ok()).filter(|i| *i < a.len()).with_context(|| format!("\"{last}\" not found in \"{dir}\""))?;
    Ok((a, i))
}

/// Finds an object, creating missing ones on the way, but never inside lists.
fn make<'a>(root: &'a mut Value, path: &str) -> Result<&'a mut Value> {
    let mut cur = root;
    for part in path.split('.').filter(|p| !p.is_empty()) {
        if let Value::Object(o) = cur {
            if o.get(part).is_none_or(Value::is_null) {
                o.insert(part.into(), json!({}));
            }
        }
        cur = step(cur, part).with_context(|| format!("\"{part}\" not found in path \"{path}\""))?;
    }
    Ok(cur)
}

fn apply_one(root: &mut Value, op: &Op) -> Result<()> {
    match op {
        Op::Set { path, value } => {
            let (dir, last) = path.rsplit_once('.').unwrap_or(("", path));
            let cur = make(root, dir)?;
            match cur {
                Value::Object(o) => {
                    o.insert(last.into(), value.clone());
                }
                Value::Array(_) => *step(cur, last).with_context(|| format!("\"{last}\" not found in \"{dir}\""))? = value.clone(),
                _ => bail!("\"{dir}\" cannot hold fields"),
            }
        }
        Op::Remove { path } => {
            let (dir, last) = path.rsplit_once('.').unwrap_or(("", path));
            if let Value::Object(o) = find(root, dir)? {
                o.shift_remove(last).with_context(|| format!("\"{last}\" not found in \"{dir}\""))?;
            } else {
                let (a, i) = item(root, path)?;
                a.remove(i);
            }
        }
        Op::Insert { path, value, index } => {
            let (dir, last) = path.rsplit_once('.').unwrap_or(("", path));
            if let Value::Object(o) = make(root, dir)? {
                o.entry(last).or_insert_with(|| json!([]));
            }
            let a = find(root, path)?.as_array_mut().with_context(|| format!("\"{path}\" is not a list"))?;
            if let Some(id) = value.get("id").and_then(Value::as_str) {
                if a.iter().any(|x| x.get("id").and_then(Value::as_str) == Some(id)) {
                    bail!("\"{path}\" already contains \"{id}\"");
                }
            }
            a.insert(index.unwrap_or(a.len()).min(a.len()), value.clone());
        }
        Op::Move { path, index } => {
            let (a, i) = item(root, path)?;
            let x = a.remove(i);
            a.insert((*index).min(a.len()), x);
        }
        Op::Duplicate { path, id } => {
            let (a, i) = item(root, path)?;
            if a.iter().any(|x| x.get("id").and_then(Value::as_str) == Some(id)) {
                bail!("\"{id}\" already exists");
            }
            let mut x = a[i].clone();
            x["id"] = json!(id);
            a.insert(i + 1, x);
        }
    }
    Ok(())
}

/// The first locked item that two versions of a project do not share.
pub fn broken_lock(old: &Value, new: &Value) -> Option<String> {
    fn walk(v: &Value, path: String, out: &mut BTreeMap<String, Value>) {
        match v {
            Value::Object(o) => {
                if o.get("locked") == Some(&json!(true)) { out.insert(path.clone(), v.clone()); }
                for (k, x) in o { walk(x, format!("{path}.{k}"), out) }
            }
            Value::Array(a) => for (i, x) in a.iter().enumerate() { walk(x, format!("{path}.{}", x.get("id").and_then(Value::as_str).map_or(i.to_string(), String::from)), out) },
            _ => {}
        }
    }
    // Other parts hold free-form data, where a column may happen to be called "locked".
    let all = |r: &Value| { let mut m = BTreeMap::new(); for k in ["scenes", "characters", "audio"] { walk(&r[k], k.into(), &mut m) } m };
    let now = all(new);
    all(old).into_iter().find(|(k, v)| now.get(k) != Some(v)).map(|x| x.0)
}
const LOCKED: &str = "is locked, so only a person can change it. It can be unlocked in the studio";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Revision {
    pub n: usize,
    pub label: String,
    pub unix: u64,
}

impl Loaded {
    /// Applies edits all together: if the result has new errors, nothing changes.
    pub fn edit(&mut self, ops: &[Op]) -> Result<Vec<Issue>> {
        let before: Vec<String> = self.check().into_iter().filter(|i| i.severity == Severity::Error).map(|i| i.message).collect();
        let mut next = self.clone();
        for op in ops {
            if let (true, Op::Move { path, .. }) = (self.guarded, op) {
                let (a, i) = item(&mut next.raw, path)?;
                if a[i]["locked"] == true { bail!("{path} {LOCKED}") }
            }
            apply_one(&mut next.raw, op)?;
        }
        if let Some(p) = self.guarded.then(|| broken_lock(&self.raw, &next.raw)).flatten() { bail!("{p} {LOCKED}") }
        let issues = next.check();
        if let Some(e) = issues.iter().find(|i| i.severity == Severity::Error && !before.contains(&i.message)) {
            bail!("edit rejected: {}{}", if e.path.is_empty() { String::new() } else { format!("{}: ", e.path) }, e.message);
        }
        self.raw = next.raw;
        Ok(issues)
    }

    fn hist(&self) -> PathBuf {
        self.dir.join(".video/history")
    }
    pub fn history(&self) -> Vec<Revision> {
        std::fs::read(self.hist().join("index.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    /// Saves the project and records the new state as a revision.
    pub fn commit(&self, label: &str) -> Result<usize> {
        // Also covers writing the whole file and going back to a revision.
        if self.guarded {
            if let Some(p) = Loaded::open(&self.dir).ok().and_then(|old| broken_lock(&old.raw, &self.raw)) { bail!("{p} {LOCKED}") }
        }
        let mut h = self.history();
        std::fs::create_dir_all(self.hist())?;
        // Keep the state on disk recoverable before the first tracked change.
        if h.is_empty() {
            if let Ok(old) = Loaded::open(&self.dir) {
                self.record(&mut h, "Before first change", &old.raw)?;
            }
        }
        self.record(&mut h, label, &self.raw)?;
        std::fs::write(self.hist().join("index.json"), serde_json::to_vec_pretty(&h)?)?;
        self.save()?;
        Ok(h.len())
    }
    fn record(&self, h: &mut Vec<Revision>, label: &str, raw: &Value) -> Result<()> {
        let n = h.last().map(|r| r.n + 1).unwrap_or(1);
        std::fs::write(self.hist().join(format!("{n}.json")), serde_json::to_vec(raw)?)?;
        let unix = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        h.push(Revision { n, label: label.into(), unix });
        Ok(())
    }
    /// Loads revision `n` into memory. Call `commit` to make it current.
    pub fn restore(&mut self, n: usize) -> Result<()> {
        self.raw = serde_json::from_slice(&std::fs::read(self.hist().join(format!("{n}.json"))).with_context(|| format!("no revision {n}"))?)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edits_are_atomic_and_addressed_by_id() {
        let mut l = Loaded::new(std::env::temp_dir(), json!({"scenes":[{"id":"a","duration":2,"layers":[{"id":"t","type":"text","text":"Hi"}]}]})).unwrap();
        let s = |p: &str, v: Value| Op::Set { path: p.into(), value: v };
        l.edit(&[s("scenes.a.layers.t.size", json!(50)), s("brand.colors.accent", json!("#ff0000")), Op::Duplicate { path: "scenes.a".into(), id: "b".into() }, Op::Move { path: "scenes.b".into(), index: 0 }]).unwrap();
        assert_eq!(l.raw["scenes"][0]["id"], "b");
        assert_eq!(l.raw["scenes"][1]["layers"][0]["size"], 50);
        let keep = l.raw.clone();
        assert!(l.edit(&[s("title", json!("new")), s("scenes.a.layers.t.color", json!("nocolour"))]).is_err());
        assert!(l.edit(&[s("scenes.a.layers.t.siez", json!(1))]).is_err());
        assert!(l.edit(&[Op::Remove { path: "scenes.zzz".into() }]).is_err());
        assert_eq!(l.raw, keep, "a failed edit must not change anything");
        l.edit(&[Op::Remove { path: "scenes.b.layers.t".into() }, Op::Insert { path: "scenes.b.layers".into(), value: json!({"id":"s","type":"shape"}), index: None }]).unwrap();
        assert_eq!(l.raw["scenes"][0]["layers"][0]["id"], "s");
    }
    #[test]
    fn a_guarded_project_keeps_what_is_locked() {
        let mut l = Loaded::new(std::env::temp_dir(), json!({"scenes":[{"id":"a","duration":2,"layers":[{"id":"t","type":"text","text":"Hi","locked":true},{"id":"u","type":"text","text":"Ho"}]}]})).unwrap();
        let s = |p: &str, v: Value| Op::Set { path: p.into(), value: v };
        l.guarded = true;
        for bad in [s("scenes.a.layers.t.text", json!("x")), s("scenes.a.layers.0.locked", json!(false)), s("scenes.a.layers", json!([])), Op::Remove { path: "scenes.a".into() }, Op::Move { path: "scenes.a.layers.0".into(), index: 1 }] {
            assert!(l.edit(std::slice::from_ref(&bad)).unwrap_err().to_string().contains("scenes.a.layers."), "{bad:?}");
        }
        l.edit(&[s("scenes.a.layers.u.text", json!("x")), s("scenes.a.duration", json!(3)), Op::Move { path: "scenes.a.layers.u".into(), index: 0 }]).unwrap();
        l.guarded = false;
        l.edit(&[s("scenes.a.layers.t.locked", json!(false)), s("scenes.a.layers.t.text", json!("x"))]).unwrap();
    }
}
