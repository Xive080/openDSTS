//! Condiciones y operandos del lenguaje de eventos.
//!
//! Operandos: literales (`true`, `false`, `12`, `1.5`, `"texto"`), variables
//! (`flag X` = `flags.X`, `var clave.larga`, o la clave pelada) y contadores de
//! inventario (`item ID`). Operadores: `==` `!=` `<` `>` `<=` `>=`; combinadores
//! `y`/`and`, `o`/`or`, `no`/`not` y paréntesis. Un operando solo es verdadero si su
//! valor es `true`, un número distinto de cero o un texto no vacío.
//! Una variable sin valor no es igual a nada (`==` falso, `!=` verdadero).
use crate::ScriptError;
use state::text::{quote, Tok};
use state::{valid_name, Inventory, Store, Value};
use std::cmp::Ordering;
use std::fmt;

/// Un valor en una expresión.
#[derive(Clone, Debug, PartialEq)]
pub enum Operand {
    Lit(Value),
    /// Clave completa de variable del `Store`.
    Var(String),
    /// Cantidad de un objeto del `Inventory`.
    Item(String),
}
impl Operand {
    /// Valor actual (`None` si la variable no tiene valor).
    pub fn value(&self, store: &Store, inv: &Inventory) -> Option<Value> {
        match self {
            Operand::Lit(v) => Some(v.clone()),
            Operand::Var(k) => store.get(k).cloned(),
            Operand::Item(i) => Some(Value::Int(inv.count(i))),
        }
    }
}
impl fmt::Display for Operand {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Operand::Lit(v) => write!(f, "{}", lit(v)),
            Operand::Var(k) => write!(f, "{}", key_words(k)),
            Operand::Item(i) => write!(f, "item {i}"),
        }
    }
}
/// Literal en forma canónica.
pub fn lit(v: &Value) -> String {
    match v {
        Value::Bool(b) => b.to_string(),
        Value::Int(n) => n.to_string(),
        Value::Float(x) => format!("{x:?}"),
        Value::Text(s) => quote(s),
    }
}
/// Clave de variable en forma canónica: `flag X` para `flags.X`, si no `var CLAVE`.
pub fn key_words(k: &str) -> String {
    match k.strip_prefix("flags.") {
        Some(n) if !n.is_empty() => format!("flag {n}"),
        _ => format!("var {k}"),
    }
}

/// Operador de comparación.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
}
impl Op {
    pub fn symbol(self) -> &'static str {
        match self {
            Op::Eq => "==",
            Op::Ne => "!=",
            Op::Lt => "<",
            Op::Gt => ">",
            Op::Le => "<=",
            Op::Ge => ">=",
        }
    }
    fn from_symbol(s: &str) -> Option<Op> {
        Some(match s {
            "==" => Op::Eq,
            "!=" => Op::Ne,
            "<" => Op::Lt,
            ">" => Op::Gt,
            "<=" => Op::Le,
            ">=" => Op::Ge,
            _ => return None,
        })
    }
}

/// Condición booleana.
#[derive(Clone, Debug, PartialEq)]
pub enum Cond {
    Or(Vec<Cond>),
    And(Vec<Cond>),
    Not(Box<Cond>),
    Cmp(Operand, Op, Operand),
    Truthy(Operand),
}

fn order(a: &Value, b: &Value) -> Option<Ordering> {
    match (a, b) {
        (Value::Int(x), Value::Int(y)) => Some(x.cmp(y)),
        (Value::Int(x), Value::Float(y)) => (*x as f64).partial_cmp(y),
        (Value::Float(x), Value::Int(y)) => x.partial_cmp(&(*y as f64)),
        (Value::Float(x), Value::Float(y)) => x.partial_cmp(y),
        (Value::Bool(x), Value::Bool(y)) => Some(x.cmp(y)),
        (Value::Text(x), Value::Text(y)) => Some(x.cmp(y)),
        _ => None,
    }
}
fn compare(a: Option<Value>, op: Op, b: Option<Value>) -> bool {
    let ord = match (&a, &b) {
        (Some(x), Some(y)) => order(x, y),
        _ => None,
    };
    match op {
        Op::Eq => ord == Some(Ordering::Equal),
        Op::Ne => ord != Some(Ordering::Equal),
        Op::Lt => ord == Some(Ordering::Less),
        Op::Gt => ord == Some(Ordering::Greater),
        Op::Le => matches!(ord, Some(Ordering::Less | Ordering::Equal)),
        Op::Ge => matches!(ord, Some(Ordering::Greater | Ordering::Equal)),
    }
}

impl Cond {
    /// Evalúa contra el estado.
    pub fn eval(&self, store: &Store, inv: &Inventory) -> bool {
        match self {
            Cond::Or(v) => v.iter().any(|c| c.eval(store, inv)),
            Cond::And(v) => v.iter().all(|c| c.eval(store, inv)),
            Cond::Not(c) => !c.eval(store, inv),
            Cond::Cmp(a, op, b) => compare(a.value(store, inv), *op, b.value(store, inv)),
            Cond::Truthy(o) => match o.value(store, inv) {
                Some(Value::Bool(b)) => b,
                Some(Value::Int(n)) => n != 0,
                Some(Value::Float(x)) => x != 0.0,
                Some(Value::Text(s)) => !s.is_empty(),
                None => false,
            },
        }
    }
    /// Recorre todos los operandos (para el validador).
    pub fn visit(&self, f: &mut dyn FnMut(&Operand)) {
        match self {
            Cond::Or(v) | Cond::And(v) => v.iter().for_each(|c| c.visit(f)),
            Cond::Not(c) => c.visit(f),
            Cond::Cmp(a, _, b) => {
                f(a);
                f(b)
            }
            Cond::Truthy(o) => f(o),
        }
    }
    /// Analiza una condición a partir de fichas de una línea.
    pub fn parse(toks: &[Tok], ln: usize) -> Result<Cond, ScriptError> {
        let mut p = P { t: split_parens(toks), i: 0, ln };
        if p.t.is_empty() {
            return Err(ScriptError::new(ln, "condición vacía"));
        }
        let c = p.or()?;
        if let Some(t) = p.t.get(p.i) {
            return Err(ScriptError::new(ln, format!("sobra {:?} en la condición", t.text)));
        }
        Ok(c)
    }
    fn fmt_prec(&self, f: &mut fmt::Formatter, prec: u8) -> fmt::Result {
        match self {
            Cond::Or(v) => join(f, v, " or ", 0, prec),
            Cond::And(v) => join(f, v, " and ", 1, prec),
            Cond::Not(c) => {
                write!(f, "not ")?;
                c.fmt_prec(f, 2)
            }
            Cond::Cmp(a, op, b) => write!(f, "{a} {} {b}", op.symbol()),
            Cond::Truthy(o) => write!(f, "{o}"),
        }
    }
}
fn join(f: &mut fmt::Formatter, v: &[Cond], sep: &str, mine: u8, outer: u8) -> fmt::Result {
    let paren = outer > mine && v.len() > 1;
    if paren {
        write!(f, "(")?;
    }
    for (i, c) in v.iter().enumerate() {
        if i > 0 {
            write!(f, "{sep}")?;
        }
        c.fmt_prec(f, mine + 1)?;
    }
    if paren {
        write!(f, ")")?;
    }
    Ok(())
}
impl fmt::Display for Cond {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { self.fmt_prec(f, 0) }
}

fn split_parens(toks: &[Tok]) -> Vec<Tok> {
    let mut o = Vec::new();
    let t = |s: &str| Tok { text: s.to_string(), quoted: false };
    for k in toks {
        if k.quoted {
            o.push(k.clone());
            continue;
        }
        let mut s = k.text.as_str();
        while let Some(r) = s.strip_prefix('(') {
            o.push(t("("));
            s = r;
        }
        let mut trail = 0;
        while let Some(r) = s.strip_suffix(')') {
            trail += 1;
            s = r;
        }
        if !s.is_empty() {
            o.push(t(s));
        }
        for _ in 0..trail {
            o.push(t(")"));
        }
    }
    o
}

fn is_kw(t: &Tok, words: &[&str]) -> bool { !t.quoted && words.contains(&t.text.as_str()) }
const RESERVED: &[&str] = &["and", "or", "not", "y", "o", "no", "if", "(", ")"];

struct P {
    t: Vec<Tok>,
    i: usize,
    ln: usize,
}
impl P {
    fn peek_kw(&self, w: &[&str]) -> bool { self.t.get(self.i).is_some_and(|t| is_kw(t, w)) }
    fn or(&mut self) -> Result<Cond, ScriptError> {
        let first = self.and()?;
        if !self.peek_kw(&["or", "o"]) {
            return Ok(first);
        }
        let mut v = vec![first];
        while self.peek_kw(&["or", "o"]) {
            self.i += 1;
            v.push(self.and()?);
        }
        Ok(Cond::Or(v))
    }
    fn and(&mut self) -> Result<Cond, ScriptError> {
        let first = self.not()?;
        if !self.peek_kw(&["and", "y"]) {
            return Ok(first);
        }
        let mut v = vec![first];
        while self.peek_kw(&["and", "y"]) {
            self.i += 1;
            v.push(self.not()?);
        }
        Ok(Cond::And(v))
    }
    fn not(&mut self) -> Result<Cond, ScriptError> {
        if self.peek_kw(&["not", "no"]) {
            self.i += 1;
            return Ok(Cond::Not(Box::new(self.not()?)));
        }
        if self.peek_kw(&["("]) {
            self.i += 1;
            let c = self.or()?;
            if !self.peek_kw(&[")"]) {
                return Err(ScriptError::new(self.ln, "falta ')' en la condición"));
            }
            self.i += 1;
            return Ok(c);
        }
        let a = operand(&self.t, &mut self.i, self.ln)?;
        if let Some(op) = self.t.get(self.i).filter(|t| !t.quoted).and_then(|t| Op::from_symbol(&t.text)) {
            self.i += 1;
            let b = operand(&self.t, &mut self.i, self.ln)?;
            return Ok(Cond::Cmp(a, op, b));
        }
        Ok(Cond::Truthy(a))
    }
}

fn numeric_like(s: &str) -> bool {
    let mut c = s.chars();
    match c.next() {
        Some(d) if d.is_ascii_digit() => true,
        Some('-' | '+' | '.') => c.next().is_some_and(|d| d.is_ascii_digit() || d == '.'),
        _ => false,
    }
}

/// Lee un operando en `t[*i]` (y su nombre si es `flag`/`var`/`item`).
pub(crate) fn operand(t: &[Tok], i: &mut usize, ln: usize) -> Result<Operand, ScriptError> {
    let err = |m: String| ScriptError::new(ln, m);
    let tok = t.get(*i).ok_or_else(|| err("falta un operando".into()))?;
    *i += 1;
    if tok.quoted {
        return Ok(Operand::Lit(Value::Text(tok.text.clone())));
    }
    let s = tok.text.as_str();
    match s {
        "true" => return Ok(Operand::Lit(Value::Bool(true))),
        "false" => return Ok(Operand::Lit(Value::Bool(false))),
        "flag" | "var" | "item" => {
            let n = t.get(*i).filter(|n| !n.quoted).ok_or_else(|| err(format!("tras '{s}' falta el nombre")))?;
            *i += 1;
            if !valid_name(&n.text) {
                return Err(err(format!("nombre no válido: {:?}", n.text)));
            }
            return Ok(match s {
                "flag" => Operand::Var(format!("flags.{}", n.text)),
                "var" => Operand::Var(n.text.clone()),
                _ => Operand::Item(n.text.clone()),
            });
        }
        _ => {}
    }
    if numeric_like(s) {
        if let Ok(n) = s.parse::<i64>() {
            return Ok(Operand::Lit(Value::Int(n)));
        }
        return match s.parse::<f64>() {
            Ok(x) if x.is_finite() => Ok(Operand::Lit(Value::Float(x))),
            _ => Err(err(format!("número no válido: {s}"))),
        };
    }
    if RESERVED.contains(&s) || !valid_name(s) {
        return Err(err(format!("se esperaba un operando y llegó {s:?}")));
    }
    Ok(Operand::Var(s.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use state::text::tokens;
    fn c(s: &str) -> Cond { Cond::parse(&tokens(s, 1).unwrap(), 1).unwrap() }
    fn world() -> (Store, Inventory) {
        let mut s = Store::new();
        s.set_bool("flags.a", true).unwrap();
        s.set_bool("flags.b", false).unwrap();
        s.set_int("oro", 50).unwrap();
        s.set_float("vel", 1.5).unwrap();
        s.set_text("zona", "norte").unwrap();
        let mut i = Inventory::new();
        i.add("llave", 2).unwrap();
        (s, i)
    }
    #[test]
    fn comparaciones() {
        let (s, i) = world();
        let t = |x: &str| c(x).eval(&s, &i);
        assert!(t("flag a == true") && t("flag b == false") && t("flag a != flag b"));
        assert!(t("oro > 10") && t("oro >= 50") && t("oro <= 50") && !t("oro < 50"));
        assert!(t("oro > vel") && t("vel < 2") && t("vel == 1.5"));
        assert!(t("zona == \"norte\"") && t("zona < \"sur\""));
        assert!(t("item llave == 2") && t("item otra == 0"));
        assert!(t("flag a") && !t("flag b") && t("oro") && t("zona"));
        assert!(!t("fantasma == 0") && t("fantasma != 0") && !t("fantasma"));
        assert!(!t("zona == 3") && t("zona != 3"));
    }
    #[test]
    fn logica_y_precedencia() {
        let (s, i) = world();
        let t = |x: &str| c(x).eval(&s, &i);
        assert!(t("flag a y no flag b"));
        assert!(t("flag b o flag a"));
        assert!(t("flag b or flag a and oro > 1"));
        assert!(!t("(flag b or flag a) and oro > 100"));
        assert!(t("not (flag b)"));
    }
    #[test]
    fn forma_canonica_estable() {
        for src in ["flag a == true y (flag b o item llave >= 2)", "no (a o b) y c", "var x.y != \"hola mundo\" o 3 < 4.5", "((a))"] {
            let t1 = c(src).to_string();
            assert_eq!(c(&t1).to_string(), t1, "{src}");
        }
        assert_eq!(c("flag a y (flag b o flag c)").to_string(), "flag a and (flag b or flag c)");
    }
    #[test]
    fn errores() {
        let e = |x: &str| Cond::parse(&tokens(x, 7).unwrap(), 7).unwrap_err();
        assert_eq!(e("a ==").line, 7);
        assert!(e("(a").msg.contains("')'"));
        assert!(e("a b").msg.contains("sobra"));
        assert!(e("1e999 == 1").msg.contains("número"));
        assert!(e("").msg.contains("vacía"));
    }
}
