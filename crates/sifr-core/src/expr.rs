//! The expression language.
//!
//! Small and pure: number literals, vectors (`[a, a^2]`), `+ - * / ^`,
//! unary minus, indexing (`v[0]`), built-in functions (`sin(x)`), the
//! constants `pi` and `tau`, and references to params (`a`) and node
//! properties (`dot.pos`). No assignment, loops or I/O.
//!
//! Precedence, loosest first: `+ -`, then `* /`, then unary `-`, then `^`
//! (right-associative), then indexing. So `-x^2` is `-(x^2)` and `2^3^2` is
//! `2^(3^2)`. A function call and a node reference are told apart by what
//! follows the name, so a node may be called `dot` even though `dot(u, v)`
//! is a function.

use std::collections::BTreeMap;
use std::fmt;

use crate::document::Value;
use crate::error::EvalError;

/// A parsed expression.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Num(f64),
    /// A param, a bound variable (such as a plot's `x`) or a constant.
    Var(String),
    /// A property of another node.
    Prop {
        node: String,
        prop: String,
    },
    Vector(Vec<Expr>),
    Neg(Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
    /// Another node's function prop, called: `parabola.fn(2)`.
    Apply {
        node: String,
        prop: String,
        args: Vec<Expr>,
    },
    Index(Box<Expr>, Box<Expr>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
}

impl BinOp {
    fn verb(self) -> &'static str {
        match self {
            BinOp::Add => "add",
            BinOp::Sub => "subtract",
            BinOp::Mul => "multiply",
            BinOp::Div => "divide",
            BinOp::Pow => "raise",
        }
    }
}

/// Something an expression reads from outside itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Name<'a> {
    Var(&'a str),
    Prop {
        node: &'a str,
        prop: &'a str,
    },
    /// A node's function prop, called (`parabola.fn(2)`).
    Call {
        node: &'a str,
        prop: &'a str,
    },
}

impl fmt::Display for Name<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Name::Var(v) => f.write_str(v),
            Name::Prop { node, prop } => write!(f, "{node}.{prop}"),
            Name::Call { node, prop } => write!(f, "{node}.{prop}(...)"),
        }
    }
}

/// The static type of an expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ty {
    Number,
    Vector(usize),
}

impl Ty {
    pub fn name(self) -> String {
        match self {
            Ty::Number => "number".into(),
            Ty::Vector(n) => format!("vec{n}"),
        }
    }

    pub fn of(value: &Value) -> Option<Ty> {
        match value {
            Value::Number(_) => Some(Ty::Number),
            Value::Vector(v) => Some(Ty::Vector(v.len())),
            _ => None,
        }
    }
}

/// Built-in constants. Param ids may not use these names.
pub const CONSTANTS: &[(&str, f64)] =
    &[("pi", std::f64::consts::PI), ("tau", std::f64::consts::TAU)];

pub fn constant(name: &str) -> Option<f64> {
    CONSTANTS.iter().find(|(n, _)| *n == name).map(|(_, v)| *v)
}

#[derive(Debug, Clone, Copy)]
enum Arity {
    Exact(usize),
    AtLeast(usize),
}

/// Built-in functions and their arities.
const FUNCTIONS: &[(&str, Arity)] = {
    use Arity::*;
    &[
        ("sin", Exact(1)),
        ("cos", Exact(1)),
        ("tan", Exact(1)),
        ("asin", Exact(1)),
        ("acos", Exact(1)),
        ("atan", Exact(1)),
        ("sinh", Exact(1)),
        ("cosh", Exact(1)),
        ("tanh", Exact(1)),
        ("sqrt", Exact(1)),
        ("cbrt", Exact(1)),
        ("abs", Exact(1)),
        ("exp", Exact(1)),
        ("ln", Exact(1)),
        ("log2", Exact(1)),
        ("log10", Exact(1)),
        ("floor", Exact(1)),
        ("ceil", Exact(1)),
        ("round", Exact(1)),
        ("sign", Exact(1)),
        ("atan2", Exact(2)),
        ("pow", Exact(2)),
        ("mod", Exact(2)),
        ("min", AtLeast(1)),
        ("max", AtLeast(1)),
        ("clamp", Exact(3)),
        ("lerp", Exact(3)),
        ("length", Exact(1)),
        ("dot", Exact(2)),
        ("normalize", Exact(1)),
        ("cross", Exact(2)),
        // Complex numbers as [re, im].
        ("cmul", Exact(2)),
        ("cdiv", Exact(2)),
        ("conj", Exact(1)),
        ("cexp", Exact(1)),
        ("cln", Exact(1)),
        ("csqrt", Exact(1)),
        ("csin", Exact(1)),
        ("ccos", Exact(1)),
        ("cpow", Exact(2)),
        ("carg", Exact(1)),
    ]
};

/// Names of all built-in functions.
pub fn functions() -> impl Iterator<Item = &'static str> {
    FUNCTIONS.iter().map(|(name, _)| *name)
}

fn check_arity(name: &str, count: usize) -> Result<(), String> {
    let Some((_, arity)) = FUNCTIONS.iter().find(|(n, _)| *n == name) else {
        return Err(format!("unknown function `{name}`"));
    };
    match *arity {
        Arity::Exact(n) if count != n => Err(format!(
            "`{name}` takes {n} argument{}, got {count}",
            if n == 1 { "" } else { "s" }
        )),
        Arity::AtLeast(n) if count < n => {
            Err(format!("`{name}` takes at least {n} argument, got {count}"))
        }
        _ => Ok(()),
    }
}

fn unary_fn(name: &str) -> Option<fn(f64) -> f64> {
    Some(match name {
        "sin" => f64::sin,
        "cos" => f64::cos,
        "tan" => f64::tan,
        "asin" => f64::asin,
        "acos" => f64::acos,
        "atan" => f64::atan,
        "sinh" => f64::sinh,
        "cosh" => f64::cosh,
        "tanh" => f64::tanh,
        "sqrt" => f64::sqrt,
        "cbrt" => f64::cbrt,
        "abs" => f64::abs,
        "exp" => f64::exp,
        "ln" => f64::ln,
        "log2" => f64::log2,
        "log10" => f64::log10,
        "floor" => f64::floor,
        "ceil" => f64::ceil,
        "round" => f64::round,
        "sign" => |x: f64| {
            if x > 0.0 {
                1.0
            } else if x < 0.0 {
                -1.0
            } else {
                0.0
            }
        },
        _ => return None,
    })
}

// ---------------------------------------------------------------- parsing

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{message} (at offset {offset})")]
pub struct ParseError {
    pub message: String,
    /// Byte offset into the source.
    pub offset: usize,
}

/// Deepest nesting the parser accepts, so hostile input cannot overflow the
/// stack.
const MAX_DEPTH: usize = 128;

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Ident(String),
    Sym(u8),
    End,
}

impl Tok {
    fn describe(&self) -> String {
        match self {
            Tok::Num(n) => format!("number `{n}`"),
            Tok::Ident(s) => format!("`{s}`"),
            Tok::Sym(c) => format!("`{}`", *c as char),
            Tok::End => "end of expression".into(),
        }
    }
}

fn lex(src: &str) -> Result<Vec<(Tok, usize)>, ParseError> {
    let bytes = src.as_bytes();
    let digit = |i: usize| bytes.get(i).is_some_and(u8::is_ascii_digit);
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        let start = i;
        if c.is_ascii_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() || (c == b'.' && digit(i + 1)) {
            while digit(i) {
                i += 1;
            }
            if bytes.get(i) == Some(&b'.') && digit(i + 1) {
                i += 1;
                while digit(i) {
                    i += 1;
                }
            }
            if matches!(bytes.get(i), Some(b'e' | b'E')) {
                let mut j = i + 1;
                if matches!(bytes.get(j), Some(b'+' | b'-')) {
                    j += 1;
                }
                if digit(j) {
                    i = j;
                    while digit(i) {
                        i += 1;
                    }
                }
            }
            let n = src[start..i].parse::<f64>().map_err(|_| ParseError {
                message: format!("invalid number `{}`", &src[start..i]),
                offset: start,
            })?;
            out.push((Tok::Num(n), start));
        } else if c.is_ascii_alphabetic() || c == b'_' {
            while bytes
                .get(i)
                .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
            {
                i += 1;
            }
            out.push((Tok::Ident(src[start..i].to_owned()), start));
        } else if b"+-*/^()[],.".contains(&c) {
            out.push((Tok::Sym(c), start));
            i += 1;
        } else {
            let ch = src[i..].chars().next().unwrap_or('?');
            return Err(ParseError {
                message: format!("unexpected character `{ch}`"),
                offset: start,
            });
        }
    }
    out.push((Tok::End, bytes.len()));
    Ok(out)
}

struct Parser {
    tokens: Vec<(Tok, usize)>,
    pos: usize,
    depth: usize,
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.tokens[self.pos].0
    }

    fn offset(&self) -> usize {
        self.tokens[self.pos].1
    }

    fn bump(&mut self) -> Tok {
        let tok = self.tokens[self.pos].0.clone();
        if tok != Tok::End {
            self.pos += 1;
        }
        tok
    }

    fn error<T>(&self, message: impl Into<String>) -> Result<T, ParseError> {
        Err(ParseError {
            message: message.into(),
            offset: self.offset(),
        })
    }

    fn eat(&mut self, sym: u8) -> bool {
        if *self.peek() == Tok::Sym(sym) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, sym: u8) -> Result<(), ParseError> {
        if self.eat(sym) {
            Ok(())
        } else {
            self.error(format!(
                "expected `{}`, found {}",
                sym as char,
                self.peek().describe()
            ))
        }
    }

    fn nested<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<T, ParseError>,
    ) -> Result<T, ParseError> {
        if self.depth >= MAX_DEPTH {
            return self.error("expression is nested too deeply");
        }
        self.depth += 1;
        let result = f(self);
        self.depth -= 1;
        result
    }

    fn expr(&mut self) -> Result<Expr, ParseError> {
        self.nested(Self::additive)
    }

    fn additive(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.multiplicative()?;
        loop {
            let op = if self.eat(b'+') {
                BinOp::Add
            } else if self.eat(b'-') {
                BinOp::Sub
            } else {
                return Ok(lhs);
            };
            let rhs = self.multiplicative()?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
    }

    fn multiplicative(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.unary()?;
        loop {
            let op = if self.eat(b'*') {
                BinOp::Mul
            } else if self.eat(b'/') {
                BinOp::Div
            } else {
                return Ok(lhs);
            };
            let rhs = self.unary()?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
    }

    fn unary(&mut self) -> Result<Expr, ParseError> {
        if self.eat(b'-') {
            let inner = self.nested(Self::unary)?;
            Ok(Expr::Neg(Box::new(inner)))
        } else if self.eat(b'+') {
            self.nested(Self::unary)
        } else {
            self.power()
        }
    }

    fn power(&mut self) -> Result<Expr, ParseError> {
        let base = self.postfix()?;
        if self.eat(b'^') {
            // The exponent may itself be negated or raised: 2^-1, 2^3^2.
            let exponent = self.nested(Self::unary)?;
            Ok(Expr::Binary(BinOp::Pow, Box::new(base), Box::new(exponent)))
        } else {
            Ok(base)
        }
    }

    fn postfix(&mut self) -> Result<Expr, ParseError> {
        let mut expr = self.primary()?;
        while self.eat(b'[') {
            let index = self.expr()?;
            self.expect(b']')?;
            expr = Expr::Index(Box::new(expr), Box::new(index));
        }
        Ok(expr)
    }

    fn primary(&mut self) -> Result<Expr, ParseError> {
        let offset = self.offset();
        match self.bump() {
            Tok::Num(n) => Ok(Expr::Num(n)),
            Tok::Ident(name) => {
                if self.eat(b'(') {
                    let args = self.list(b')')?;
                    check_arity(&name, args.len())
                        .map_err(|message| ParseError { message, offset })?;
                    Ok(Expr::Call(name, args))
                } else if self.eat(b'.') {
                    match self.bump() {
                        Tok::Ident(prop) if self.eat(b'(') => {
                            let args = self.list(b')')?;
                            Ok(Expr::Apply {
                                node: name,
                                prop,
                                args,
                            })
                        }
                        Tok::Ident(prop) => Ok(Expr::Prop { node: name, prop }),
                        other => self.error(format!(
                            "expected a property name after `{name}.`, found {}",
                            other.describe()
                        )),
                    }
                } else {
                    Ok(Expr::Var(name))
                }
            }
            Tok::Sym(b'(') => {
                let inner = self.expr()?;
                self.expect(b')')?;
                Ok(inner)
            }
            Tok::Sym(b'[') => {
                let items = self.list(b']')?;
                if items.is_empty() {
                    return Err(ParseError {
                        message: "empty vector".into(),
                        offset,
                    });
                }
                Ok(Expr::Vector(items))
            }
            other => Err(ParseError {
                message: format!("expected a value, found {}", other.describe()),
                offset,
            }),
        }
    }

    /// Comma-separated expressions up to the closing symbol.
    fn list(&mut self, close: u8) -> Result<Vec<Expr>, ParseError> {
        let mut items = Vec::new();
        if self.eat(close) {
            return Ok(items);
        }
        loop {
            items.push(self.expr()?);
            if self.eat(close) {
                return Ok(items);
            }
            self.expect(b',')?;
        }
    }
}

/// Parse an expression.
pub fn parse(src: &str) -> Result<Expr, ParseError> {
    let mut parser = Parser {
        tokens: lex(src)?,
        pos: 0,
        depth: 0,
    };
    let expr = parser.expr()?;
    if *parser.peek() != Tok::End {
        return parser.error(format!("unexpected {}", parser.peek().describe()));
    }
    Ok(expr)
}

// ------------------------------------------------------ analysis and typing

impl Expr {
    /// Everything this expression reads, in order of first appearance,
    /// excluding constants.
    pub fn names(&self) -> Vec<Name<'_>> {
        let mut out = Vec::new();
        self.collect_names(&mut out);
        out
    }

    fn collect_names<'e>(&'e self, out: &mut Vec<Name<'e>>) {
        let mut push = |name: Name<'e>| {
            if !out.contains(&name) {
                out.push(name);
            }
        };
        match self {
            Expr::Num(_) => {}
            Expr::Var(v) => {
                if constant(v).is_none() {
                    push(Name::Var(v));
                }
            }
            Expr::Prop { node, prop } => push(Name::Prop { node, prop }),
            Expr::Neg(e) => e.collect_names(out),
            Expr::Binary(_, a, b) | Expr::Index(a, b) => {
                a.collect_names(out);
                b.collect_names(out);
            }
            Expr::Vector(items) | Expr::Call(_, items) => {
                for item in items {
                    item.collect_names(out);
                }
            }
            Expr::Apply { node, prop, args } => {
                push(Name::Call { node, prop });
                for arg in args {
                    arg.collect_names(out);
                }
            }
        }
    }

    /// Every call of another node's function: `(node, prop, argument
    /// count)`, for checking against the function's variables.
    pub fn calls(&self) -> Vec<(&str, &str, usize)> {
        let mut out = Vec::new();
        self.collect_calls(&mut out);
        out
    }

    fn collect_calls<'e>(&'e self, out: &mut Vec<(&'e str, &'e str, usize)>) {
        match self {
            Expr::Num(_) | Expr::Var(_) | Expr::Prop { .. } => {}
            Expr::Neg(e) => e.collect_calls(out),
            Expr::Binary(_, a, b) | Expr::Index(a, b) => {
                a.collect_calls(out);
                b.collect_calls(out);
            }
            Expr::Vector(items) | Expr::Call(_, items) => {
                for item in items {
                    item.collect_calls(out);
                }
            }
            Expr::Apply { node, prop, args } => {
                out.push((node, prop, args.len()));
                for arg in args {
                    arg.collect_calls(out);
                }
            }
        }
    }

    /// The static type of the expression, given the types of the names it
    /// reads. Errors are human-readable messages.
    pub fn infer(
        &self,
        types: &mut dyn FnMut(Name<'_>) -> Result<Ty, String>,
    ) -> Result<Ty, String> {
        match self {
            Expr::Num(_) => Ok(Ty::Number),
            Expr::Var(v) => match constant(v) {
                Some(_) => Ok(Ty::Number),
                None => types(Name::Var(v)),
            },
            Expr::Prop { node, prop } => types(Name::Prop { node, prop }),
            Expr::Apply { node, prop, args } => {
                for arg in args {
                    let ty = arg.infer(types)?;
                    if ty != Ty::Number {
                        return Err(format!(
                            "`{node}.{prop}(...)` takes numbers, found {}",
                            ty.name()
                        ));
                    }
                }
                types(Name::Call { node, prop })
            }
            Expr::Vector(items) => {
                for item in items {
                    let ty = item.infer(types)?;
                    if ty != Ty::Number {
                        return Err(format!(
                            "vector elements must be numbers, found {}",
                            ty.name()
                        ));
                    }
                }
                Ok(Ty::Vector(items.len()))
            }
            Expr::Neg(e) => e.infer(types),
            Expr::Binary(op, a, b) => {
                let (a, b) = (a.infer(types)?, b.infer(types)?);
                infer_binary(*op, a, b)
            }
            Expr::Call(name, args) => {
                let args = args
                    .iter()
                    .map(|a| a.infer(types))
                    .collect::<Result<Vec<_>, _>>()?;
                infer_call(name, &args)
            }
            Expr::Index(base, index) => {
                let Ty::Vector(n) = base.infer(types)? else {
                    return Err("only vectors can be indexed".into());
                };
                if index.infer(types)? != Ty::Number {
                    return Err("vector index must be a number".into());
                }
                if let Expr::Num(i) = **index
                    && (i.fract() != 0.0 || i < 0.0 || i >= n as f64)
                {
                    return Err(format!("index {i} is out of range for vec{n}"));
                }
                Ok(Ty::Number)
            }
        }
    }
}

fn infer_binary(op: BinOp, a: Ty, b: Ty) -> Result<Ty, String> {
    use BinOp::*;
    match (op, a, b) {
        (_, Ty::Number, Ty::Number) => Ok(Ty::Number),
        (Add | Sub, Ty::Vector(n), Ty::Vector(m)) if n == m => Ok(Ty::Vector(n)),
        (Mul, Ty::Number, Ty::Vector(n)) | (Mul, Ty::Vector(n), Ty::Number) => Ok(Ty::Vector(n)),
        (Div, Ty::Vector(n), Ty::Number) => Ok(Ty::Vector(n)),
        _ => Err(format!(
            "cannot {} {} and {}",
            op.verb(),
            a.name(),
            b.name()
        )),
    }
}

fn infer_call(name: &str, args: &[Ty]) -> Result<Ty, String> {
    check_arity(name, args.len())?;
    let all_numbers = || {
        if args.iter().all(|a| *a == Ty::Number) {
            Ok(Ty::Number)
        } else {
            Err(format!("`{name}` takes numbers"))
        }
    };
    match name {
        "lerp" => match args {
            [a, b, Ty::Number] if a == b => Ok(*a),
            _ => Err("`lerp(a, b, t)` needs a and b of the same type and a number t".into()),
        },
        "length" => match args {
            [Ty::Vector(_)] => Ok(Ty::Number),
            _ => Err("`length` takes a vector".into()),
        },
        "normalize" => match args {
            [Ty::Vector(n)] => Ok(Ty::Vector(*n)),
            _ => Err("`normalize` takes a vector".into()),
        },
        "dot" => match args {
            [Ty::Vector(n), Ty::Vector(m)] if n == m => Ok(Ty::Number),
            _ => Err("`dot` takes two vectors of the same dimension".into()),
        },
        "cross" => match args {
            [Ty::Vector(3), Ty::Vector(3)] => Ok(Ty::Vector(3)),
            _ => Err("`cross` takes two 3D vectors, written [x, y, z]".into()),
        },
        // Complex numbers are [re, im] vectors.
        "cmul" | "cdiv" => match args {
            [Ty::Vector(2), Ty::Vector(2)] => Ok(Ty::Vector(2)),
            _ => Err(format!(
                "`{name}` takes two complex numbers, written [re, im]"
            )),
        },
        "cpow" => match args {
            [Ty::Vector(2), Ty::Vector(2) | Ty::Number] => Ok(Ty::Vector(2)),
            _ => Err(
                "`cpow(z, w)` takes a complex number [re, im] and a number or a complex number"
                    .into(),
            ),
        },
        "conj" | "cexp" | "cln" | "csqrt" | "csin" | "ccos" => match args {
            [Ty::Vector(2)] => Ok(Ty::Vector(2)),
            _ => Err(format!("`{name}` takes a complex number, written [re, im]")),
        },
        "carg" => match args {
            [Ty::Vector(2)] => Ok(Ty::Number),
            _ => Err("`carg` takes a complex number, written [re, im]".into()),
        },
        _ => all_numbers(),
    }
}

// ------------------------------------------------------------- evaluation

/// Where an expression's names get their values.
pub trait Scope {
    fn get(&mut self, name: Name<'_>) -> Result<Value, EvalError>;

    /// Call node `node`'s function prop `prop` with `args`.
    fn call(&mut self, node: &str, prop: &str, args: &[f64]) -> Result<Value, EvalError> {
        let _ = args;
        Err(EvalError::new(format!(
            "`{node}.{prop}(...)` cannot be called here"
        )))
    }
}

/// A fixed set of values keyed by name (`"a"`, `"dot.pos"`).
impl Scope for BTreeMap<String, Value> {
    fn get(&mut self, name: Name<'_>) -> Result<Value, EvalError> {
        BTreeMap::get(self, &name.to_string())
            .cloned()
            .ok_or_else(|| EvalError::new(format!("unknown name `{name}`")))
    }
}

/// Bound variables (such as a plot's `x`) layered over another scope.
pub struct Bound<'s> {
    pub vars: &'s [String],
    pub values: &'s [f64],
    pub inner: &'s mut dyn Scope,
}

impl Scope for Bound<'_> {
    fn get(&mut self, name: Name<'_>) -> Result<Value, EvalError> {
        if let Name::Var(v) = name
            && let Some(i) = self.vars.iter().position(|b| b == v)
        {
            return Ok(Value::Number(self.values[i]));
        }
        self.inner.get(name)
    }

    fn call(&mut self, node: &str, prop: &str, args: &[f64]) -> Result<Value, EvalError> {
        self.inner.call(node, prop, args)
    }
}

fn num(v: &Value) -> Result<f64, EvalError> {
    v.as_number()
        .ok_or_else(|| EvalError::new(format!("expected number, found {}", v.type_name())))
}

fn vector(v: &Value) -> Result<&[f64], EvalError> {
    v.as_vector()
        .ok_or_else(|| EvalError::new(format!("expected vector, found {}", v.type_name())))
}

impl Expr {
    /// Evaluate against a scope. The result is a number or a vector.
    pub fn eval(&self, scope: &mut dyn Scope) -> Result<Value, EvalError> {
        Ok(match self {
            Expr::Num(n) => Value::Number(*n),
            Expr::Var(v) => match constant(v) {
                Some(c) => Value::Number(c),
                None => numeric(scope.get(Name::Var(v))?)?,
            },
            Expr::Prop { node, prop } => numeric(scope.get(Name::Prop { node, prop })?)?,
            Expr::Apply { node, prop, args } => {
                let args = args
                    .iter()
                    .map(|a| num(&a.eval(scope)?))
                    .collect::<Result<Vec<_>, _>>()?;
                numeric(scope.call(node, prop, &args)?)?
            }
            Expr::Vector(items) => Value::Vector(
                items
                    .iter()
                    .map(|item| num(&item.eval(scope)?))
                    .collect::<Result<_, _>>()?,
            ),
            Expr::Neg(e) => match e.eval(scope)? {
                Value::Number(n) => Value::Number(-n),
                Value::Vector(v) => Value::Vector(v.iter().map(|x| -x).collect()),
                other => {
                    return Err(EvalError::new(format!(
                        "cannot negate {}",
                        other.type_name()
                    )));
                }
            },
            Expr::Binary(op, a, b) => {
                let (a, b) = (a.eval(scope)?, b.eval(scope)?);
                eval_binary(*op, a, b)?
            }
            Expr::Call(name, args) => {
                let args = args
                    .iter()
                    .map(|a| a.eval(scope))
                    .collect::<Result<Vec<_>, _>>()?;
                eval_call(name, &args)?
            }
            Expr::Index(base, index) => {
                let base = base.eval(scope)?;
                let v = vector(&base)?;
                let i = num(&index.eval(scope)?)?;
                if i.fract() != 0.0 || i < 0.0 || i >= v.len() as f64 {
                    return Err(EvalError::new(format!(
                        "index {i} is out of range for vec{}",
                        v.len()
                    )));
                }
                Value::Number(v[i as usize])
            }
        })
    }
}

/// A complex number `[re, im]`.
fn complex(v: &Value) -> Result<(f64, f64), EvalError> {
    match v {
        Value::Vector(v) if v.len() == 2 => Ok((v[0], v[1])),
        Value::Number(x) => Ok((*x, 0.0)),
        other => Err(EvalError::new(format!(
            "expected a complex number [re, im], found {}",
            other.type_name()
        ))),
    }
}

fn cmul((a, b): (f64, f64), (c, d): (f64, f64)) -> (f64, f64) {
    (a * c - b * d, a * d + b * c)
}

fn cexp((a, b): (f64, f64)) -> (f64, f64) {
    let r = a.exp();
    (r * b.cos(), r * b.sin())
}

/// The principal logarithm: imaginary part in (-pi, pi].
fn cln((a, b): (f64, f64)) -> (f64, f64) {
    (a.hypot(b).ln(), b.atan2(a))
}

/// The complex-number functions (`cmul`, `cexp`, ...); `None` for others.
fn complex_call(name: &str, args: &[Value]) -> Result<Option<Value>, EvalError> {
    let z = |(re, im): (f64, f64)| Some(Value::Vector(vec![re, im]));
    Ok(match name {
        "cmul" => z(cmul(complex(&args[0])?, complex(&args[1])?)),
        "cdiv" => {
            let ((a, b), (c, d)) = (complex(&args[0])?, complex(&args[1])?);
            let m = c * c + d * d;
            z(((a * c + b * d) / m, (b * c - a * d) / m))
        }
        "conj" => {
            let (a, b) = complex(&args[0])?;
            z((a, -b))
        }
        "cexp" => z(cexp(complex(&args[0])?)),
        "cln" => z(cln(complex(&args[0])?)),
        "csqrt" => {
            let (a, b) = complex(&args[0])?;
            let (r, t) = (a.hypot(b).sqrt(), b.atan2(a) / 2.0);
            z((r * t.cos(), r * t.sin()))
        }
        "csin" => {
            let (a, b) = complex(&args[0])?;
            z((a.sin() * b.cosh(), a.cos() * b.sinh()))
        }
        "ccos" => {
            let (a, b) = complex(&args[0])?;
            z((a.cos() * b.cosh(), -a.sin() * b.sinh()))
        }
        // z^w = exp(w ln z), with 0^w = 0.
        "cpow" => {
            let (base, w) = (complex(&args[0])?, complex(&args[1])?);
            if base == (0.0, 0.0) {
                z((0.0, 0.0))
            } else {
                z(cexp(cmul(w, cln(base))))
            }
        }
        "carg" => {
            let (a, b) = complex(&args[0])?;
            Some(Value::Number(b.atan2(a)))
        }
        _ => None,
    })
}

fn numeric(value: Value) -> Result<Value, EvalError> {
    match value {
        Value::Number(_) | Value::Vector(_) => Ok(value),
        other => Err(EvalError::new(format!(
            "expressions work on numbers and vectors, found {}",
            other.type_name()
        ))),
    }
}

fn eval_binary(op: BinOp, a: Value, b: Value) -> Result<Value, EvalError> {
    use BinOp::*;
    use Value::{Number as N, Vector as V};
    let zip = |a: &[f64], b: &[f64], f: fn(f64, f64) -> f64| -> Vec<f64> {
        a.iter().zip(b).map(|(a, b)| f(*a, *b)).collect()
    };
    Ok(match (op, &a, &b) {
        (Add, N(a), N(b)) => N(a + b),
        (Sub, N(a), N(b)) => N(a - b),
        (Mul, N(a), N(b)) => N(a * b),
        (Div, N(a), N(b)) => N(a / b),
        (Pow, N(a), N(b)) => N(a.powf(*b)),
        (Add, V(a), V(b)) if a.len() == b.len() => V(zip(a, b, |a, b| a + b)),
        (Sub, V(a), V(b)) if a.len() == b.len() => V(zip(a, b, |a, b| a - b)),
        (Mul, N(k), V(v)) | (Mul, V(v), N(k)) => V(v.iter().map(|x| x * k).collect()),
        (Div, V(v), N(k)) => V(v.iter().map(|x| x / k).collect()),
        _ => {
            return Err(EvalError::new(format!(
                "cannot {} {} and {}",
                op.verb(),
                a.type_name(),
                b.type_name()
            )));
        }
    })
}

fn eval_call(name: &str, args: &[Value]) -> Result<Value, EvalError> {
    check_arity(name, args.len()).map_err(EvalError::new)?;
    if let Some(f) = unary_fn(name) {
        return Ok(Value::Number(f(num(&args[0])?)));
    }
    if let Some(v) = complex_call(name, args)? {
        return Ok(v);
    }
    let numbers = || args.iter().map(num).collect::<Result<Vec<_>, _>>();
    Ok(Value::Number(match name {
        "atan2" => num(&args[0])?.atan2(num(&args[1])?),
        "pow" => num(&args[0])?.powf(num(&args[1])?),
        "mod" => num(&args[0])?.rem_euclid(num(&args[1])?),
        "min" => numbers()?.into_iter().fold(f64::INFINITY, f64::min),
        "max" => numbers()?.into_iter().fold(f64::NEG_INFINITY, f64::max),
        // Not f64::clamp, which panics when lo > hi.
        "clamp" => num(&args[0])?.max(num(&args[1])?).min(num(&args[2])?),
        "lerp" => {
            let t = num(&args[2])?;
            return args[0]
                .lerp(&args[1], t)
                .ok_or_else(|| EvalError::new("`lerp(a, b, t)` needs a and b of the same type"));
        }
        "length" => vector(&args[0])?.iter().map(|x| x * x).sum::<f64>().sqrt(),
        "dot" => {
            let (a, b) = (vector(&args[0])?, vector(&args[1])?);
            if a.len() != b.len() {
                return Err(EvalError::new(
                    "`dot` takes two vectors of the same dimension",
                ));
            }
            a.iter().zip(b).map(|(a, b)| a * b).sum()
        }
        "normalize" => {
            let v = vector(&args[0])?;
            let len = v.iter().map(|x| x * x).sum::<f64>().sqrt();
            return Ok(Value::Vector(v.iter().map(|x| x / len).collect()));
        }
        "cross" => {
            let (a, b) = (vector(&args[0])?, vector(&args[1])?);
            let ([ax, ay, az], [bx, by, bz]) = (a, b) else {
                return Err(EvalError::new(
                    "`cross` takes two 3D vectors, written [x, y, z]",
                ));
            };
            return Ok(Value::Vector(vec![
                ay * bz - az * by,
                az * bx - ax * bz,
                ax * by - ay * bx,
            ]));
        }
        _ => return Err(EvalError::new(format!("unknown function `{name}`"))),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval_with(src: &str, vars: &[(&str, Value)]) -> Result<Value, EvalError> {
        let mut scope: BTreeMap<String, Value> = vars
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
        parse(src).unwrap().eval(&mut scope)
    }

    fn n(src: &str) -> f64 {
        eval_with(src, &[]).unwrap().as_number().unwrap()
    }

    #[test]
    fn precedence() {
        assert_eq!(n("1 + 2 * 3"), 7.0);
        assert_eq!(n("(1 + 2) * 3"), 9.0);
        assert_eq!(n("2^3^2"), 512.0);
        assert_eq!(n("-2^2"), -4.0);
        assert_eq!(n("2^-1"), 0.5);
        assert_eq!(n("3 - -2"), 5.0);
        assert_eq!(n("2 * -3"), -6.0);
        assert_eq!(n("8 / 4 / 2"), 1.0);
        assert_eq!(n("10 - 4 - 3"), 3.0);
        assert_eq!(n("-[1, 2][1]"), -2.0);
    }

    #[test]
    fn neg_binds_looser_than_pow() {
        let x = Box::new(Expr::Var("x".into()));
        let two = Box::new(Expr::Num(2.0));
        assert_eq!(
            parse("-x^2").unwrap(),
            Expr::Neg(Box::new(Expr::Binary(BinOp::Pow, x, two)))
        );
    }

    #[test]
    fn numbers() {
        assert_eq!(n(".5"), 0.5);
        assert_eq!(n("1.25"), 1.25);
        assert_eq!(n("1e3"), 1000.0);
        assert_eq!(n("2.5E-1"), 0.25);
    }

    #[test]
    fn vectors_and_refs() {
        let v = eval_with(
            "[a, a^2] + dot.pos",
            &[
                ("a", Value::Number(3.0)),
                ("dot.pos", Value::Vector(vec![1.0, 1.0])),
            ],
        )
        .unwrap();
        assert_eq!(v, Value::Vector(vec![4.0, 10.0]));
        assert_eq!(n("2 * [1, 2][1]"), 4.0);
        assert_eq!(n("length([3, 4])"), 5.0);
        assert_eq!(n("dot([1, 2], [3, 4])"), 11.0);
        assert_eq!(n("max(1, 5, 3) + min(2, -1)"), 4.0);
        assert_eq!(n("clamp(5, 0, 1)"), 1.0);
        assert!((n("sin(pi / 2)") - 1.0).abs() < 1e-15);
    }

    #[test]
    fn names_are_collected_once() {
        let e = parse("a + dot.pos[0] * a + pi + sin(b)").unwrap();
        assert_eq!(
            e.names(),
            vec![
                Name::Var("a"),
                Name::Prop {
                    node: "dot",
                    prop: "pos"
                },
                Name::Var("b"),
            ]
        );
    }

    #[test]
    fn parse_errors() {
        for bad in [
            "",
            "1 +",
            "(1",
            "[1, 2",
            "[]",
            "foo(1)",
            "sin(1, 2)",
            "a.",
            "1 2",
            "a $ b",
            "2..3",
        ] {
            assert!(parse(bad).is_err(), "`{bad}` should not parse");
        }
        let deep = "(".repeat(1000) + "1" + &")".repeat(1000);
        assert!(parse(&deep).is_err());
        let negs = "-".repeat(1000) + "1";
        assert!(parse(&negs).is_err());
    }

    #[test]
    fn type_inference() {
        let mut types = |name: Name<'_>| match name {
            Name::Var("a") => Ok(Ty::Number),
            Name::Prop { .. } => Ok(Ty::Vector(2)),
            other => Err(format!("unknown `{other}`")),
        };
        let infer = |src: &str, types: &mut dyn FnMut(Name<'_>) -> Result<Ty, String>| {
            parse(src).unwrap().infer(types)
        };
        assert_eq!(infer("[a, a^2]", &mut types), Ok(Ty::Vector(2)));
        assert_eq!(infer("dot.pos * 2 + [1, 0]", &mut types), Ok(Ty::Vector(2)));
        assert_eq!(infer("dot.pos[1]", &mut types), Ok(Ty::Number));
        assert!(infer("dot.pos + a", &mut types).is_err());
        assert!(infer("dot.pos + [1, 2, 3]", &mut types).is_err());
        assert!(infer("dot.pos[2]", &mut types).is_err());
        assert!(infer("sin(dot.pos)", &mut types).is_err());
        assert!(infer("b", &mut types).is_err());
    }
}
