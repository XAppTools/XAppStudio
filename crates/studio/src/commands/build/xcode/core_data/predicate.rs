//! Parse the predicate language stored in Core Data model XML.
use super::model::Value;

pub(super) enum Expression {
    Key(Option<String>, String),
    Variable(String),
    Object,
    Constant(Option<Value>),
    Aggregate(Vec<Expression>),
}

pub(super) enum Predicate {
    Constant(bool),
    Group(i32, Vec<Predicate>),
    Compare {
        left: Expression,
        right: Expression,
        kind: i32,
        modifier: i32,
        flags: i32,
    },
}

struct Parser<'a> {
    rest: &'a str,
}
type Result<T> = std::result::Result<T, String>;

impl<'a> Parser<'a> {
    fn token(&mut self) -> Result<&'a str> {
        let text = self.rest.trim_start();
        let first = text.chars().next().ok_or("Incomplete predicate")?;
        let n = if matches!(first, '"' | '\'') {
            let mut escaped = false;
            let mut end = None;
            for (i, c) in text.char_indices().skip(1) {
                if escaped {
                    if !matches!(c, '"' | '\'' | '\\') {
                        return Err("Invalid quoted escape".into());
                    }
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == first {
                    end = Some(i + 1);
                    break;
                }
            }
            end.ok_or("Unterminated predicate string")?
        } else if let Some(op) = ["==", "!=", "<>", "<=", ">=", "=<", "=>", "&&", "||"]
            .into_iter()
            .find(|op| text.starts_with(op))
        {
            op.len()
        } else if first.is_alphanumeric() || matches!(first, '_' | '@' | '$' | '.' | '-') {
            text.find(|c: char| {
                !(c.is_alphanumeric() || matches!(c, '_' | '@' | '$' | '.' | '-' | '+'))
            })
            .unwrap_or(text.len())
        } else {
            first.len_utf8()
        };
        self.rest = &text[n..];
        Ok(&text[..n])
    }
    fn eat(&mut self, expected: &str) -> bool {
        let s = self.rest.trim_start();
        if !s
            .get(..expected.len())
            .is_some_and(|t| t.eq_ignore_ascii_case(expected))
        {
            return false;
        }
        let tail = &s[expected.len()..];
        if expected.ends_with(char::is_alphanumeric)
            && tail.starts_with(|c: char| c.is_alphanumeric() || c == '_')
        {
            return false;
        }
        self.rest = tail;
        true
    }
    fn require(&mut self, s: &str) -> Result<()> {
        if self.eat(s) {
            Ok(())
        } else {
            Err(format!("Expected {s} in predicate"))
        }
    }
    fn expression(&mut self, depth: usize) -> Result<Expression> {
        if depth > 64 {
            return Err("Predicate nesting exceeds 64 levels".into());
        }
        let t = self.token()?;
        let v = match t.to_ascii_uppercase().as_str() {
            "YES" | "TRUE" => Value::Boolean(true),
            "NO" | "FALSE" => Value::Boolean(false),
            "NULL" | "NIL" => return Ok(Expression::Constant(None)),
            "SELF" => return Ok(Expression::Object),
            "{" => {
                let mut values = vec![];
                while !self.eat("}") {
                    values.push(self.expression(depth + 1)?);
                    if !self.eat(",") {
                        self.require("}")?;
                        break;
                    }
                }
                return Ok(Expression::Aggregate(values));
            }
            _ if t.starts_with(['\'', '"']) => Value::Text(
                t[1..t.len() - 1]
                    .replace("\\\"", "\"")
                    .replace("\\'", "'")
                    .replace("\\\\", "\\"),
            ),
            _ if t.starts_with(['-', '.']) || t.starts_with(|c: char| c.is_ascii_digit()) => {
                if t.contains(['.', 'e', 'E']) {
                    let n = t
                        .parse::<f64>()
                        .map_err(|_| format!("Invalid number {t}"))?;
                    if !n.is_finite() {
                        return Err("Non-finite predicate number".into());
                    }
                    Value::Real(n)
                } else {
                    Value::Integer(t.parse().map_err(|_| format!("Invalid integer {t}"))?)
                }
            }
            _ => {
                let key = t.strip_prefix('$').unwrap_or(t);
                if !key.split('.').all(|s| {
                    s.starts_with(|c: char| c.is_alphabetic() || c == '_' || c == '@')
                        && s.chars()
                            .all(|c| c.is_alphanumeric() || c == '_' || c == '@')
                }) {
                    return Err(format!("Invalid predicate key {t}"));
                }
                if t.starts_with('$') {
                    return Ok(match key.split_once('.') {
                        Some((var, path)) => Expression::Key(Some(var.into()), path.into()),
                        None => Expression::Variable(key.into()),
                    });
                }
                let key = key
                    .split_once('.')
                    .filter(|(s, _)| s.eq_ignore_ascii_case("SELF"))
                    .map_or(key, |(_, k)| k);
                return Ok(Expression::Key(None, key.into()));
            }
        };
        Ok(Expression::Constant(Some(v)))
    }
    fn predicate(&mut self, depth: usize, level: i32) -> Result<Predicate> {
        if depth > 64 {
            return Err("Predicate nesting exceeds 64 levels".into());
        }
        if level > 0 {
            let mut parts = vec![];
            loop {
                match self.predicate(depth, level - 1)? {
                    Predicate::Group(k, children) if k == level => parts.extend(children),
                    part => parts.push(part),
                }
                let more = if level == 2 {
                    self.eat("OR") || self.eat("||")
                } else {
                    self.eat("AND") || self.eat("&&")
                };
                if !more {
                    break;
                }
            }
            if parts.len() == 1 {
                return Ok(parts.remove(0));
            }
            return Ok(Predicate::Group(level, parts));
        }
        if self.eat("NOT") || self.eat("!") {
            return Ok(match self.predicate(depth + 1, 0)? {
                Predicate::Group(0, mut p) => p.remove(0),
                p => Predicate::Group(0, vec![p]),
            });
        }
        if self.eat("(") {
            let p = self.predicate(depth + 1, 2)?;
            self.require(")")?;
            return Ok(p);
        }
        if self.eat("TRUEPREDICATE") {
            return Ok(Predicate::Constant(true));
        }
        if self.eat("FALSEPREDICATE") {
            return Ok(Predicate::Constant(false));
        }
        let negate = self.eat("NONE");
        let modifier = if negate || self.eat("ANY") || self.eat("SOME") {
            2
        } else if self.eat("ALL") {
            1
        } else {
            0
        };
        let left = self.expression(depth)?;
        let kind = match self.token()?.to_ascii_uppercase().as_str() {
            "<" => 0,
            "<=" | "=<" => 1,
            ">" => 2,
            ">=" | "=>" => 3,
            "=" | "==" => 4,
            "!=" | "<>" => 5,
            "MATCHES" => 6,
            "LIKE" => 7,
            "BEGINSWITH" => 8,
            "ENDSWITH" => 9,
            "IN" => 10,
            "CONTAINS" => 99,
            "BETWEEN" => 100,
            other => return Err(format!("Unknown predicate operator {other}")),
        };
        let mut flags = 0;
        if self.eat("[") {
            if !matches!(kind, 4..=10 | 99) {
                return Err("Unsupported predicate options".into());
            }
            for c in self.token()?.to_ascii_lowercase().chars() {
                flags |= match c {
                    'c' => 1,
                    'd' => 2,
                    'n' => 4,
                    _ => return Err(format!("Unknown predicate option {c}")),
                };
            }
            self.require("]")?;
        }
        let right = self.expression(depth)?;
        let p = Predicate::Compare {
            left,
            right,
            kind,
            modifier,
            flags,
        };
        Ok(if negate {
            Predicate::Group(0, vec![p])
        } else {
            p
        })
    }
}
pub(super) fn parse(text: &str) -> Result<Predicate> {
    let mut parser = Parser { rest: text };
    let result = parser.predicate(0, 2)?;
    if !parser.rest.trim().is_empty() {
        return Err(format!("Unexpected predicate suffix {}", parser.rest));
    }
    Ok(result)
}
