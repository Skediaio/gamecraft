//! A reader of the expression language of GitHub Actions, for tests only. release.yml decides
//! with `if:` conditions whether its gate runs and whether it publishes; `workflows.rs`
//! evaluates those conditions here under every run that can happen, instead of on GitHub. It
//! reads what the conditions use: `&&`, `||`, `!`, `==` and `!=`, brackets, the literals, the
//! contexts `github`, `inputs` and `needs`, and the status functions `success()`, `failure()`,
//! `always()` and `cancelled()`. A condition with no status function has `success()` applied
//! implicitly (GitHub docs, *Expressions*, *Status check functions*: "A default status check of
//! `success()` is applied unless you include one of these functions").

use std::collections::BTreeMap;

/// A value of the language. `Null` is what a property that is not there gives.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Number(f64),
    Text(String),
}

impl Value {
    /// Whether `&&`, `||` and `!` take it as true: false, zero, the empty text and null are not.
    fn truthy(&self) -> bool {
        match self {
            Value::Null => false,
            Value::Bool(value) => *value,
            Value::Number(value) => *value != 0.0,
            Value::Text(value) => !value.is_empty(),
        }
    }

    /// GitHub's loose equality as the conditions of release.yml need it: like with like, and a
    /// null beside a text is the empty text (an output a job never wrote).
    fn equals(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Text(a), Value::Text(b)) => a == b,
            (Value::Number(a), Value::Number(b)) => a == b,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Null, Value::Null) => true,
            (Value::Null, Value::Text(text)) | (Value::Text(text), Value::Null) => text.is_empty(),
            (Value::Null, Value::Number(number)) | (Value::Number(number), Value::Null) => {
                *number == 0.0
            }
            // GitHub casts between the other kinds before it compares. No condition of
            // release.yml mixes them, and one that does is read as false here, loudly wrong in
            // the test that evaluates it.
            _ => false,
        }
    }
}

/// The facts of a run that its conditions read.
#[derive(Clone, Debug, Default)]
pub struct Run<'a> {
    /// `github.event_name`: `push` for a tag, `workflow_dispatch` by hand.
    pub event: &'a str,
    /// `inputs.dry_run` of a dispatch; `None` for a push.
    pub dry_run: Option<bool>,
    /// Whether the run was cancelled.
    pub cancelled: bool,
    /// `needs.<job>.result` of every job before: `success`, `failure`, `cancelled` or `skipped`.
    pub results: BTreeMap<&'a str, &'a str>,
    /// `needs.<job>.outputs.<key>`: what was written, so a key a job never wrote is absent.
    pub outputs: BTreeMap<(&'a str, &'a str), &'a str>,
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Ident(String),
    Text(String),
    Number(f64),
    And,
    Or,
    Not,
    Eq,
    Ne,
    LParen,
    RParen,
    Dot,
    End,
}

fn tokenize(text: &str) -> Result<Vec<Token>, String> {
    let mut tokens = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(&first) = chars.peek() {
        match first {
            ' ' | '\t' | '\n' | '\r' => {
                chars.next();
            }
            '&' => {
                chars.next();
                if chars.next() == Some('&') {
                    tokens.push(Token::And);
                } else {
                    return Err(format!("`&` alone in `{text}`"));
                }
            }
            '|' => {
                chars.next();
                if chars.next() == Some('|') {
                    tokens.push(Token::Or);
                } else {
                    return Err(format!("`|` alone in `{text}`"));
                }
            }
            '=' => {
                chars.next();
                if chars.next() == Some('=') {
                    tokens.push(Token::Eq);
                } else {
                    return Err(format!("`=` alone in `{text}`"));
                }
            }
            '!' => {
                chars.next();
                if chars.peek() == Some(&'=') {
                    chars.next();
                    tokens.push(Token::Ne);
                } else {
                    tokens.push(Token::Not);
                }
            }
            '(' => {
                chars.next();
                tokens.push(Token::LParen);
            }
            ')' => {
                chars.next();
                tokens.push(Token::RParen);
            }
            '.' => {
                chars.next();
                tokens.push(Token::Dot);
            }
            '\'' => {
                chars.next();
                let mut text = String::new();
                loop {
                    match chars.next() {
                        None => return Err(format!("a text that never ends in `{text}`")),
                        Some('\'') => {
                            // Two quotes in a row are a quote inside the text.
                            if chars.peek() == Some(&'\'') {
                                chars.next();
                                text.push('\'');
                            } else {
                                break;
                            }
                        }
                        Some(character) => text.push(character),
                    }
                }
                tokens.push(Token::Text(text));
            }
            first if first.is_ascii_digit() || first == '-' => {
                let mut number = String::new();
                while chars
                    .peek()
                    .is_some_and(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
                {
                    number.push(chars.next().unwrap_or_default());
                }
                let value: f64 = number
                    .parse()
                    .map_err(|_| format!("`{number}` is not a number, in `{text}`"))?;
                tokens.push(Token::Number(value));
            }
            // A name: a context, a property or a function. A job's id may have a hyphen.
            first if first.is_ascii_alphabetic() || first == '_' => {
                let mut name = String::new();
                while chars
                    .peek()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                {
                    name.push(chars.next().unwrap_or_default());
                }
                tokens.push(Token::Ident(name));
            }
            other => return Err(format!("`{other}` is not of the language, in `{text}`")),
        }
    }
    tokens.push(Token::End);
    Ok(tokens)
}

struct Reader<'a> {
    tokens: &'a [Token],
    at: usize,
    run: &'a Run<'a>,
}

impl<'a> Reader<'a> {
    fn peek(&self) -> &Token {
        self.tokens.get(self.at).unwrap_or(&Token::End)
    }

    fn take(&mut self) -> Token {
        let token = self.peek().clone();
        self.at += 1;
        token
    }

    /// `||`: the left side when it is true, else the right one.
    fn expression(&mut self) -> Result<Value, String> {
        let mut left = self.conjunction()?;
        while *self.peek() == Token::Or {
            self.take();
            let right = self.conjunction()?;
            if !left.truthy() {
                left = right;
            }
        }
        Ok(left)
    }

    /// `&&`: the left side when it is false, else the right one.
    fn conjunction(&mut self) -> Result<Value, String> {
        let mut left = self.comparison()?;
        while *self.peek() == Token::And {
            self.take();
            let right = self.comparison()?;
            if left.truthy() {
                left = right;
            }
        }
        Ok(left)
    }

    fn comparison(&mut self) -> Result<Value, String> {
        let left = self.unary()?;
        match self.peek() {
            Token::Eq => {
                self.take();
                let right = self.unary()?;
                Ok(Value::Bool(left.equals(&right)))
            }
            Token::Ne => {
                self.take();
                let right = self.unary()?;
                Ok(Value::Bool(!left.equals(&right)))
            }
            _ => Ok(left),
        }
    }

    fn unary(&mut self) -> Result<Value, String> {
        if *self.peek() == Token::Not {
            self.take();
            let value = self.unary()?;
            Ok(Value::Bool(!value.truthy()))
        } else {
            self.primary()
        }
    }

    fn primary(&mut self) -> Result<Value, String> {
        match self.take() {
            Token::LParen => {
                let value = self.expression()?;
                if *self.peek() != Token::RParen {
                    return Err("a `)` is missing".to_owned());
                }
                self.take();
                Ok(value)
            }
            Token::Text(text) => Ok(Value::Text(text)),
            Token::Number(number) => Ok(Value::Number(number)),
            Token::Ident(name) => {
                if *self.peek() == Token::LParen {
                    self.take();
                    if *self.peek() != Token::RParen {
                        return Err(format!(
                            "`{name}(...)` has arguments, and the conditions read none that have"
                        ));
                    }
                    self.take();
                    return Ok(Value::Bool(self.status_function(&name)?));
                }
                let mut path = vec![name];
                while *self.peek() == Token::Dot {
                    self.take();
                    match self.take() {
                        Token::Ident(property) => path.push(property),
                        other => return Err(format!("a property after `.`, not `{other:?}`")),
                    }
                }
                Ok(self.context(&path))
            }
            other => Err(format!("{other:?} where a value was expected")),
        }
    }

    fn status_function(&self, name: &str) -> Result<bool, String> {
        let succeeded =
            || !self.run.cancelled && self.run.results.values().all(|result| *result == "success");
        match name {
            "always" => Ok(true),
            "cancelled" => Ok(self.run.cancelled),
            "success" => Ok(succeeded()),
            "failure" => Ok(self.run.results.values().any(|result| *result == "failure")),
            other => Err(format!("`{other}()` is not a status function that is read")),
        }
    }

    /// A context path, as far as the conditions use them; what they do not use is null, as a
    /// property that is not there.
    fn context(&self, path: &[String]) -> Value {
        let part = |index: usize| path.get(index).map(String::as_str);
        match (part(0), part(1), part(2), part(3)) {
            // The literals are names too, to the reader.
            (Some("true"), None, None, None) => Value::Bool(true),
            (Some("false"), None, None, None) => Value::Bool(false),
            (Some("null"), None, None, None) => Value::Null,
            (Some("github"), Some("event_name"), None, _) => Value::Text(self.run.event.to_owned()),
            (Some("inputs"), Some("dry_run"), None, _) => {
                self.run.dry_run.map_or(Value::Null, Value::Bool)
            }
            (Some("needs"), Some(job), Some("result"), None) => self
                .run
                .results
                .get(job)
                .map_or(Value::Null, |result| Value::Text((*result).to_owned())),
            (Some("needs"), Some(job), Some("outputs"), Some(key)) => self
                .run
                .outputs
                .get(&(job, key))
                .map_or(Value::Null, |value| Value::Text((*value).to_owned())),
            _ => Value::Null,
        }
    }
}

/// The value of `expression` in `run`.
pub fn evaluate(expression: &str, run: &Run) -> Result<Value, String> {
    let tokens = tokenize(expression)?;
    let mut reader = Reader {
        tokens: &tokens,
        at: 0,
        run,
    };
    let value = reader.expression()?;
    if *reader.peek() != Token::End {
        return Err(format!("`{expression}` was not read to its end"));
    }
    Ok(value)
}

/// Whether a job with the `if:` condition `condition` (`None`: it has none) runs in `run`, as
/// GitHub decides it: a job without a condition runs when every job it needs succeeded; one
/// with a condition that names no status function runs when they did and it holds; one with a
/// status function decides on its own.
pub fn job_runs(condition: Option<&str>, run: &Run) -> Result<bool, String> {
    let Some(condition) = condition else {
        return Ok(evaluate("success()", run)?.truthy());
    };
    let names_a_status = ["always(", "cancelled(", "success(", "failure("]
        .iter()
        .any(|function| condition.contains(function));
    let text = if names_a_status {
        condition.to_owned()
    } else {
        format!("success() && ({condition})")
    };
    Ok(evaluate(&text, run)?.truthy())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run<'a>(
        results: &'a [(&'a str, &'a str)],
        outputs: &'a [((&'a str, &'a str), &'a str)],
    ) -> Run<'a> {
        Run {
            event: "push",
            dry_run: None,
            cancelled: false,
            results: results.iter().copied().collect(),
            outputs: outputs.iter().map(|(key, value)| (*key, *value)).collect(),
        }
    }

    #[test]
    fn the_operators_read_as_github_does() {
        let run = run(&[("verify", "success"), ("gate", "skipped")], &[]);
        for (expression, expected) in [
            ("true && 'a'", Value::Text("a".to_owned())),
            ("false && 'a'", Value::Bool(false)),
            ("false || 'a'", Value::Text("a".to_owned())),
            ("'a' || 'b'", Value::Text("a".to_owned())),
            ("!cancelled()", Value::Bool(true)),
            ("!''", Value::Bool(true)),
            // The text `false` is true to GitHub: it is not empty.
            ("!'false'", Value::Bool(false)),
            ("'x' == 'x'", Value::Bool(true)),
            ("'x' != 'x'", Value::Bool(false)),
            ("(false || true) && (1 == 1)", Value::Bool(true)),
        ] {
            assert_eq!(evaluate(expression, &run), Ok(expected), "{expression}");
        }
    }

    #[test]
    fn the_contexts_give_what_is_there_and_null_for_what_is_not() {
        let mut run = run(&[("verify", "success")], &[(("proof", "good"), "true")]);
        run.event = "workflow_dispatch";
        run.dry_run = Some(true);
        assert_eq!(
            evaluate(
                "github.event_name == 'workflow_dispatch' && inputs.dry_run",
                &run
            ),
            Ok(Value::Bool(true))
        );
        assert_eq!(
            evaluate("needs.verify.result", &run),
            Ok(Value::Text("success".into()))
        );
        assert_eq!(
            evaluate("needs.proof.outputs.good == 'true'", &run),
            Ok(Value::Bool(true))
        );
        // A job that never wrote its output, and a job that is not there at all.
        assert_eq!(
            evaluate("needs.gate.outputs.good == 'true'", &run),
            Ok(Value::Bool(false))
        );
        assert_eq!(
            evaluate("needs.gate.outputs.good != 'true'", &run),
            Ok(Value::Bool(true))
        );
        assert_eq!(
            evaluate("needs.nothing.result == 'success'", &run),
            Ok(Value::Bool(false))
        );
    }

    #[test]
    fn a_condition_without_a_status_function_runs_only_after_success() {
        let failed = run(&[("verify", "success"), ("build", "failure")], &[]);
        let succeeded = run(&[("verify", "success"), ("build", "success")], &[]);
        let publish = Some("github.event_name == 'push'");
        assert_eq!(job_runs(publish, &succeeded), Ok(true));
        assert_eq!(job_runs(publish, &failed), Ok(false));
        // A skipped job before is not a success.
        let skipped = run(&[("verify", "success"), ("gate", "skipped")], &[]);
        assert_eq!(job_runs(publish, &skipped), Ok(false));
        assert_eq!(job_runs(None, &skipped), Ok(false));
        // With a status function the condition decides alone.
        let own = Some("!cancelled() && needs.build.result == 'success'");
        assert_eq!(job_runs(own, &succeeded), Ok(true));
        assert_eq!(job_runs(own, &failed), Ok(false));
        let gate_ok = run(&[("build", "success"), ("gate", "skipped")], &[]);
        assert_eq!(job_runs(own, &gate_ok), Ok(true));
    }

    #[test]
    fn what_is_not_of_the_language_is_an_error_never_a_guess() {
        let run = run(&[], &[]);
        for expression in [
            "needs.verify.result ~ 'success'",
            "needs.verify.result == ",
            "'unterminated",
            "success('x')",
            "hashFile('x') == 'abc'",
            "needs..result",
            "(true",
            "true false",
        ] {
            assert!(evaluate(expression, &run).is_err(), "{expression}");
            assert!(job_runs(Some(expression), &run).is_err(), "{expression}");
        }
    }
}
