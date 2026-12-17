//! Text to syntax tree.

use crate::ast::{Addr, BinOp, Expr, UnOp};
use crate::value::CellError;

/// Why a formula could not be read.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ParseError {
    /// A character that has no place in a formula.
    #[error("unexpected '{0}'")]
    Unexpected(char),
    /// The formula ends where more is needed.
    #[error("the formula ends too soon")]
    End,
    /// Text in quotes that is not closed.
    #[error("a quote is not closed")]
    Quote,
    /// A number that is not one.
    #[error("'{0}' is not a number")]
    Number(String),
    /// Something follows a complete formula.
    #[error("unexpected '{0}' after the formula")]
    Trailing(String),
}

/// Reads a formula, without the `=` in front.
///
/// # Errors
///
/// The text is not a formula.
pub fn parse(text: &str) -> Result<Expr, ParseError> {
    let mut parser = Parser {
        chars: text.chars().collect(),
        at: 0,
    };
    let expr = parser.compare()?;
    parser.skip_space();
    if parser.at < parser.chars.len() {
        let rest: String = parser.chars[parser.at..].iter().collect();
        return Err(ParseError::Trailing(rest));
    }
    Ok(expr)
}

struct Parser {
    chars: Vec<char>,
    at: usize,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn skip_space(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.at += 1;
        }
    }

    /// Takes the next non-space character if it is `wanted`.
    fn eat(&mut self, wanted: char) -> bool {
        self.skip_space();
        if self.peek() == Some(wanted) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn compare(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.concat()?;
        loop {
            self.skip_space();
            let op = match (self.peek(), self.chars.get(self.at + 1)) {
                (Some('<'), Some('>')) => Some((BinOp::Ne, 2)),
                (Some('<'), Some('=')) => Some((BinOp::Le, 2)),
                (Some('>'), Some('=')) => Some((BinOp::Ge, 2)),
                (Some('<'), _) => Some((BinOp::Lt, 1)),
                (Some('>'), _) => Some((BinOp::Gt, 1)),
                (Some('='), _) => Some((BinOp::Eq, 1)),
                _ => None,
            };
            let Some((op, width)) = op else {
                return Ok(left);
            };
            self.at += width;
            let right = self.concat()?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
    }

    fn concat(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.additive()?;
        while self.eat('&') {
            let right = self.additive()?;
            left = Expr::Binary(BinOp::Concat, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn additive(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.multiplicative()?;
        loop {
            let op = if self.eat('+') {
                BinOp::Add
            } else if self.eat('-') {
                BinOp::Sub
            } else {
                return Ok(left);
            };
            let right = self.multiplicative()?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
    }

    fn multiplicative(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.power()?;
        loop {
            let op = if self.eat('*') {
                BinOp::Mul
            } else if self.eat('/') {
                BinOp::Div
            } else {
                return Ok(left);
            };
            let right = self.power()?;
            left = Expr::Binary(op, Box::new(left), Box::new(right));
        }
    }

    /// `^` groups from the left, and a minus in front binds tighter, as in Excel: `-2^2` is 4.
    fn power(&mut self) -> Result<Expr, ParseError> {
        let mut left = self.unary()?;
        while self.eat('^') {
            let right = self.unary()?;
            left = Expr::Binary(BinOp::Pow, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr, ParseError> {
        if self.eat('-') {
            return Ok(Expr::Unary(UnOp::Neg, Box::new(self.unary()?)));
        }
        if self.eat('+') {
            return Ok(Expr::Unary(UnOp::Plus, Box::new(self.unary()?)));
        }
        let mut inner = self.atom()?;
        while self.eat('%') {
            inner = Expr::Percent(Box::new(inner));
        }
        Ok(inner)
    }

    fn atom(&mut self) -> Result<Expr, ParseError> {
        self.skip_space();
        match self.peek() {
            None => Err(ParseError::End),
            Some('(') => {
                self.at += 1;
                let inner = self.compare()?;
                if self.eat(')') {
                    Ok(inner)
                } else {
                    Err(ParseError::End)
                }
            }
            Some('"') => self.text(),
            Some('#') => self.error(),
            Some(c) if c.is_ascii_digit() || c == '.' => self.number(),
            Some(c) if c.is_alphabetic() || c == '$' || c == '_' => self.word(),
            Some(c) => Err(ParseError::Unexpected(c)),
        }
    }

    fn text(&mut self) -> Result<Expr, ParseError> {
        self.at += 1;
        let mut text = String::new();
        loop {
            match self.peek() {
                None => return Err(ParseError::Quote),
                Some('"') if self.chars.get(self.at + 1) == Some(&'"') => {
                    text.push('"');
                    self.at += 2;
                }
                Some('"') => {
                    self.at += 1;
                    return Ok(Expr::Text(text));
                }
                Some(c) => {
                    text.push(c);
                    self.at += 1;
                }
            }
        }
    }

    fn error(&mut self) -> Result<Expr, ParseError> {
        let start = self.at;
        self.at += 1;
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '!' | '?'))
        {
            self.at += 1;
        }
        let text: String = self.chars[start..self.at].iter().collect();
        CellError::from_text(&text)
            .map(Expr::Error)
            .ok_or(ParseError::Unexpected('#'))
    }

    fn number(&mut self) -> Result<Expr, ParseError> {
        let start = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.') {
            self.at += 1;
        }
        // An exponent: 1E3, 1.5E-7.
        if matches!(self.peek(), Some('e' | 'E')) {
            let sign = matches!(self.chars.get(self.at + 1), Some('+' | '-'));
            let digit = self
                .chars
                .get(self.at + 1 + usize::from(sign))
                .is_some_and(char::is_ascii_digit);
            if digit {
                self.at += 1 + usize::from(sign);
                while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                    self.at += 1;
                }
            }
        }
        let text: String = self.chars[start..self.at].iter().collect();
        text.parse()
            .map(Expr::Number)
            .map_err(|_| ParseError::Number(text))
    }

    /// A function call, a cell, a block of cells, `TRUE`, `FALSE` or a name.
    fn word(&mut self) -> Result<Expr, ParseError> {
        let start = self.at;
        while self
            .peek()
            .is_some_and(|c| c.is_alphanumeric() || matches!(c, '$' | '_' | '.'))
        {
            self.at += 1;
        }
        let word: String = self.chars[start..self.at].iter().collect();
        if self.peek() == Some('(') {
            self.at += 1;
            return self.call(word.to_uppercase());
        }
        if let Some(from) = parse_addr(&word) {
            if self.peek() == Some(':') {
                let save = self.at;
                self.at += 1;
                let second_start = self.at;
                while self
                    .peek()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '$')
                {
                    self.at += 1;
                }
                let second: String = self.chars[second_start..self.at].iter().collect();
                if let Some(to) = parse_addr(&second) {
                    return Ok(Expr::Range(from, to));
                }
                self.at = save;
            }
            return Ok(Expr::Ref(from));
        }
        if word.eq_ignore_ascii_case("true") {
            return Ok(Expr::Bool(true));
        }
        if word.eq_ignore_ascii_case("false") {
            return Ok(Expr::Bool(false));
        }
        Ok(Expr::Name(word))
    }

    fn call(&mut self, name: String) -> Result<Expr, ParseError> {
        let mut arguments = Vec::new();
        if self.eat(')') {
            return Ok(Expr::Call(name, arguments));
        }
        loop {
            arguments.push(self.compare()?);
            if self.eat(',') || self.eat(';') {
                continue;
            }
            if self.eat(')') {
                return Ok(Expr::Call(name, arguments));
            }
            return Err(self
                .chars
                .get(self.at)
                .map_or(ParseError::End, |c| ParseError::Unexpected(*c)));
        }
    }
}

/// `B3`, `$B$3`, `b$3`: a cell address, or `None` when the word is not one.
fn parse_addr(word: &str) -> Option<Addr> {
    let mut chars = word.chars().peekable();
    let col_abs = chars.next_if_eq(&'$').is_some();
    let mut col = 0_u32;
    let mut letters = 0;
    while let Some(letter) = chars.next_if(char::is_ascii_alphabetic) {
        col = col
            .checked_mul(26)?
            .checked_add(u32::from(letter.to_ascii_uppercase() as u8 - b'A') + 1)?;
        letters += 1;
    }
    if letters == 0 || letters > 3 {
        return None;
    }
    let row_abs = chars.next_if_eq(&'$').is_some();
    let digits: String = chars.collect();
    if digits.is_empty() || !digits.bytes().all(|digit| digit.is_ascii_digit()) {
        return None;
    }
    let row: u32 = digits.parse().ok()?;
    Some(Addr {
        col: col - 1,
        row: row.checked_sub(1)?,
        col_abs,
        row_abs,
    })
}
