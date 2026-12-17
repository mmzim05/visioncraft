//! Syntax tree to text.

use crate::ast::{Addr, BinOp, Expr, UnOp};
use crate::value::number_text;

/// The letters of a column: A to Z, then AA, AB, and so on.
#[must_use]
pub fn column_name(col: u32) -> String {
    let mut letters = Vec::new();
    let mut rest = col + 1;
    while rest > 0 {
        let digit = u8::try_from((rest - 1) % 26).unwrap_or(0);
        letters.push(char::from(b'A' + digit));
        rest = (rest - 1) / 26;
    }
    letters.iter().rev().collect()
}

fn addr(at: Addr) -> String {
    format!(
        "{}{}{}{}",
        if at.col_abs { "$" } else { "" },
        column_name(at.col),
        if at.row_abs { "$" } else { "" },
        at.row + 1
    )
}

const fn op_text(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mul => "*",
        BinOp::Div => "/",
        BinOp::Pow => "^",
        BinOp::Concat => "&",
        BinOp::Eq => "=",
        BinOp::Ne => "<>",
        BinOp::Lt => "<",
        BinOp::Le => "<=",
        BinOp::Gt => ">",
        BinOp::Ge => ">=",
    }
}

/// How tightly an operator binds, to know where a printed formula needs brackets.
const fn rank(expr: &Expr) -> u8 {
    match expr {
        Expr::Binary(BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge, ..) => {
            1
        }
        Expr::Binary(BinOp::Concat, ..) => 2,
        Expr::Binary(BinOp::Add | BinOp::Sub, ..) => 3,
        Expr::Binary(BinOp::Mul | BinOp::Div, ..) => 4,
        Expr::Binary(BinOp::Pow, ..) => 5,
        Expr::Unary(..) => 6,
        _ => 8,
    }
}

fn operand(expr: &Expr, least: u8) -> String {
    let text = print(expr);
    if rank(expr) < least {
        format!("({text})")
    } else {
        text
    }
}

/// The formula as text, without the `=` in front. Reading it again gives the same tree.
#[must_use]
pub fn print(expr: &Expr) -> String {
    match expr {
        Expr::Number(number) => number_text(*number),
        Expr::Text(text) => format!("\"{}\"", text.replace('"', "\"\"")),
        Expr::Bool(true) => "TRUE".to_owned(),
        Expr::Bool(false) => "FALSE".to_owned(),
        Expr::Error(error) => error.text().to_owned(),
        Expr::Ref(at) => addr(*at),
        Expr::Range(from, to) => format!("{}:{}", addr(*from), addr(*to)),
        Expr::Name(name) => name.clone(),
        Expr::Unary(op, inner) => {
            let sign = if *op == UnOp::Neg { "-" } else { "+" };
            format!("{sign}{}", operand(inner, 6))
        }
        Expr::Percent(inner) => format!("{}%", operand(inner, 8)),
        Expr::Binary(op, left, right) => {
            let own = rank(expr);
            // Operators group from the left, so the right side needs brackets at equal rank.
            format!(
                "{}{}{}",
                operand(left, own),
                op_text(*op),
                operand(right, own + 1)
            )
        }
        Expr::Call(name, arguments) => {
            let list: Vec<String> = arguments.iter().map(print).collect();
            format!("{name}({})", list.join(","))
        }
    }
}
