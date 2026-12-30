//! MathML Core from the structure tree, for a consumer that draws with a
//! browser's math layout instead of text cells.
//!
//! The tree and the glyph tables are shared with the cell writers, so a
//! formula means the same thing in both: the same arguments, the same
//! script pairing, the same characters for `\mathcal` or `\R`. Geometry is
//! the browser's; nothing here measures cells.

use crate::glyph::{self, accent, arrow, font, large, plain, styled, symbol, Class};
use crate::row;
use crate::scan::Definitions;
use crate::tex;
use crate::tree::{self, invisible, Node, Style, FUNCTIONS};
use serde::Serialize;
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Serialize)]
pub struct MathMl {
    pub mathml: String,
}

/// A `<math>` element, or None if the source is not a formula.
pub fn mathml(raw: &str, display: bool, defs: &Definitions) -> Option<MathMl> {
    let body = tex::body(raw);
    let items = tex::expand(&tex::parse(body)?, defs, 0)?;
    let style = if display { Style::Display } else { Style::Text };
    let inner = if tree::broken(&items) {
        table(&tree::rows(&items)?, "center", style)?
    } else {
        Writer { style }.sequence(&tree::build(&items)?)?
    };
    let block = if display { r#" display="block""# } else { "" };
    Some(MathMl {
        mathml: format!(
            r#"<math xmlns="http://www.w3.org/1998/Math/MathML"{block}>{inner}</math>"#
        ),
    })
}

/// Every text node leaves through here: composed like the cell writers'
/// output (`<` + U+0338 is `≮`), then escaped for XML.
fn escape(text: &str) -> String {
    text.nfc()
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn element(tag: &str, attributes: &str, content: &str) -> String {
    format!("<{tag}{attributes}>{content}</{tag}>")
}

fn mo(text: &str) -> String {
    element("mo", "", &escape(text))
}

/// A token for one character, by what it is: digits are numbers, operators
/// and punctuation are operators, everything else an identifier.
fn token(text: &str) -> String {
    let mut chars = text.chars();
    let (Some(c), None) = (chars.next(), chars.clone().next()) else {
        return element("mi", "", &escape(text));
    };
    if c.is_ascii_digit() {
        element("mn", "", text)
    } else if "()[]{}⟨⟩⌈⌉⌊⌋".contains(c) {
        // TeX grows only \left…\right and \big; MathML would stretch these to
        // the tallest thing in the row, so `f(x)` beside a matrix balloons.
        element("mo", r#" stretchy="false""#, &escape(text))
    } else if "|‖/".contains(c) {
        // Ordinary symbols to TeX, as in |n| and a/b; MathML spaces them as
        // relations unless told.
        element(
            "mo",
            r#" stretchy="false" lspace="0" rspace="0""#,
            &escape(text),
        )
    } else if glyph::class(c).is_some() || "/,;:!?.′″‴".contains(c) {
        mo(text)
    } else if c.is_uppercase() && !c.is_ascii() || text == "∂" || text == "∇" {
        // TeX sets capital Greek upright; MathML would slant a lone letter.
        element("mi", r#" mathvariant="normal""#, &escape(text))
    } else {
        element("mi", "", &escape(text))
    }
}

/// TeX's rule for a binary sign with no operand to its left, as in `(-1`
/// or `= -2`: it is a sign, set tight against what follows. MathML would
/// call it infix and space it as subtraction.
fn unary(written: String, before: Option<&String>) -> String {
    let sign = operator(&written).filter(|sign| {
        let mut chars = sign.chars();
        matches!(
            (chars.next().map(glyph::class), chars.next()),
            (Some(Some(Class::Binary)), None)
        )
    });
    match sign {
        Some(sign) if !before.is_some_and(|before| operand(before)) => {
            element("mo", r#" form="prefix""#, sign)
        }
        _ => written,
    }
}

/// The text of an `<mo>`, already escaped.
fn operator(written: &str) -> Option<&str> {
    let rest = written.strip_prefix("<mo")?;
    let (attributes, rest) = rest.split_once('>')?;
    (attributes.is_empty() || attributes.starts_with(' ')).then_some(rest.strip_suffix("</mo>")?)
}

/// Whether a written element ends an operand; closing delimiters, bars and
/// primes do, like any non-operator.
fn operand(written: &str) -> bool {
    operator(written).map_or(true, |text| {
        [")", "]", "}", "⟩", "⌉", "⌋", "|", "‖", "′", "″", "‴", "!"].contains(&text)
    })
}

#[derive(Clone, Copy)]
struct Writer {
    style: Style,
}

impl Writer {
    /// Nodes as one `<mrow>`, scripts wrapped around their bases.
    fn sequence(self, nodes: &[Node]) -> Option<String> {
        Some(element("mrow", "", &self.elements(nodes, "")?.concat()))
    }

    fn elements(self, nodes: &[Node], prefix: &str) -> Option<Vec<String>> {
        let mut out: Vec<String> = Vec::new();
        // Bases whose scripts are limits under and over them.
        let mut limits: Vec<bool> = Vec::new();
        let mut i = 0;
        while i < nodes.len() {
            let node = &nodes[i];
            i += 1;
            match node {
                Node::Style(style) => {
                    // A declaration holds to the end of the group.
                    let rest = Writer { style: *style }
                        .elements(&nodes[i..], prefix)?
                        .concat();
                    let (display, level) = match style {
                        Style::Display => ("true", 0),
                        Style::Text => ("false", 0),
                        Style::Script => ("false", 1),
                        Style::ScriptScript => ("false", 2),
                    };
                    let attributes = format!(r#" displaystyle="{display}" scriptlevel="{level}""#);
                    out.push(element("mstyle", &attributes, &rest));
                    limits.push(false);
                    break;
                }
                Node::Scripts { sub, sup } => {
                    let base = out.pop().unwrap_or_else(|| element("mrow", "", ""));
                    let stacked = limits.pop().unwrap_or(false);
                    let script = self.script();
                    let written = |slot: &Option<Vec<Node>>| match slot {
                        Some(nodes) => script.sequence(nodes).map(Some),
                        None => Some(None),
                    };
                    let (sub, sup) = (written(sub)?, written(sup)?);
                    let tags = if stacked {
                        ["munder", "mover", "munderover"]
                    } else {
                        ["msub", "msup", "msubsup"]
                    };
                    out.push(match (sub, sup) {
                        (Some(sub), None) => element(tags[0], "", &(base + &sub)),
                        (None, Some(sup)) => element(tags[1], "", &(base + &sup)),
                        (Some(sub), Some(sup)) => element(tags[2], "", &(base + &sub + &sup)),
                        (None, None) => base,
                    });
                    limits.push(false);
                }
                Node::Char(c)
                    if c.is_ascii_digit()
                        || *c == '.' && out.last().is_some_and(|last| last.starts_with("<mn>")) =>
                {
                    // A number is one token: 3.14, not 3 . 1 4.
                    let mut number = String::from(*c);
                    while let Some(Node::Char(d @ ('0'..='9' | '.'))) = nodes.get(i) {
                        number.push(*d);
                        i += 1;
                    }
                    let number: String = number.chars().map(|d| styled(d, prefix)).collect();
                    out.push(element("mn", "", &number));
                    limits.push(false);
                }
                _ => {
                    let (written, stacked) = self.node(node, prefix)?;
                    out.push(unary(written, out.last()));
                    limits.push(stacked);
                }
            }
        }
        Some(out)
    }

    fn script(self) -> Self {
        Writer {
            style: self.style.script(),
        }
    }

    fn row(self, nodes: &[Node], prefix: &str) -> Option<String> {
        Some(element("mrow", "", &self.elements(nodes, prefix)?.concat()))
    }

    /// One node, and whether scripts after it are limits.
    fn node(self, node: &Node, prefix: &str) -> Option<(String, bool)> {
        Some(match node {
            Node::Char('-') => (mo("−"), false),
            Node::Char('~') => (element("mspace", r#" width="0.333em""#, ""), false),
            Node::Char(c) if prefix == "up" && c.is_alphabetic() => (
                element("mi", r#" mathvariant="normal""#, &escape(&c.to_string())),
                false,
            ),
            Node::Char(c) => (token(&styled(*c, prefix)), false),
            Node::Prime(count) => (mo(["′", "″", "‴"].get(count - 1)?), false),
            Node::Group(group) => (self.row(group, prefix)?, false),
            Node::Text { name, .. } if invisible(name) => (String::new(), false),
            Node::Text { name, items } => {
                // MathML trims a token's edge spaces; `\text{ mK}` keeps its own.
                let text = plain(&row::literal(items, name != "texttt")?).replace(' ', "\u{a0}");
                (element("mtext", "", &escape(&text)), false)
            }
            Node::Fence { delimiters, parts } => {
                let mut content = String::new();
                for (k, delimiter) in delimiters.iter().enumerate() {
                    content += &fence(delimiter, k == 0, k + 1 == delimiters.len())?;
                    if let Some(part) = parts.get(k) {
                        content += &self.row(part, prefix)?;
                    }
                }
                (element("mrow", "", &content), false)
            }
            Node::Environment { name, spec, rows } => (environment(name, spec, rows)?, false),
            Node::Command { .. } => self.command(node, prefix)?,
            Node::Style(_) | Node::Scripts { .. } => return None,
        })
    }

    fn command(self, node: &Node, prefix: &str) -> Option<(String, bool)> {
        let Node::Command {
            name,
            star,
            optional,
            args,
            limits,
        } = node
        else {
            return None;
        };
        let name = name.as_str();
        let arg = |k: usize| args.get(k).map(Vec::as_slice);
        let display = self.style == Style::Display;
        let written = match name {
            "mathchoice" => self.row(self.style.choice(args), prefix)?,
            "frac" | "dfrac" | "tfrac" | "cfrac" | "binom" | "dbinom" | "tbinom" => {
                let inner = Writer {
                    style: self.style.fraction(name),
                };
                let parts = inner.row(arg(0)?, prefix)? + &inner.row(arg(1)?, prefix)?;
                let thickness = if name.ends_with("binom") {
                    r#" linethickness="0""#
                } else {
                    ""
                };
                let mut fraction = element("mfrac", thickness, &parts);
                if name.starts_with('d') || name.starts_with('t') || name == "cfrac" {
                    let level = if name.starts_with('t') {
                        "false"
                    } else {
                        "true"
                    };
                    fraction = element("mstyle", &format!(r#" displaystyle="{level}""#), &fraction);
                }
                if name.ends_with("binom") {
                    fraction = element("mrow", "", &(mo("(") + &fraction + &mo(")")));
                }
                fraction
            }
            "sqrt" => match optional {
                Some(degree) => element(
                    "mroot",
                    "",
                    &(self.row(arg(0)?, prefix)?
                        + &Writer {
                            style: Style::ScriptScript,
                        }
                        .row(degree, prefix)?),
                ),
                None => element("msqrt", "", &self.row(arg(0)?, prefix)?),
            },
            "overset" | "stackrel" | "underset" => {
                let tag = if name == "underset" {
                    "munder"
                } else {
                    "mover"
                };
                element(
                    tag,
                    "",
                    &(self.row(arg(1)?, prefix)? + &self.script().row(arg(0)?, prefix)?),
                )
            }
            _ if arrow(name).is_some() => {
                let shaft = element("mo", r#" stretchy="true""#, arrow(name)?[3]);
                let above = self.script().row(arg(0)?, prefix)?;
                match optional {
                    Some(below) => element(
                        "munderover",
                        "",
                        &(shaft + &self.script().row(below, prefix)? + &above),
                    ),
                    None => element("mover", "", &(shaft + &above)),
                }
            }
            // A rule, not a glyph: whether ‾ stretches depends on the math font.
            "overline" => element(
                "mrow",
                r#" style="border-top:0.06em solid;padding-top:0.1em""#,
                &self.row(arg(0)?, prefix)?,
            ),
            "underline" | "underbar" => element(
                "mrow",
                r#" style="border-bottom:0.06em solid;padding-bottom:0.1em""#,
                &self.row(arg(0)?, prefix)?,
            ),
            "overbrace" | "underbrace" => {
                let (tag, mark) = match name {
                    "overbrace" => ("mover", "⏞"),
                    _ => ("munder", "⏟"),
                };
                let mark = element("mo", r#" stretchy="true""#, mark);
                // A brace's note is a limit, set under or over it.
                return Some((
                    element(
                        tag,
                        r#" accent="true""#,
                        &(self.row(arg(0)?, prefix)? + &mark),
                    ),
                    name.ends_with("brace"),
                ));
            }
            // MathML Core has no menclose; a border shows the box.
            "boxed" => element(
                "mrow",
                r#" style="border:1px solid;padding:0.2em""#,
                &self.row(arg(0)?, prefix)?,
            ),
            "cancel" | "bcancel" | "xcancel" => element(
                "mrow",
                r#" style="text-decoration:line-through""#,
                &self.row(arg(0)?, prefix)?,
            ),
            "phantom" | "hphantom" | "vphantom" => {
                element("mphantom", "", &self.row(arg(0)?, prefix)?)
            }
            "label" | "tag" => String::new(),
            "operatorname" | "mathop" => {
                let text = plain(&row::row(arg(0)?, "", self.style)?);
                let stacked = limits.unwrap_or(display && *star || name == "mathop" && display);
                return Some((element("mi", "", &escape(&text)), stacked));
            }
            _ if FUNCTIONS.contains(&name) => {
                let stacked = limits.unwrap_or(
                    display
                        && matches!(
                            name,
                            "lim"
                                | "liminf"
                                | "limsup"
                                | "max"
                                | "min"
                                | "sup"
                                | "inf"
                                | "det"
                                | "gcd"
                                | "Pr"
                        ),
                );
                return Some((element("mi", "", name), stacked));
            }
            "bmod" | "mod" => mo("mod"),
            "pmod" | "pod" => {
                let word = if name == "pmod" {
                    mo("mod")
                } else {
                    String::new()
                };
                element(
                    "mrow",
                    "",
                    &(mo("(") + &word + &self.row(arg(0)?, prefix)? + &mo(")")),
                )
            }
            "hdotsfor" | "dotsfor" => mo("…"),
            "left" | "right" | "middle" => {
                fence(arg(0)?.first()?, name == "left", name == "right")?
            }
            "hspace" | "vspace" => String::new(),
            "," => element("mspace", r#" width="0.1667em""#, ""),
            ":" | ">" => element("mspace", r#" width="0.2222em""#, ""),
            ";" => element("mspace", r#" width="0.2778em""#, ""),
            " " => element("mspace", r#" width="0.333em""#, ""),
            "!" => element("mspace", r#" width="-0.1667em""#, ""),
            "quad" => element("mspace", r#" width="1em""#, ""),
            "qquad" => element("mspace", r#" width="2em""#, ""),
            "{" | "}" | "_" | "%" | "#" | "&" | "$" | "*" => token(name),
            "|" => mo("‖"),
            "not" => match arg(0)? {
                [Node::Char('=')] => mo("≠"),
                other => mo(&(plain(&row::row(other, prefix, self.style)?) + "\u{338}")),
            },
            "SI" | "qty" | "si" | "unit" | "num" | "ang" => {
                // Units are set upright as text; the row writer knows them.
                let text = plain(&row::row(std::slice::from_ref(node), prefix, self.style)?);
                element("mtext", "", &escape(&text))
            }
            "substack" | "\\" | "cr" | "newline" => return None,
            _ => {
                if let Some(symbol) = large(name) {
                    let stacked = limits
                        .unwrap_or(display && !matches!(name, "int" | "iint" | "iiint" | "oint"));
                    let attributes = if stacked || display {
                        r#" largeop="true""#
                    } else {
                        ""
                    };
                    return Some((element("mo", attributes, symbol), stacked));
                } else if let Some(face) = font(name) {
                    self.row(arg(0)?, face)?
                } else if let Some((mark, _)) = accent(name) {
                    let wide = name.starts_with("wide");
                    // The combining circumflex is the hat both Latin Modern
                    // and STIX stretch; their spacing ^ only grows in one.
                    let mark = if wide && mark == '\u{302}' {
                        "\u{302}"
                    } else {
                        spacing(mark)
                    };
                    let stretch = if wide {
                        r#" stretchy="true""#
                    } else {
                        r#" stretchy="false""#
                    };
                    element(
                        "mover",
                        r#" accent="true""#,
                        &(self.row(arg(0)?, prefix)? + &element("mo", stretch, mark)),
                    )
                } else if tree::decorating(name) {
                    let under = name.starts_with("under");
                    let mark = match name {
                        _ if name.contains("leftright") => "↔",
                        _ if name.contains("left") => "←",
                        "Overrightarrow" => "⇒",
                        "widecheck" => "ˇ",
                        _ => "→",
                    };
                    let tag = if under { "munder" } else { "mover" };
                    let mark = element("mo", r#" stretchy="true""#, mark);
                    element(
                        tag,
                        r#" accent="true""#,
                        &(self.row(arg(0)?, prefix)? + &mark),
                    )
                } else if let Some(symbol) = symbol(name) {
                    token(
                        &symbol
                            .chars()
                            .map(|c| styled(c, prefix))
                            .collect::<String>(),
                    )
                } else if name.chars().all(|c| c.is_ascii_alphabetic()) {
                    // Unknown command: the call, name(a,b), as the rows show it.
                    let mut call = element("mi", "", name);
                    for (k, group) in args.iter().enumerate() {
                        call += &mo(if k == 0 { "(" } else { "," });
                        call += &self.row(group, prefix)?;
                    }
                    if !args.is_empty() {
                        call += &mo(")");
                    }
                    element("mrow", "", &call)
                } else {
                    return None;
                }
            }
        };
        Some((written, limits.unwrap_or(false)))
    }
}

/// The spacing form of a combining accent, as MathML sets it over a base.
fn spacing(mark: char) -> &'static str {
    match mark {
        '\u{302}' => "^",
        '\u{303}' => "~",
        '\u{304}' | '\u{305}' => "‾",
        '\u{20d7}' => "→",
        '\u{307}' => "˙",
        '\u{308}' => "¨",
        '\u{306}' => "˘",
        '\u{30c}' => "ˇ",
        '\u{301}' => "´",
        '\u{300}' => "`",
        _ => "^",
    }
}

/// A delimiter that grows with what it encloses; `.` is none.
fn fence(delimiter: &Node, open: bool, close: bool) -> Option<String> {
    let text = match delimiter {
        Node::Char('.') => return Some(String::new()),
        Node::Char(c) => c.to_string(),
        Node::Command { name, .. } => match name.as_str() {
            "{" | "lbrace" => "{".into(),
            "}" | "rbrace" => "}".into(),
            "|" | "Vert" | "lVert" | "rVert" => "‖".into(),
            "vert" | "lvert" | "rvert" => "|".into(),
            other => symbol(other)?.to_string(),
        },
        _ => return None,
    };
    let form = if open {
        "prefix"
    } else if close {
        "postfix"
    } else {
        "infix"
    };
    Some(element(
        "mo",
        &format!(r#" fence="true" stretchy="true" form="{form}""#),
        &escape(&text),
    ))
}

/// Rows of cells as a table; `align` is every column's alignment.
fn table(rows: &[Vec<Vec<Node>>], align: &str, style: Style) -> Option<String> {
    table_with(rows, |_| align, style)
}

fn table_with<'a>(
    rows: &[Vec<Vec<Node>>],
    align: impl Fn(usize) -> &'a str,
    style: Style,
) -> Option<String> {
    let writer = Writer { style };
    let mut out = String::new();
    for row in rows {
        let mut cells = String::new();
        for (c, cell) in row.iter().enumerate() {
            let attributes = format!(r#" style="text-align:{}""#, align(c));
            cells += &element("mtd", &attributes, &writer.row(cell, "")?);
        }
        out += &element("mtr", "", &cells);
    }
    Some(element("mtable", "", &out))
}

/// An alignment is one formula cut at `&`: a right half, then a left half
/// touching it, pairs 2em apart. amsmath opens each left half with `{}`, so
/// `&=` spaces as a relation and `&-` as subtraction; the empty row here
/// does the same for MathML's operator forms.
fn alignment(rows: &[Vec<Vec<Node>>]) -> Option<String> {
    let writer = Writer {
        style: Style::Display,
    };
    let mut out = String::new();
    for row in rows {
        let mut cells = String::new();
        for (c, cell) in row.iter().enumerate() {
            let (style, content) = if c % 2 == 0 {
                let gap = if c == 0 { "0" } else { "2em" };
                (
                    format!("text-align:right;padding:0.2em 0 0.2em {gap}"),
                    writer.row(cell, "")?,
                )
            } else {
                let opened: Vec<Node> = std::iter::once(Node::Group(Vec::new()))
                    .chain(cell.iter().cloned())
                    .collect();
                (
                    "text-align:left;padding:0.2em 0".into(),
                    writer.row(&opened, "")?,
                )
            };
            cells += &element("mtd", &format!(r#" style="{style}""#), &content);
        }
        out += &element("mtr", "", &cells);
    }
    Some(element("mtable", "", &out))
}

fn environment(name: &str, spec: &str, rows: &[Vec<Vec<Node>>]) -> Option<String> {
    let fenced = |open: &str, close: &str, table: String| {
        let side = |text: &str, form: &str| match text {
            "" => String::new(),
            text => element(
                "mo",
                &format!(r#" fence="true" stretchy="true" form="{form}""#),
                text,
            ),
        };
        element(
            "mrow",
            "",
            &(side(open, "prefix") + &table + &side(close, "postfix")),
        )
    };
    let text = Style::Text;
    Some(match name {
        "equation" | "displaymath" | "math" | "gather" | "gathered" | "multline" | "multlined" => {
            table(rows, "center", Style::Display)?
        }
        "align" | "aligned" | "flalign" | "alignat" | "alignedat" | "split" | "eqnarray" => {
            alignment(rows)?
        }
        "cases" | "dcases" => fenced(
            "{",
            "",
            table(
                rows,
                "left",
                if name == "dcases" {
                    Style::Display
                } else {
                    text
                },
            )?,
        ),
        "rcases" => fenced("", "}", table(rows, "left", text)?),
        "matrix" => table(rows, "center", text)?,
        "smallmatrix" | "subarray" | "substack" => table(rows, "center", Style::Script)?,
        "pmatrix" => fenced("(", ")", table(rows, "center", text)?),
        "bmatrix" => fenced("[", "]", table(rows, "center", text)?),
        "Bmatrix" => fenced("{", "}", table(rows, "center", text)?),
        "vmatrix" => fenced("|", "|", table(rows, "center", text)?),
        "Vmatrix" => fenced("‖", "‖", table(rows, "center", text)?),
        "array" => {
            let columns: Vec<&str> = spec
                .chars()
                .filter_map(|c| {
                    Some(match c {
                        'l' => "left",
                        'r' => "right",
                        'c' => "center",
                        _ => return None,
                    })
                })
                .collect();
            table_with(rows, |c| columns.get(c).copied().unwrap_or("center"), text)?
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(tex: &str, display: bool) -> String {
        let defs = crate::scan::definitions(include_str!("prelude.tex"));
        mathml(tex, display, &defs).unwrap().mathml
    }

    #[test]
    fn tex_spacing_survives_mathml_operator_defaults() {
        // A sign after an opening or a relation is tight; subtraction is not.
        let signs = written(r"(-1-1)=-2", false);
        assert_eq!(signs.matches(r#"<mo form="prefix">−</mo>"#).count(), 2);
        assert_eq!(signs.matches("<mo>−</mo>").count(), 1);
        // Plain delimiters keep their size; only \left…\right grows.
        let fences = written(r"f(x)+\left(\frac ab\right)", true);
        assert!(fences.contains(r#"<mo stretchy="false">(</mo>"#));
        assert!(fences.contains(r#"stretchy="true" form="prefix">(</mo>"#));
        // Bars and solidus are ordinary to TeX.
        assert!(written("|n|/2", false).contains(r#"lspace="0" rspace="0">/</mo>"#));
        // amsmath's `{}` before a left half: `&=` relates, `&-` subtracts.
        let aligned = written(r"\begin{aligned}a&=b\\&-c\end{aligned}", true);
        assert!(aligned.contains("<mrow></mrow><mo>=</mo>"));
        assert!(aligned.contains("<mrow></mrow><mo>−</mo>"));
    }

    #[test]
    fn text_and_struck_signs_stay_well_formed() {
        assert!(written(r"21\text{--}70\text{ mK}", false).contains("<mtext>\u{a0}mK</mtext>"));
        let struck = written(r"\not<\not>", false);
        assert!(struck.contains("<mo>≮</mo><mo>≯</mo>"), "{struck}");
    }

    #[test]
    fn scripts_and_styles_come_from_the_tree() {
        assert_eq!(written("V_g^2", false), written("V^2_g", false));
        assert!(written("V_{g^2}", false).contains("<msub><mi>V</mi><mrow><msup>"));
        // \mathchoice takes the branch of its style, scripts included.
        let choice = written(r"\mathchoice{D}{T}{S}{s}_{\mathchoice{D}{T}{S}{s}}", true);
        assert!(
            choice.contains("<msub><mrow><mi>D</mi></mrow><mrow><mrow><mi>S</mi>"),
            "{choice}"
        );
        assert!(written(r"\sum_{i}^{n}", true).contains("<munderover>"));
        assert!(written(r"\sum_{i}^{n}", false).contains("<msubsup>"));
    }
}
