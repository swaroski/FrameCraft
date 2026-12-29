//! Small arithmetic language for procedural motion. No I/O and no loops, so it is safe on untrusted projects.
use anyhow::{bail, Result};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

#[derive(Debug, Clone)]
pub enum Ast {
    Num(f64),
    Str(String),
    Var(String),
    Un(char, Box<Ast>),
    Bin(&'static str, Box<Ast>, Box<Ast>),
    Tern(Box<Ast>, Box<Ast>, Box<Ast>),
    Call(String, Vec<Ast>),
}

pub trait Env {
    fn var(&self, name: &str) -> Option<f64>;
    fn audio(&self, track: &str, band: &str) -> f64;
    fn seed(&self) -> u64;
}

struct P<'a> {
    s: &'a [u8],
    i: usize,
    depth: usize,
}

const OPS: [&[&str]; 6] = [&["||"], &["&&"], &["<=", ">=", "==", "!=", "<", ">"], &["+", "-"], &["*", "/", "%"], &["^"]];

impl P<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn eat(&mut self, t: &str) -> bool {
        self.ws();
        let hit = self.s[self.i..].starts_with(t.as_bytes());
        if hit {
            self.i += t.len();
        }
        hit
    }
    fn tern(&mut self) -> Result<Ast> {
        self.depth += 1;
        if self.depth > 64 {
            bail!("expression is nested too deeply");
        }
        let c = self.bin(0)?;
        let r = if self.eat("?") {
            let a = self.tern()?;
            if !self.eat(":") {
                bail!("expected ':' in conditional");
            }
            Ast::Tern(Box::new(c), Box::new(a), Box::new(self.tern()?))
        } else {
            c
        };
        self.depth -= 1;
        Ok(r)
    }
    fn bin(&mut self, lvl: usize) -> Result<Ast> {
        if lvl == OPS.len() {
            return self.unary();
        }
        let mut a = self.bin(lvl + 1)?;
        'o: loop {
            for op in OPS[lvl] {
                if self.eat(op) {
                    // '^' is right associative
                    let b = if *op == "^" { self.bin(lvl)? } else { self.bin(lvl + 1)? };
                    a = Ast::Bin(op, Box::new(a), Box::new(b));
                    continue 'o;
                }
            }
            return Ok(a);
        }
    }
    fn unary(&mut self) -> Result<Ast> {
        self.depth += 1;
        if self.depth > 64 {
            bail!("expression is nested too deeply");
        }
        let r = if self.eat("-") {
            // -x^2 is -(x^2)
            Ast::Un('-', Box::new(self.bin(OPS.len() - 1)?))
        } else if self.eat("!") {
            Ast::Un('!', Box::new(self.unary()?))
        } else {
            self.atom()?
        };
        self.depth -= 1;
        Ok(r)
    }
    fn atom(&mut self) -> Result<Ast> {
        self.ws();
        if self.eat("(") {
            let e = self.tern()?;
            if !self.eat(")") {
                bail!("missing ')'");
            }
            return Ok(e);
        }
        let st = self.i;
        let Some(&c) = self.s.get(st) else { bail!("unexpected end of expression") };
        if c == b'\'' || c == b'"' {
            self.i += 1;
            while self.i < self.s.len() && self.s[self.i] != c {
                self.i += 1;
            }
            if self.i >= self.s.len() {
                bail!("unterminated string");
            }
            self.i += 1;
            return Ok(Ast::Str(String::from_utf8_lossy(&self.s[st + 1..self.i - 1]).into()));
        }
        if c.is_ascii_digit() || c == b'.' {
            while self.i < self.s.len() && (self.s[self.i].is_ascii_digit() || self.s[self.i] == b'.') {
                self.i += 1;
            }
            return Ok(Ast::Num(std::str::from_utf8(&self.s[st..self.i])?.parse()?));
        }
        if c.is_ascii_alphabetic() || c == b'_' {
            while self.i < self.s.len() && (self.s[self.i].is_ascii_alphanumeric() || self.s[self.i] == b'_') {
                self.i += 1;
            }
            let name = String::from_utf8_lossy(&self.s[st..self.i]).to_string();
            if self.eat("(") {
                let mut args = vec![];
                if !self.eat(")") {
                    loop {
                        args.push(self.tern()?);
                        if self.eat(")") {
                            break;
                        }
                        if !self.eat(",") {
                            bail!("expected ',' or ')' in {name}(...)");
                        }
                    }
                }
                let ok = match name.as_str() {
                    "noise" | "random" => args.len() == 1 || args.len() == 2,
                    "audio" => (1..=2).contains(&args.len()),
                    "min" | "max" | "mod" | "pow" | "step" | "atan2" | "hypot" => args.len() == 2,
                    "clamp" | "lerp" | "smoothstep" => args.len() == 3,
                    "map" => args.len() == 5,
                    "sin" | "cos" | "tan" | "abs" | "exp" | "ln" | "sqrt" | "floor" | "ceil" | "round" | "fract" | "sign" | "atan" | "tanh" | "gauss" => args.len() == 1,
                    _ => bail!("unknown function '{name}'"),
                };
                if !ok {
                    bail!("wrong number of arguments for {name}()");
                }
                return Ok(Ast::Call(name, args));
            }
            return Ok(Ast::Var(name));
        }
        bail!("unexpected '{}'", c as char)
    }
}

pub fn parse(s: &str) -> Result<Ast> {
    if s.len() > 2000 {
        bail!("expression is too long");
    }
    let mut p = P { s: s.as_bytes(), i: 0, depth: 0 };
    let a = p.tern()?;
    p.ws();
    if p.i != p.s.len() {
        bail!("unexpected trailing text at '{}'", String::from_utf8_lossy(&p.s[p.i..]));
    }
    Ok(a)
}

/// Variables an expression reads, for validation.
pub fn vars(a: &Ast, out: &mut Vec<String>) {
    match a {
        Ast::Var(v) => out.push(v.clone()),
        Ast::Un(_, x) => vars(x, out),
        Ast::Bin(_, x, y) => {
            vars(x, out);
            vars(y, out)
        }
        Ast::Tern(x, y, z) => {
            vars(x, out);
            vars(y, out);
            vars(z, out)
        }
        Ast::Call(_, v) => v.iter().for_each(|x| vars(x, out)),
        _ => {}
    }
}

pub fn eval(a: &Ast, e: &dyn Env) -> f64 {
    let b = |x: bool| if x { 1.0 } else { 0.0 };
    match a {
        Ast::Num(n) => *n,
        Ast::Str(_) => 0.0,
        Ast::Var(v) => match v.as_str() {
            "pi" => std::f64::consts::PI,
            "tau" => std::f64::consts::TAU,
            "e" => std::f64::consts::E,
            _ => e.var(v).unwrap_or(0.0),
        },
        Ast::Un('-', x) => -eval(x, e),
        Ast::Un(_, x) => b(eval(x, e) == 0.0),
        Ast::Tern(c, x, y) => {
            if eval(c, e) != 0.0 {
                eval(x, e)
            } else {
                eval(y, e)
            }
        }
        Ast::Bin(op, x, y) => {
            let (x, y) = (eval(x, e), eval(y, e));
            match *op {
                "+" => x + y,
                "-" => x - y,
                "*" => x * y,
                "/" => if y == 0.0 { 0.0 } else { x / y },
                "%" => if y == 0.0 { 0.0 } else { x.rem_euclid(y) },
                "^" => x.powf(y),
                "<" => b(x < y),
                ">" => b(x > y),
                "<=" => b(x <= y),
                ">=" => b(x >= y),
                "==" => b(x == y),
                "!=" => b(x != y),
                "&&" => b(x != 0.0 && y != 0.0),
                _ => b(x != 0.0 || y != 0.0),
            }
        }
        Ast::Call(f, a) => {
            if f == "audio" {
                let s = |i: usize| match a.get(i) {
                    Some(Ast::Str(s)) => s.as_str(),
                    _ => "level",
                };
                return e.audio(s(0), s(1));
            }
            let v = |i: usize| a.get(i).map(|x| eval(x, e)).unwrap_or(0.0);
            let x = v(0);
            match f.as_str() {
                "sin" => x.sin(),
                "cos" => x.cos(),
                "tan" => x.tan(),
                "abs" => x.abs(),
                "exp" => x.exp(),
                "ln" => x.max(1e-300).ln(),
                "sqrt" => x.max(0.0).sqrt(),
                "floor" => x.floor(),
                "ceil" => x.ceil(),
                "round" => x.round(),
                "fract" => x - x.floor(),
                "sign" => if x == 0.0 { 0.0 } else { x.signum() },
                "atan" => x.atan(),
                "tanh" => x.tanh(),
                "gauss" => (-x * x / 2.0).exp(),
                "atan2" => x.atan2(v(1)),
                "hypot" => x.hypot(v(1)),
                "min" => x.min(v(1)),
                "max" => x.max(v(1)),
                "mod" => if v(1) == 0.0 { 0.0 } else { x.rem_euclid(v(1)) },
                "pow" => x.powf(v(1)),
                "step" => b(v(1) >= x),
                "clamp" => x.max(v(1)).min(v(2)),
                "lerp" => x + (v(1) - x) * v(2),
                "smoothstep" => {
                    let k = ((v(2) - x) / (v(1) - x)).clamp(0.0, 1.0);
                    k * k * (3.0 - 2.0 * k)
                }
                "map" => v(3) + (v(4) - v(3)) * ((x - v(1)) / (v(2) - v(1))).clamp(0.0, 1.0),
                "random" => crate::rand01(e.seed(), x.to_bits(), v(1) as i64 as u64),
                "noise" => crate::noise1(e.seed() ^ (v(1) as i64 as u64), x),
                _ => 0.0,
            }
        }
    }
}

thread_local!(static CACHE: RefCell<HashMap<String, Option<Rc<Ast>>>> = RefCell::new(HashMap::new()));

pub fn eval_str(s: &str, e: &dyn Env) -> f64 {
    let ast = CACHE.with(|c| c.borrow_mut().entry(s.to_string()).or_insert_with(|| parse(s).ok().map(Rc::new)).clone());
    let v = ast.map(|a| eval(&a, e)).unwrap_or(0.0);
    if v.is_finite() { v } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct E;
    impl Env for E {
        fn var(&self, n: &str) -> Option<f64> { (n == "t").then_some(2.0) }
        fn audio(&self, _: &str, _: &str) -> f64 { 0.5 }
        fn seed(&self) -> u64 { 1 }
    }
    #[test]
    fn arithmetic_and_errors() {
        for (s, v) in [("1+2*3", 7.0), ("-t^2", -4.0), ("2^3^2", 512.0), ("t>1?10:20", 10.0), ("10-3-2", 5.0), ("clamp(t*9,0,5)", 5.0), ("audio('music')*2", 1.0), ("1/0", 0.0), ("map(1,0,2,10,20)", 15.0)] {
            assert_eq!(eval_str(s, &E), v, "{s}");
        }
        for s in ["1+", "foo(1)", "sin()", "(1", "1 2", "'x", &"(".repeat(500)] {
            assert!(parse(s).is_err(), "{s}");
        }
    }
}
