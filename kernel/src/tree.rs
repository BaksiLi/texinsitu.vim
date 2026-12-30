//! Mathematical structure: what each part of a formula is, before anyone
//! decides how it looks.
//!
//! The tree is the one place that knows which arguments a command owns, which
//! base a script attaches to, and where an environment's rows and cells are.
//! The writers (`row`, `layout`, `mathml`) interpret nodes; none of them reads
//! TeX tokens or guesses how far a command reaches.

use crate::glyph::{self, accent, arrow, font, large};
use crate::tex::{
    self, blank, next, peek, Item,
    Item::{Ch, Cmd, Param},
};

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    /// A character typed in math: a letter, digit, operator or punctuation.
    Char(char),
    /// Primes typed together: `f''` has two.
    Prime(usize),
    Group(Vec<Node>),
    /// The scripts of the node before it. They stay beside their base, as
    /// TeX writes them, so a writer always meets the base first. Both slots
    /// are filled at once, whatever order they were typed in.
    Scripts {
        sub: Option<Vec<Node>>,
        sup: Option<Vec<Node>>,
    },
    /// `\displaystyle` and its kin, holding to the end of the group.
    Style(Style),
    /// A command with the arguments it owns. `limits` records a following
    /// `\limits` (true) or `\nolimits` (false), which belongs to this operator.
    Command {
        name: String,
        star: bool,
        optional: Option<Vec<Node>>,
        args: Vec<Vec<Node>>,
        limits: Option<bool>,
    },
    /// An argument read in text mode, by its own rules for spaces, dashes
    /// and accents: `\text{…}`, `\intertext{…}`, a siunitx unit.
    Text {
        name: String,
        items: Vec<Item>,
    },
    /// `\left`, any `\middle`s and `\right`: one delimiter more than parts.
    Fence {
        delimiters: Vec<Node>,
        parts: Vec<Vec<Node>>,
    },
    /// `\begin{name}…\end{name}` cut into rows of cells; `spec` holds an
    /// array's column letters.
    Environment {
        name: String,
        spec: String,
        rows: Vec<Vec<Vec<Node>>>,
    },
}
use Node::*;

impl Node {
    /// The command's name, or "" for any other node.
    pub fn name(&self) -> &str {
        match self {
            Command { name, .. } => name,
            _ => "",
        }
    }

    /// A command's arguments; none for any other node.
    pub fn args(&self) -> &[Vec<Node>] {
        match self {
            Command { args, .. } => args,
            _ => &[],
        }
    }

    fn bare(name: &str, args: Vec<Vec<Node>>) -> Node {
        Command {
            name: name.into(),
            star: false,
            optional: None,
            args,
            limits: None,
        }
    }
}

/// Relative math size, independent of whether the consumer can change fonts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Display,
    Text,
    Script,
    ScriptScript,
}

impl Style {
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "displaystyle" => Self::Display,
            "textstyle" => Self::Text,
            "scriptstyle" => Self::Script,
            "scriptscriptstyle" => Self::ScriptScript,
            _ => return None,
        })
    }

    pub fn script(self) -> Self {
        match self {
            Self::Display | Self::Text => Self::Script,
            Self::Script | Self::ScriptScript => Self::ScriptScript,
        }
    }

    pub fn fraction(self, name: &str) -> Self {
        match name {
            "dfrac" | "dbinom" | "cfrac" => Self::Text,
            "tfrac" | "tbinom" => Self::Script,
            _ if self == Self::Display => Self::Text,
            _ => self.script(),
        }
    }

    pub fn small(self) -> bool {
        matches!(self, Self::Script | Self::ScriptScript)
    }

    /// The `\mathchoice` branch for this style; the others take no room.
    pub fn choice(self, branches: &[Vec<Node>]) -> &[Node] {
        let order = [Self::Display, Self::Text, Self::Script, Self::ScriptScript];
        &branches[order.iter().position(|style| *style == self).unwrap()]
    }
}

pub const FUNCTIONS: &[&str] = &[
    "sin", "cos", "tan", "cot", "sec", "csc", "arcsin", "arccos", "arctan", "sinh", "cosh", "tanh",
    "coth", "log", "ln", "lg", "exp", "det", "dim", "ker", "deg", "arg", "gcd", "hom", "lim",
    "liminf", "limsup", "max", "min", "sup", "inf", "Pr",
];

/// Font size and switch commands that change nothing a cell can show.
const IGNORED: &[&str] = &[
    "big",
    "Big",
    "bigg",
    "Bigg",
    "bigl",
    "bigr",
    "Bigl",
    "Bigr",
    "bigm",
    "biggl",
    "biggr",
    "Biggl",
    "Biggr",
    "nonumber",
    "notag",
    "rm",
    "it",
    "bf",
    "sf",
    "tt",
    "cal",
    "em",
    "sl",
    "sc",
    "tiny",
    "scriptsize",
    "footnotesize",
    "small",
    "normalsize",
    "large",
    "Large",
    "LARGE",
    "huge",
    "Huge",
    "itshape",
    "bfseries",
    "upshape",
    "mdseries",
    "normalfont",
    "rmfamily",
    "sffamily",
    "ttfamily",
];

/// TeX that reads files or defines things is not a formula, whatever it shows.
const PROGRAM: &[&str] = &[
    "input",
    "include",
    "includegraphics",
    "write",
    "immediate",
    "openout",
    "openin",
    "read",
    "def",
    "gdef",
    "edef",
    "xdef",
    "let",
    "csname",
    "endcsname",
    "expandafter",
    "catcode",
    "usepackage",
    "documentclass",
    "end",
    "newcommand",
    "renewcommand",
];

/// Commands written in text mode.
const TEXT: &[&str] = &[
    "text",
    "mbox",
    "textrm",
    "hbox",
    "intertext",
    "shortintertext",
    "textsf",
    "textit",
    "texttt",
    "textup",
    "textnormal",
    "textsl",
    "emph",
];

pub fn ignored(name: &str) -> bool {
    IGNORED.contains(&name)
}

pub fn invisible(name: &str) -> bool {
    matches!(name, "phantom" | "vphantom" | "hphantom" | "label" | "tag")
}

/// Accents drawn over or under their argument, beyond the combining marks.
pub fn decorating(name: &str) -> bool {
    matches!(
        name,
        "widecheck"
            | "overrightarrow"
            | "overleftarrow"
            | "overleftrightarrow"
            | "Overrightarrow"
            | "overleftharpoon"
            | "overrightharpoon"
            | "underrightarrow"
            | "underleftarrow"
            | "underleftrightarrow"
    ) || glyph::symbol(name).and_then(glyph::combining).is_some()
}

/// What a command takes after its name: (star, optional, math arguments).
/// siunitx's commands also take a unit in text mode, after these.
fn shape(name: &str) -> (bool, bool, usize) {
    match name {
        "frac" | "dfrac" | "tfrac" | "cfrac" | "binom" | "dbinom" | "tbinom" | "overset"
        | "stackrel" | "underset" => (false, false, 2),
        "sqrt" | "ang" | "hdotsfor" | "dotsfor" => (false, true, 1),
        "SI" | "qty" => (false, true, 1),
        "hspace" | "vspace" | "operatorname" => (true, false, 1),
        "mathchoice" => (false, false, 4),
        "phantom" | "vphantom" | "hphantom" | "mathop" | "pod" | "pmod" | "num" | "overline"
        | "underline" | "underbar" | "boxed" | "cancel" | "bcancel" | "xcancel" | "overbrace"
        | "underbrace" | "not" => (false, false, 1),
        _ if arrow(name).is_some() => (false, true, 1),
        _ if font(name).is_some() || accent(name).is_some() || decorating(name) => {
            (false, false, 1)
        }
        _ => (false, false, 0),
    }
}

/// The structure of expanded math, or None if it is not a formula.
pub fn build(items: &[Item]) -> Option<Vec<Node>> {
    let mut out: Vec<Node> = Vec::new();
    let mut i = 0;
    while let Some(item) = peek(items, i) {
        match item {
            Ch('^' | '_') => {
                let (mut sub, mut sup) = (None, None);
                while let Some(Ch(c @ ('_' | '^'))) = peek(items, i) {
                    let slot = if *c == '_' { &mut sub } else { &mut sup };
                    next(items, &mut i);
                    if slot.is_some() {
                        return None; // A double script.
                    }
                    *slot = Some(argument(items, &mut i)?);
                }
                out.push(Scripts { sub, sup });
            }
            Cmd(name) if name == "limits" || name == "nolimits" => {
                let value = name == "limits";
                next(items, &mut i);
                if let Some(Command { limits, .. }) = out.last_mut() {
                    *limits = Some(value);
                }
            }
            Cmd(name) if IGNORED.contains(&name.as_str()) => {
                next(items, &mut i);
            }
            _ => out.push(term(items, &mut i)?),
        }
    }
    Some(out)
}

/// One node at `i`, with everything it owns.
fn term(items: &[Item], i: &mut usize) -> Option<Node> {
    Some(match next(items, i)? {
        Item::Group(group) => Group(build(&group)?),
        Ch('\'') => {
            let mut count = 1;
            while items.get(*i) == Some(&Ch('\'')) {
                count += 1;
                *i += 1;
            }
            Prime(count)
        }
        Ch('^' | '_' | '&' | '#' | '$') | Param(_) => return None,
        Ch(c) => Char(c),
        Cmd(name) => match Style::named(&name) {
            Some(style) => Node::Style(style),
            None => command(name, items, i)?,
        },
    })
}

/// A mandatory argument: a group's contents, or one node with what it owns,
/// as in `x_\mathrm{eff}`.
fn argument(items: &[Item], i: &mut usize) -> Option<Vec<Node>> {
    match peek(items, *i)? {
        Item::Group(group) => {
            let group = build(group)?;
            next(items, i);
            Some(group)
        }
        Ch('^' | '_') => None,
        _ => Some(vec![term(items, i)?]),
    }
}

/// A text-mode argument, as items.
fn text(items: &[Item], i: &mut usize) -> Option<Vec<Item>> {
    Some(match next(items, i)? {
        Item::Group(group) => group,
        item => vec![item],
    })
}

fn command(name: String, items: &[Item], i: &mut usize) -> Option<Node> {
    match name.as_str() {
        "left" => return fence(items, i),
        "begin" => return environment(items, i),
        // Rows of limits under one operator.
        "substack" => {
            let body = tex::argument(items, i)?;
            return Some(Environment {
                name: name.clone(),
                spec: String::new(),
                rows: rows(&body)?,
            });
        }
        _ if PROGRAM.contains(&name.as_str()) => return None,
        _ if TEXT.contains(&name.as_str()) => {
            return Some(Text {
                items: text(items, i)?,
                name,
            })
        }
        // A label is a key, not math: `eq:E_J` has no subscript.
        "label" | "tag" => {
            if peek(items, *i) == Some(&Ch('*')) {
                next(items, i);
            }
            let key = Text {
                items: text(items, i)?,
                name: name.clone(),
            };
            return Some(Node::bare(&name, vec![vec![key]]));
        }
        "si" | "unit" => {
            let unit = Text {
                items: text(items, i)?,
                name: name.clone(),
            };
            return Some(Node::bare(&name, vec![vec![unit]]));
        }
        // A length such as -2em: sign, number, unit.
        "kern" | "mkern" | "hskip" | "mskip" => {
            while matches!(items.get(*i), Some(Ch('-' | '+' | '.' | '0'..='9' | ' '))) {
                *i += 1;
            }
            for _ in 0..2 {
                if matches!(items.get(*i), Some(Ch(c)) if c.is_ascii_alphabetic()) {
                    *i += 1;
                }
            }
            return Some(Group(Vec::new()));
        }
        "\\" | "cr" | "newline" => {
            if peek(items, *i) == Some(&Ch('*')) {
                next(items, i);
            }
            tex::optional(items, i);
            return Some(Node::bare(&name, Vec::new()));
        }
        "right" | "middle" => return Some(Node::bare(&name, vec![vec![term(items, i)?]])),
        _ => {}
    }
    let (star, optional, count) = shape(&name);
    let star = star && peek(items, *i) == Some(&Ch('*'));
    if star {
        next(items, i);
    }
    let optional = match optional.then(|| tex::optional(items, i)).flatten() {
        Some(items) => Some(build(&items)?),
        None => None,
    };
    let mut args = Vec::new();
    for _ in 0..count {
        args.push(argument(items, i)?);
    }
    if name == "SI" || name == "qty" {
        args.push(vec![Text {
            items: text(items, i)?,
            name: "unit".into(),
        }]);
    }
    let known = count > 0
        || glyph::symbol(&name).is_some()
        || large(&name).is_some()
        || FUNCTIONS.contains(&name.as_str())
        || ["bmod", "mod", "quad", "qquad"].contains(&name.as_str())
        || !name.chars().all(|c| c.is_ascii_alphabetic());
    if !known {
        // An unknown command is shown as a call, name(a,b): its arguments
        // are the groups written directly after it.
        while let Some(Item::Group(group)) = items.get(*i) {
            *i += 1;
            args.push(build(group)?);
        }
    }
    Some(Command {
        name,
        star,
        optional,
        args,
        limits: None,
    })
}

/// `\left` at `i`: parts split at `\middle`, through the matching `\right`.
/// Without one, the delimiter stands alone, as it would in a row.
fn fence(items: &[Item], i: &mut usize) -> Option<Node> {
    let mut delimiters = vec![term(items, i)?];
    let mut parts = Vec::new();
    let (mut from, mut j, mut depth) = (*i, *i, 0);
    while let Some(item) = items.get(j) {
        j += 1;
        match item {
            Cmd(name) if name == "left" => depth += 1,
            Cmd(name) if name == "right" && depth > 0 => depth -= 1,
            Cmd(name) if (name == "right" || name == "middle") && depth == 0 => {
                parts.push(build(&items[from..j - 1])?);
                delimiters.push(term(items, &mut j)?);
                from = j;
                if name == "right" {
                    *i = j;
                    return Some(Fence { delimiters, parts });
                }
            }
            _ => {}
        }
    }
    Some(Node::bare("left", vec![delimiters]))
}

/// The text of an environment name argument.
fn name_of(items: &[Item]) -> Option<String> {
    items
        .iter()
        .map(|item| if let Ch(c) = item { Some(*c) } else { None })
        .collect()
}

/// `\begin{name}` at `i`, through its `\end`.
fn environment(items: &[Item], i: &mut usize) -> Option<Node> {
    let name = name_of(&tex::argument(items, i)?)?;
    let start = *i;
    let mut depth = 0;
    let end = loop {
        match items.get(*i)? {
            Cmd(word) if word == "begin" => depth += 1,
            Cmd(word) if word == "end" && depth == 0 => break *i,
            Cmd(word) if word == "end" => depth -= 1,
            _ => {}
        }
        *i += 1;
    };
    *i = end + 1;
    if name_of(&tex::argument(items, i)?)? != name {
        return None;
    }
    let body = &items[start..end];
    let base = name.trim_end_matches('*');
    // Arguments: a position [t], a column count {2} or a column spec {lcr}.
    let mut j = 0;
    let mut spec = String::new();
    if [
        "aligned",
        "alignedat",
        "gathered",
        "array",
        "subarray",
        "matrix",
        "pmatrix",
        "bmatrix",
        "Bmatrix",
        "vmatrix",
        "Vmatrix",
        "smallmatrix",
        "multlined",
    ]
    .contains(&base)
    {
        tex::optional(body, &mut j);
    }
    if ["alignat", "alignedat", "array", "subarray"].contains(&base) {
        spec = name_of(&tex::argument(body, &mut j)?).unwrap_or_default();
    }
    Some(Environment {
        name: base.to_string(),
        spec,
        rows: rows(&body[j..])?,
    })
}

/// Rows of cells, cut at `\\` and `&` outside nested environments.
pub fn rows(body: &[Item]) -> Option<Vec<Vec<Vec<Node>>>> {
    let mut rows = vec![vec![Vec::new()]];
    let mut depth = 0;
    let mut i = 0;
    while i < body.len() {
        let item = &body[i];
        i += 1;
        match item {
            Cmd(name) if name == "begin" => depth += 1,
            Cmd(name) if name == "end" => depth -= 1,
            _ => {}
        }
        if depth > 0 || matches!(item, Cmd(name) if name == "end") {
            rows.last_mut()?.last_mut()?.push(item.clone());
            continue;
        }
        match item {
            Ch('&') => rows.last_mut()?.push(Vec::new()),
            Cmd(name) if name == "\\" || name == "cr" || name == "newline" => {
                if peek(body, i) == Some(&Ch('*')) {
                    next(body, &mut i);
                }
                tex::optional(body, &mut i);
                rows.push(vec![Vec::new()]);
            }
            Cmd(name) if ["hline", "midrule", "toprule", "bottomrule"].contains(&name.as_str()) => {
            }
            Cmd(name) if name == "intertext" || name == "shortintertext" => {
                // Text between rows: a row of its own, outside the columns.
                let text = tex::argument(body, &mut i)?;
                rows.last_mut()?
                    .last_mut()?
                    .extend([Cmd(name.clone()), Item::Group(text)]);
                rows.push(vec![Vec::new()]);
            }
            Cmd(name) if name == "noalign" => return None,
            other => rows.last_mut()?.last_mut()?.push(other.clone()),
        }
    }
    let empty = |row: &Vec<Vec<Item>>| row.iter().all(|cell| cell.iter().all(blank));
    if rows.len() > 1 && empty(rows.last()?) {
        rows.pop(); // A final \\ ends the last row; it adds none.
    }
    rows.iter()
        .map(|row| row.iter().map(|cell| build(cell)).collect())
        .collect()
}

/// Whether math is broken into rows at its top level, as KaTeX allows.
pub fn broken(items: &[Item]) -> bool {
    let mut depth = 0i32;
    items.iter().any(|item| match item {
        Cmd(c) if c == "begin" => {
            depth += 1;
            false
        }
        Cmd(c) if c == "end" => {
            depth -= 1;
            false
        }
        Cmd(c) => depth == 0 && (c == "\\" || c == "newline"),
        _ => false,
    })
}

/// Text set between the rows of an alignment.
pub fn interjection(cell: &[Node]) -> bool {
    matches!(cell.first(), Some(Text { name, .. }) if name == "intertext" || name == "shortintertext")
}
