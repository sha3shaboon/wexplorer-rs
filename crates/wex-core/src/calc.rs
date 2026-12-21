//! A small calculator for the command palette: `2+3*4`, `(1+2)^3`,
//! `sqrt(2)`, `15% of 80`, `0xff + 1`, `2pi`.
//!
//! Numbers are `f64`. `^` is power (right-associative), `%` after a number
//! is a percentage (`50%` is 0.5) and `a % of b` takes that share.

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Ident(String),
    Op(char),
    Open,
    Close,
    Comma,
}

fn lex(s: &str) -> Option<Vec<Tok>> {
    let mut out = Vec::new();
    let cs: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if c.is_whitespace() || c == '_' {
            i += 1;
            continue;
        }
        if c == '0' && i + 1 < cs.len() && (cs[i + 1] == 'x' || cs[i + 1] == 'X') {
            let start = i + 2;
            let mut j = start;
            while j < cs.len() && cs[j].is_ascii_hexdigit() {
                j += 1;
            }
            let hex: String = cs[start..j].iter().collect();
            out.push(Tok::Num(u64::from_str_radix(&hex, 16).ok()? as f64));
            i = j;
            continue;
        }
        if c.is_ascii_digit() || c == '.' {
            let mut j = i;
            while j < cs.len() && (cs[j].is_ascii_digit() || cs[j] == '.') {
                j += 1;
            }
            // An exponent: 1e5, 2.5E-3.
            if j < cs.len() && (cs[j] == 'e' || cs[j] == 'E') {
                let mut k = j + 1;
                if k < cs.len() && (cs[k] == '+' || cs[k] == '-') {
                    k += 1;
                }
                if k < cs.len() && cs[k].is_ascii_digit() {
                    while k < cs.len() && cs[k].is_ascii_digit() {
                        k += 1;
                    }
                    j = k;
                }
            }
            let text: String = cs[i..j].iter().collect();
            out.push(Tok::Num(text.parse().ok()?));
            i = j;
            continue;
        }
        if c.is_alphabetic() {
            let mut j = i;
            while j < cs.len() && (cs[j].is_alphanumeric()) {
                j += 1;
            }
            out.push(Tok::Ident(cs[i..j].iter().collect::<String>().to_lowercase()));
            i = j;
            continue;
        }
        let op = match c {
            '+' | '-' | '*' | '/' | '^' | '%' | '!' => c,
            '×' => '*',
            '÷' => '/',
            '−' => '-',
            '(' | '[' => {
                out.push(Tok::Open);
                i += 1;
                continue;
            }
            ')' | ']' => {
                out.push(Tok::Close);
                i += 1;
                continue;
            }
            ',' => {
                out.push(Tok::Comma);
                i += 1;
                continue;
            }
            _ => return None,
        };
        out.push(Tok::Op(op));
        i += 1;
    }
    Some(out)
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn next(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.pos).cloned();
        self.pos += 1;
        t
    }

    /// sum := product (('+'|'-') product)*
    fn sum(&mut self) -> Option<f64> {
        let mut v = self.product()?;
        while let Some(Tok::Op(op @ ('+' | '-'))) = self.peek().cloned() {
            self.pos += 1;
            let rhs = self.product()?;
            v = if op == '+' { v + rhs } else { v - rhs };
        }
        Some(v)
    }

    /// product := unary (('*'|'/'|'%'|implicit) unary)*
    fn product(&mut self) -> Option<f64> {
        let mut v = self.unary()?;
        loop {
            match self.peek().cloned() {
                Some(Tok::Op(op @ ('*' | '/'))) => {
                    self.pos += 1;
                    let rhs = self.unary()?;
                    v = if op == '*' { v * rhs } else { v / rhs };
                }
                Some(Tok::Op('%')) => {
                    self.pos += 1;
                    let rhs = self.unary()?;
                    v %= rhs;
                }
                Some(Tok::Ident(w)) if w == "mod" => {
                    self.pos += 1;
                    let rhs = self.unary()?;
                    v %= rhs;
                }
                Some(Tok::Ident(w)) if w == "x" => {
                    self.pos += 1;
                    let rhs = self.unary()?;
                    v *= rhs;
                }
                Some(Tok::Ident(w)) if w == "of" => {
                    self.pos += 1;
                    let rhs = self.unary()?;
                    v *= rhs;
                }
                // "2pi", "3(4+1)", "2 sqrt(4)".
                Some(Tok::Open | Tok::Ident(_)) => {
                    let rhs = self.unary()?;
                    v *= rhs;
                }
                _ => return Some(v),
            }
        }
    }

    /// unary := ('-'|'+') unary | power
    fn unary(&mut self) -> Option<f64> {
        match self.peek() {
            Some(Tok::Op('-')) => {
                self.pos += 1;
                Some(-self.unary()?)
            }
            Some(Tok::Op('+')) => {
                self.pos += 1;
                self.unary()
            }
            _ => self.power(),
        }
    }

    /// power := postfix ('^' unary)?
    fn power(&mut self) -> Option<f64> {
        let base = self.postfix()?;
        if let Some(Tok::Op('^')) = self.peek() {
            self.pos += 1;
            let exp = self.unary()?;
            return Some(base.powf(exp));
        }
        Some(base)
    }

    /// postfix := atom ('!' | '%' not followed by an operand)*
    fn postfix(&mut self) -> Option<f64> {
        let mut v = self.atom()?;
        loop {
            match self.peek() {
                Some(Tok::Op('!')) => {
                    self.pos += 1;
                    v = factorial(v)?;
                }
                Some(Tok::Op('%')) => {
                    // "50%" alone or before an operator or "of" is a percentage.
                    let after = self.toks.get(self.pos + 1);
                    let percent = match after {
                        Some(Tok::Num(_) | Tok::Open) => false,
                        Some(Tok::Ident(w)) => w == "of",
                        _ => true,
                    };
                    if !percent {
                        return Some(v);
                    }
                    self.pos += 1;
                    v /= 100.0;
                }
                _ => return Some(v),
            }
        }
    }

    fn atom(&mut self) -> Option<f64> {
        match self.next()? {
            Tok::Num(n) => Some(n),
            Tok::Open => {
                let v = self.sum()?;
                match self.next() {
                    Some(Tok::Close) => Some(v),
                    _ => None,
                }
            }
            Tok::Ident(name) => {
                if let Some(c) = constant(&name) {
                    return Some(c);
                }
                // A function: its argument in brackets, or the next atom.
                let mut args = Vec::new();
                if let Some(Tok::Open) = self.peek() {
                    self.pos += 1;
                    loop {
                        args.push(self.sum()?);
                        match self.next()? {
                            Tok::Comma => continue,
                            Tok::Close => break,
                            _ => return None,
                        }
                    }
                } else {
                    args.push(self.power()?);
                }
                function(&name, &args)
            }
            _ => None,
        }
    }
}

fn constant(name: &str) -> Option<f64> {
    Some(match name {
        "pi" | "π" => std::f64::consts::PI,
        "e" => std::f64::consts::E,
        "tau" => std::f64::consts::TAU,
        _ => return None,
    })
}

fn function(name: &str, a: &[f64]) -> Option<f64> {
    let x = *a.first()?;
    let one = a.len() == 1;
    Some(match name {
        "sqrt" if one => x.sqrt(),
        "cbrt" if one => x.cbrt(),
        "abs" if one => x.abs(),
        "sin" if one => x.sin(),
        "cos" if one => x.cos(),
        "tan" if one => x.tan(),
        "asin" if one => x.asin(),
        "acos" if one => x.acos(),
        "atan" if one => x.atan(),
        "ln" if one => x.ln(),
        "log" if one => x.log10(),
        "log2" if one => x.log2(),
        "log" if a.len() == 2 => x.log(a[1]),
        "exp" if one => x.exp(),
        "round" if one => x.round(),
        "floor" if one => x.floor(),
        "ceil" if one => x.ceil(),
        "min" => a.iter().copied().fold(f64::INFINITY, f64::min),
        "max" => a.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        _ => return None,
    })
}

fn factorial(v: f64) -> Option<f64> {
    if v < 0.0 || v.fract() != 0.0 || v > 170.0 {
        return None;
    }
    Some((1..=v as u64).fold(1.0, |acc, k| acc * k as f64))
}

/// The value of `expr`, if it is a whole expression.
pub fn eval(expr: &str) -> Option<f64> {
    let toks = lex(expr.trim().trim_end_matches('='))?;
    if toks.is_empty() {
        return None;
    }
    let mut p = Parser { toks, pos: 0 };
    let v = p.sum()?;
    (p.pos == p.toks.len() && v.is_finite()).then_some(v)
}

/// Whether `q` is worth showing as a sum: it has a digit or a constant,
/// and an operator or a function (a plain "42" or "e" is not a sum).
pub fn looks_like_math(q: &str) -> bool {
    let Some(toks) = lex(q.trim().trim_end_matches('=')) else { return false };
    let numbers = toks.iter().any(|t| matches!(t, Tok::Num(_)) || matches!(t, Tok::Ident(w) if constant(w).is_some()));
    let ops = toks.iter().any(|t| matches!(t, Tok::Op(_))) || toks.iter().any(|t| matches!(t, Tok::Ident(w) if constant(w).is_none()));
    numbers && ops && eval(q).is_some()
}

/// A result as people write it: `14`, `0.333333333333`, `1.5e+20`.
pub fn format(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    if v.fract() == 0.0 && v.abs() < 1e15 {
        return format!("{}", v as i64);
    }
    if v.abs() >= 1e15 || v.abs() < 1e-9 {
        let s = format!("{v:.10e}");
        let (m, e) = s.split_once('e').unwrap_or((&s, "0"));
        let m = m.trim_end_matches('0').trim_end_matches('.');
        let e: i32 = e.parse().unwrap_or(0);
        return format!("{m}e{}{e}", if e >= 0 { "+" } else { "" });
    }
    let s = format!("{v:.12}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(s: &str) -> f64 {
        eval(s).unwrap_or_else(|| panic!("{s} did not evaluate"))
    }

    #[test]
    fn arithmetic_and_precedence() {
        assert_eq!(ev("2+3*4"), 14.0);
        assert_eq!(ev("(2+3)*4"), 20.0);
        assert_eq!(ev("2^3^2"), 512.0);
        assert_eq!(ev("-2^2"), -4.0);
        assert_eq!(ev("10/4"), 2.5);
        assert_eq!(ev("7 mod 3"), 1.0);
        assert_eq!(ev("5!"), 120.0);
        assert_eq!(ev("3 × 4 ÷ 2"), 6.0);
        assert_eq!(ev("1e3 + 0x10"), 1016.0);
        assert_eq!(ev("2+2="), 4.0);
        assert_eq!(ev("3 x 4"), 12.0);
        assert_eq!(ev("50% + 1"), 1.5);
        assert_eq!(ev("10 % 4"), 2.0);
    }

    #[test]
    fn functions_constants_and_percent() {
        assert!((ev("sqrt(2)") - 2f64.sqrt()).abs() < 1e-12);
        assert!((ev("2pi") - std::f64::consts::TAU).abs() < 1e-12);
        assert_eq!(ev("max(3, 9, 4)"), 9.0);
        assert_eq!(ev("log(1000)"), 3.0);
        assert_eq!(ev("15% of 80"), 12.0);
        assert_eq!(ev("50%"), 0.5);
        assert_eq!(ev("3(4+1)"), 15.0);
    }

    #[test]
    fn what_is_not_a_sum() {
        assert_eq!(eval("2+"), None);
        assert_eq!(eval("(1"), None);
        assert_eq!(eval("hello"), None);
        assert_eq!(eval("1/0"), None);
        assert!(!looks_like_math("42"));
        assert!(!looks_like_math("notepad"));
        assert!(!looks_like_math("e"));
        assert!(looks_like_math("2*21"));
        assert!(looks_like_math("sqrt 16"));
    }

    #[test]
    fn formatting() {
        assert_eq!(format(14.0), "14");
        assert_eq!(format(1.0 / 3.0), "0.333333333333");
        assert_eq!(format(2.5), "2.5");
        assert_eq!(format(1.5e20), "1.5e+20");
        assert_eq!(format(-0.125), "-0.125");
    }
}
