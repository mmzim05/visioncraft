//! The syntax tree of a formula.

/// A cell address in a formula: `B3`, `$B$3`, `B$3`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Addr {
    /// Column, from the left, counted from 0.
    pub col: u32,
    /// Row, from the top, counted from 0.
    pub row: u32,
    /// The column is fixed: copying the formula does not move it.
    pub col_abs: bool,
    /// The row is fixed.
    pub row_abs: bool,
}

impl Addr {
    /// A relative address.
    #[must_use]
    pub const fn new(col: u32, row: u32) -> Self {
        Self {
            col,
            row,
            col_abs: false,
            row_abs: false,
        }
    }
}

/// A prefix operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    /// `-x`.
    Neg,
    /// `+x`.
    Plus,
}

/// An infix operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    /// `+`.
    Add,
    /// `-`.
    Sub,
    /// `*`.
    Mul,
    /// `/`.
    Div,
    /// `^`.
    Pow,
    /// `&`, joining text.
    Concat,
    /// `=`.
    Eq,
    /// `<>`.
    Ne,
    /// `<`.
    Lt,
    /// `<=`.
    Le,
    /// `>`.
    Gt,
    /// `>=`.
    Ge,
}

/// A formula.
#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    /// A number.
    Number(f64),
    /// Text in quotes.
    Text(String),
    /// `TRUE` or `FALSE`.
    Bool(bool),
    /// An error written in the formula, or left by a reference to a deleted cell.
    Error(crate::CellError),
    /// One cell.
    Ref(Addr),
    /// A block of cells: `A1:B3`. The first address is the top left corner.
    Range(Addr, Addr),
    /// A name that is not a function call: another part of the program the sheet can read.
    Name(String),
    /// A prefix operator.
    Unary(UnOp, Box<Expr>),
    /// A number followed by `%`.
    Percent(Box<Expr>),
    /// An infix operator.
    Binary(BinOp, Box<Expr>, Box<Expr>),
    /// A function call; the name is in capitals.
    Call(String, Vec<Expr>),
}

impl Expr {
    /// Every cell and block the formula reads, in the order they are written.
    #[must_use]
    pub fn references(&self) -> Vec<(Addr, Addr)> {
        let mut found = Vec::new();
        self.collect(&mut found);
        found
    }

    /// Every name that is not a function the formula uses, such as `Blob.count`.
    #[must_use]
    pub fn names(&self) -> Vec<String> {
        let mut found = Vec::new();
        self.collect_names(&mut found);
        found
    }

    fn collect_names(&self, found: &mut Vec<String>) {
        match self {
            Self::Name(name) => found.push(name.clone()),
            Self::Unary(_, inner) | Self::Percent(inner) => inner.collect_names(found),
            Self::Binary(_, left, right) => {
                left.collect_names(found);
                right.collect_names(found);
            }
            Self::Call(function, arguments) => {
                if let Some(name) = getter_name(function, arguments) {
                    found.push(name);
                    return;
                }
                for argument in arguments {
                    argument.collect_names(found);
                }
            }
            Self::Number(_)
            | Self::Text(_)
            | Self::Bool(_)
            | Self::Error(_)
            | Self::Ref(_)
            | Self::Range(..) => {}
        }
    }

    fn collect(&self, found: &mut Vec<(Addr, Addr)>) {
        match self {
            Self::Ref(at) => found.push((*at, *at)),
            Self::Range(from, to) => found.push((*from, *to)),
            Self::Unary(_, inner) | Self::Percent(inner) => inner.collect(found),
            Self::Binary(_, left, right) => {
                left.collect(found);
                right.collect(found);
            }
            Self::Call(_, arguments) => {
                for argument in arguments {
                    argument.collect(found);
                }
            }
            Self::Number(_) | Self::Text(_) | Self::Bool(_) | Self::Error(_) | Self::Name(_) => {}
        }
    }
}

/// The getters: each reads one standard output of any tool, as Cognex's `GetCount` does. A
/// function name and the output (the role) it reads. This is the list to tune: add a line for a
/// new kind of result, delete one that is not used. `GET(Tool, "role")` reads any role.
pub const GETTERS: &[(&str, &str)] = &[
    ("GETCOUNT", "count"),
    ("GETFOUND", "found"),
    ("GETMATCH", "match"),
    ("GETRESULT", "result"),
    ("GETDISTANCE", "distance"),
    ("GETAREA", "area"),
    ("GETWIDTH", "width"),
    ("GETSCALE", "scale"),
    ("GETMEAN", "mean"),
    ("GETMIN", "min"),
    ("GETMAX", "max"),
    ("GETSTDDEV", "stddev"),
    ("GETRMS", "rms"),
    ("GETSCORE", "score"),
    ("GETANGLE", "angle"),
];

/// The name a getter call reads. `GETCOUNT(Blob)` and `GET(Blob, "count")` both read `Blob.count`:
/// every tool gives the same kind of result under the same output name, so one function reads
/// that result of any tool. `None` when the call is not a getter or its first argument is not the
/// name of a tool.
#[must_use]
pub fn getter_name(function: &str, arguments: &[Expr]) -> Option<String> {
    let Some(Expr::Name(tool)) = arguments.first() else {
        return None;
    };
    if tool.contains('.') {
        return None;
    }
    let role = if function == "GET" {
        match arguments {
            [_, Expr::Text(role)] => role.to_ascii_lowercase(),
            _ => return None,
        }
    } else if arguments.len() == 1 {
        let (_, role) = GETTERS.iter().find(|(name, _)| *name == function)?;
        (*role).to_owned()
    } else {
        return None;
    };
    Some(format!("{tool}.{role}"))
}
