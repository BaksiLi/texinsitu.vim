//! A formula on one row of text cells: inline math, and the flat runs of
//! display math between its drawn blocks.
//!
//! The writer walks the structure tree left to right. Spacing follows TeX's
//! atom classes as far as a cell can show them; characters come from
//! `glyph`. Anything this cannot write gives `None`, and the source stays.

use crate::glyph::{
    self, accent, arrow, combining, font, large, marked, marked_scripts, plain, script_kind,
    styled, symbol, text_accent, width, Class, Kind, Line, Row, SUB, SUB_LETTERS, SUP, SUP_LETTERS,
};
use crate::scan::Definitions;
use crate::tex::{self, Item, Item::*};
use crate::tree::{self, invisible, Node, Style, FUNCTIONS};
use serde::Serialize;
use unicode_width::UnicodeWidthChar;

#[derive(Debug, Serialize)]
pub struct Inline {
    pub segments: Row,
    pub width: usize,
}

/// Write math as one row.
pub fn row(nodes: &[Node], prefix: &str, style: Style) -> Option<Row> {
    Some(words(nodes, prefix, style, None)?.0)
}

/// Write a run of display math, its operators set apart as TeX sets them.
/// Everything smaller (scripts, fraction parts, matrix cells) and inline math
/// is written by `row`, without that space.
pub fn spaced(nodes: &[Node], style: Style, around: Around) -> Option<Row> {
    Some(words(nodes, "", style, Some(around))?.0)
}

/// What a run of display math stands between.
#[derive(Clone, Copy, Default)]
pub struct Around {
    pub before: bool,
    /// What stands before is an operand, not an operator awaiting one.
    pub operand: bool,
    pub after: bool,
}

/// The class of a piece that is a single operator, however it was written:
/// `=`, `\\not\\sim`, `\\mathrel{:=}` or a macro for one.
fn class(piece: &str) -> Option<Class> {
    if piece == ":" || piece == ":=" {
        return Some(Class::Relation);
    }
    let mut chars = piece.chars().filter(|c| c.width() != Some(0));
    match (chars.next(), chars.next()) {
        (Some(c), None) => glyph::class(c),
        _ => None,
    }
}

/// A row, and whether it ends with an operator name: a defined operator
/// expands to a group, and the letter after the group is still set apart.
fn words(
    nodes: &[Node],
    prefix: &str,
    mut style: Style,
    around: Option<Around>,
) -> Option<(Row, bool)> {
    let mut out = Line::default();
    let Around {
        before,
        mut operand,
        after,
    } = around.unwrap_or_default();
    // A space is owed after `last`; an opening bracket takes none inside it.
    let (mut owed, mut opened, mut last) = (false, false, None);
    let mut operator = false;
    let mut i = 0;
    while i < nodes.len() {
        let node = &nodes[i];
        i += 1;
        let mut piece = Line::default();
        match node {
            Node::Style(next) => {
                style = *next;
                continue;
            }
            Node::Scripts { sub, sup } => {
                for (c, arg) in [('_', sub), ('^', sup)] {
                    if let Some(arg) = arg {
                        let (text, kind) = scripted(c, arg, prefix, style.script())?;
                        out.push(&text, kind);
                    }
                }
                continue; // An operator name keeps its spacing past its scripts.
            }
            _ => {}
        }
        if operator && starts_word(node) {
            out.push(" ", Kind::Text);
        }
        operator = false;
        match node {
            Node::Prime(count) => piece.push(["′", "″", "‴"].get(count - 1)?, Kind::Text),
            Node::Char(':') if !style.small() => {
                if nodes.get(i) == Some(&Node::Char('=')) {
                    i += 1;
                    piece.push(":=", Kind::Text);
                } else {
                    piece.push(" : ", Kind::Text); // A relation, set apart.
                }
            }
            Node::Char('~') => piece.push(" ", Kind::Text),
            Node::Char('-') => piece.push("−", Kind::Text), // The minus sign, as UTR #25 asks.
            Node::Char(c) => piece.push(&styled(*c, prefix), Kind::Text),
            Node::Group(group) => {
                let (value, ends) = words(group, prefix, style, around.map(|_| Around::default()))?;
                piece.extend(value);
                operator = ends;
            }
            Node::Text { name, items } => piece.extend(literal(items, name != "texttt")?),
            Node::Fence { delimiters, parts } => {
                for (k, delimiter) in delimiters.iter().enumerate() {
                    if delimiter != &Node::Char('.') {
                        command(&mut piece, delimiter, None, prefix, style)?;
                    }
                    if let Some(part) = parts.get(k) {
                        let (value, ends) = words(part, prefix, style, None)?;
                        piece.extend(value);
                        operator = ends;
                    }
                }
            }
            Node::Command { .. } => {
                operator = command(&mut piece, node, nodes.get(i), prefix, style)?
            }
            Node::Environment { .. } | Node::Style(_) | Node::Scripts { .. } => return None,
        }
        // TeX sets an operator name apart from the operand before it too.
        if operator && ends_operand(&out.0, operand) {
            out.push(" ", Kind::Text);
        }
        if around.is_none() {
            out.extend(piece.0);
            continue;
        }
        let text = plain(&piece.0);
        let core = text.trim();
        let ends_blank = out.0.last().is_some_and(|(text, _)| text.ends_with(' '));
        if core.is_empty() {
            // An explicit thin space and an operator's own are one cell.
            if text != " " || !ends_blank {
                out.extend(piece.0);
            }
            owed &= text.is_empty();
            continue;
        }
        let kind = class(core);
        let apart = match kind {
            Some(Class::Relation) => (before || !out.0.is_empty()) && !opened,
            Some(Class::Binary) => operand,
            None => false,
        };
        // `<=` is one relation typed as two.
        let joined = last == Some(Class::Relation) && kind == last;
        if (owed || apart) && !joined && !ends_blank {
            out.push(" ", Kind::Text);
        }
        if kind.is_some() {
            out.push(core, Kind::Text);
        } else {
            out.extend(piece.0);
        }
        owed = apart || kind == Some(Class::Relation);
        opened = core.ends_with(['(', '[', '{', '⟨', '⌈', '⌊', ',', ';']);
        let large = large(node.name()).is_some();
        operand = kind.is_none() && !opened && !operator && !large;
        last = kind;
    }
    if owed && after {
        out.push(" ", Kind::Text);
    }
    Some((out.0, operator))
}

/// Whether a row ends with an operand; `before` answers for an empty one.
fn ends_operand(row: &Row, before: bool) -> bool {
    let last = row
        .iter()
        .flat_map(|(text, _)| text.chars())
        .filter(|c| c.width() != Some(0))
        .last();
    last.map_or(before, |c| c.is_alphanumeric() || ")]}′″‴".contains(c))
}

/// Whether what follows a fraction on its row multiplies it: `a/b` before `c`
/// would read as a/(bc).
fn multiplies(node: Option<&Node>) -> bool {
    match node {
        Some(Node::Char(c)) => c.is_alphanumeric() || "([".contains(*c),
        Some(Node::Group(group)) => multiplies(group.first()),
        Some(Node::Scripts { .. } | Node::Fence { .. }) => true,
        Some(Node::Command { name, .. }) => {
            matches!(
                name.as_str(),
                "frac" | "dfrac" | "tfrac" | "cfrac" | "sqrt" | "{"
            ) || font(name).or(large(name)).is_some()
                || accent(name).is_some()
                || symbol(name).is_some_and(|symbol| {
                    symbol.starts_with(|c: char| c.is_alphanumeric() || "∂∇⟨".contains(c))
                })
        }
        _ => false,
    }
}

/// Whether `node` begins with a letter, digit or named symbol: `\sin x` and
/// `\sin{x}` both set the argument apart from the operator name.
fn starts_word(node: &Node) -> bool {
    match node {
        Node::Char(c) => c.is_alphanumeric(),
        Node::Command { name, .. } => {
            name.chars().all(|c| c.is_ascii_alphabetic()) && name != "right"
        }
        Node::Text { .. } | Node::Environment { .. } => true,
        Node::Group(group) => group.first().is_some_and(starts_word),
        _ => false,
    }
}

/// A script as one segment: digits and signs as Unicode script characters,
/// anything else as styled text.
pub fn scripted(c: char, argument: &[Node], prefix: &str, style: Style) -> Option<(String, Kind)> {
    if prefix.is_empty() && glyph::script_letters() {
        if let Some(letters) = script_letters(c, argument, style) {
            return Some((letters, Kind::Text));
        }
    }
    compact_script(c, &row(argument, prefix, style)?)
}

/// A script of variables, digits and signs in Unicode script characters, if
/// each has one. Words (`\mathrm`, `\text`, `\max`) do not qualify: `ₘₐₓ` is
/// harder to read than `max`. Written in math italic, only variables change
/// their characters, which is how they are told from words here.
fn script_letters(c: char, argument: &[Node], style: Style) -> Option<String> {
    let (signs, (from, to)) = if c == '^' {
        (&SUP, SUP_LETTERS)
    } else {
        (&SUB, SUB_LETTERS)
    };
    let row = row(argument, "mit", style)?;
    if row.iter().any(|(_, kind)| *kind != Kind::Text) {
        return None;
    }
    plain(&row)
        .chars()
        .map(|v| {
            let sign = signs.iter().find(|(from, _)| *from == v).map(|(_, to)| *to);
            sign.or_else(|| {
                let mut letters = from.chars().zip(to.chars());
                letters
                    .find(|(from, _)| styled(*from, "mit").chars().eq([v]))
                    .map(|(_, to)| to)
            })
        })
        .collect::<Option<String>>()
        .filter(|letters| !letters.is_empty())
}

/// One-row scripts cannot carry a second level of Vim styling. Keep that
/// level's direction and scope explicit instead of flattening `i_j` to `ij`.
/// When the inner script ends the expression, a change in direction can
/// masquerade as a second attachment on the base: V_{g^2} versus V_g^2.
/// Small parentheses keep the scope visible even without highlighting.
fn compact_script(c: char, row: &Row) -> Option<(String, Kind)> {
    let value = compact(row);
    let table = if c == '^' { &SUP } else { &SUB };
    let mapped: Option<String> = value
        .chars()
        .map(|v| table.iter().find(|(from, _)| *from == v).map(|(_, to)| *to))
        .collect();
    Some(if value.is_empty() {
        return None;
    } else if c == '^' && value == "∘" {
        ("°".into(), Kind::Text) // ^\circ is how TeX writes a degree.
    } else if value.chars().all(|v| "′″‴".contains(v)) {
        (value, Kind::Text)
    } else if let Some(mapped) = mapped {
        (mapped, Kind::Text)
    } else {
        let (kind, opposite, open, close) = if c == '^' {
            (Kind::Sup, Kind::Sub, '⁽', '⁾')
        } else {
            (Kind::Sub, Kind::Sup, '₍', '₎')
        };
        // A full-size sign can escape visually from a script in monochrome.
        // Keep numeric scripts and variable names as small as before.
        let expression = c == '^'
            && value.chars().count() > 1
            && row.iter().any(|(text, k)| {
                *k == Kind::Text
                    && text
                        .chars()
                        .any(|ch| ch == '/' || glyph::spacing_operator(ch))
            });
        if expression
            || matches!(row.last(), Some((text, Kind::Text))
            if text.ends_with(|ch| script_kind(ch) == opposite))
        {
            (format!("{open}{value}{close}"), kind)
        } else {
            (value, kind)
        }
    })
}

fn compact(row: &Row) -> String {
    row.iter()
        .map(|(text, kind)| match kind {
            Kind::Text | Kind::Rule => text.clone(),
            // Small parentheses already encode both the scope and its direction.
            Kind::Sub if text.starts_with('₍') && text.ends_with('₎') => text.clone(),
            Kind::Sup if text.starts_with('⁽') && text.ends_with('⁾') => text.clone(),
            Kind::Sub => format!("_({text})"),
            Kind::Sup => format!("^({text})"),
        })
        .collect()
}

/// Write one command; true when it is an operator name, which a following
/// letter is set apart from. `following` is the node after it on the row.
pub(crate) fn command(
    out: &mut Line,
    node: &Node,
    following: Option<&Node>,
    prefix: &str,
    style: Style,
) -> Option<bool> {
    let Node::Command {
        name,
        optional,
        args,
        ..
    } = node
    else {
        // A delimiter typed as a character.
        let Node::Char(c) = node else { return None };
        out.push(&c.to_string(), Kind::Text);
        return Some(false);
    };
    let name = name.as_str();
    let text = |out: &mut Line, value: &str| out.push(value, Kind::Text);
    let arg = |k: usize| args.get(k).map(Vec::as_slice);
    match name {
        "mathchoice" => {
            let (value, operator) = words(style.choice(args), prefix, style, None)?;
            out.extend(value);
            return Some(operator);
        }
        "frac" | "dfrac" | "tfrac" | "cfrac" => {
            // Compound operands are parenthesized: a/(b+c), never a/(N_b).
            let operand = |nodes: &[Node]| -> Option<Row> {
                let value = row(nodes, prefix, style.fraction(name))?;
                let compound = plain(&value).chars().any(|c| {
                    !(c.is_alphanumeric() || c == '_' || ('\u{300}'..='\u{36f}').contains(&c))
                });
                Some(if compound {
                    [
                        vec![("(".into(), Kind::Text)],
                        value,
                        vec![(")".into(), Kind::Text)],
                    ]
                    .concat()
                } else {
                    value
                })
            };
            let numerator = operand(arg(0)?)?;
            let denominator = operand(arg(1)?)?;
            // A small number is one character, except in a script, where it
            // would look like a full-size factor.
            let vulgar = match (plain(&numerator).as_str(), plain(&denominator).as_str()) {
                _ if style.small() => None,
                ("1", "2") => Some("½"),
                ("1", "3") => Some("⅓"),
                ("2", "3") => Some("⅔"),
                ("1", "4") => Some("¼"),
                ("3", "4") => Some("¾"),
                _ => None,
            };
            if let Some(vulgar) = vulgar {
                text(out, vulgar);
                return Some(false);
            }
            let grouped = multiplies(following);
            if grouped {
                text(out, "(");
            }
            out.extend(numerator);
            text(out, "/");
            out.extend(denominator);
            if grouped {
                text(out, ")");
            }
        }
        "sqrt" => {
            let radicand = row(arg(0)?, prefix, style)?;
            let degree = match optional {
                Some(degree) => compact(&row(degree, prefix, Style::ScriptScript)?),
                None => String::new(),
            };
            match glyph::radical(&degree) {
                Some(symbol) => text(out, symbol),
                None => text(out, &format!("[{degree}]√")),
            }
            let grouped =
                !glyph::single_symbol(&radicand) || matches!(following, Some(Node::Scripts { .. }));
            if grouped {
                text(out, "(");
            }
            out.extend(radicand);
            if grouped {
                text(out, ")");
            }
        }
        "hspace" => text(out, " "),
        "vspace" => {}
        "overline" | "underline" | "underbar" => {
            let mark = if name == "overline" {
                '\u{305}'
            } else {
                '\u{332}'
            };
            out.extend(marked(row(arg(0)?, prefix, style)?, mark));
        }
        "mathop" => {
            out.extend(row(arg(0)?, prefix, style)?);
            return Some(true);
        }
        // Stacked notes go to scripts on a row.
        "overset" | "stackrel" | "underset" => {
            out.extend(row(arg(1)?, prefix, style)?);
            let c = if name == "underset" { '_' } else { '^' };
            let (value, kind) = scripted(c, arg(0)?, prefix, style.script())?;
            out.push(&value, kind);
        }
        _ if arrow(name).is_some() => {
            text(out, arrow(name)?[3]);
            for (c, label) in [
                ('^', arg(0)?),
                ('_', optional.as_deref().unwrap_or_default()),
            ] {
                if !label.is_empty() {
                    let (value, kind) = scripted(c, label, prefix, style.script())?;
                    out.push(&value, kind);
                }
            }
        }
        "boxed" => out.extend(row(arg(0)?, prefix, style)?),
        // Struck out with overlays; =\u{338} composes to ≠.
        "cancel" | "bcancel" | "xcancel" => {
            let mut value = row(arg(0)?, prefix, style)?;
            let marks = match name {
                "cancel" => "\u{338}",
                "bcancel" => "\u{20e5}",
                _ => "\u{338}\u{20e5}",
            };
            for mark in marks.chars() {
                value = marked(value, mark);
            }
            out.extend(value);
        }
        // Drawn only in display math, and a line break only between rows.
        "overbrace" | "underbrace" | "substack" | "newline" | "\\" | "cr" => return None,
        "operatorname" => {
            out.extend(row(arg(0)?, "", style)?);
            return Some(true);
        }
        _ if FUNCTIONS.contains(&name) => {
            text(out, name);
            return Some(true);
        }
        "bmod" | "mod" => text(out, " mod "),
        "pod" => {
            text(out, " (");
            out.extend(row(arg(0)?, prefix, style)?);
            text(out, ")");
        }
        "hdotsfor" | "dotsfor" => text(out, "…"),
        "pmod" => {
            text(out, "(mod ");
            out.extend(row(arg(0)?, prefix, style)?);
            text(out, ")");
        }
        "left" | "right" | "middle" => match arg(0)? {
            [Node::Char('.')] => {}
            [delimiter] => {
                command(out, delimiter, None, prefix, style)?;
            }
            _ => return None,
        },
        _ if invisible(name) => {}
        "," | ":" | ">" | ";" | " " => text(out, " "),
        "!" => {}
        "quad" => text(out, "   "),
        "qquad" => text(out, "    "),
        "{" | "}" | "_" | "%" | "#" | "&" | "$" | "*" => text(out, name),
        "|" => text(out, "‖"),
        "not" => match arg(0)? {
            [Node::Char('=')] => text(out, "≠"),
            other => {
                out.extend(row(other, prefix, style)?);
                text(out, "\u{338}");
            }
        },
        "SI" | "qty" => {
            let number = row(arg(0)?, prefix, style)?;
            let unit = unit_of(arg(1)?)?;
            out.extend(number);
            // The SI Brochure: a space between number and unit, which must not
            // break a line, except for the plane-angle signs: 64°, 30′.
            if !unit.is_empty() {
                let space = if unit.starts_with(['°', '′', '″']) && unit != "°C" {
                    ""
                } else {
                    "\u{a0}"
                };
                text(out, &format!("{space}{unit}"));
            }
        }
        "si" | "unit" => text(out, &unit_of(arg(0)?)?),
        "ang" => {
            out.extend(row(arg(0)?, prefix, style)?);
            text(out, "°");
        }
        "num" => out.extend(row(arg(0)?, prefix, style)?),
        _ => {
            if let Some(symbol) = large(name) {
                text(out, symbol);
            } else if let Some(face) = font(name) {
                out.extend(row(arg(0)?, face, style)?);
            } else if let Some((mark, spread)) = accent(name) {
                let mut base = arg(0)?.to_vec();
                // Over a subscripted symbol the mark belongs to the symbol.
                // Not so a superscript: the mean of x² is not that of x, squared.
                let scripts = base
                    .iter()
                    .filter(|node| matches!(node, Node::Scripts { .. }))
                    .count();
                let index = match base.last() {
                    Some(Node::Scripts {
                        sub: Some(_),
                        sup: None,
                    }) if scripts == 1 => base.pop(),
                    _ => None,
                };
                let value = row(&base, prefix, style)?;
                let symbol = plain(&value);
                let visible = symbol.chars().filter(|c| c.width() != Some(0)).count();
                let word = symbol
                    .chars()
                    .all(|c| c.is_alphabetic() || c.width() == Some(0));
                match spread {
                    // Over letters, the mark goes on every letter: Ñ, ā, x̄ȳ.
                    Some(spread) if visible > 0 && word => out.extend(marked(value, spread)),
                    _ if visible == 1 => out.extend(marked(value, mark)),
                    // A mean is often of more than a symbol: x̅²̅.
                    _ if name == "bar" => out.extend(marked(value, mark)),
                    _ => return None,
                }
                if let Some(index) = index {
                    out.extend(row(&[index], prefix, style)?);
                }
            } else if let Some(mark) = symbol(name).and_then(combining) {
                // An accent from the symbol table, such as \overleftharpoon,
                // marks one symbol. Wider, display math draws it if it can.
                let value = row(arg(0)?, prefix, style)?;
                if plain(&value)
                    .chars()
                    .filter(|c| c.width() != Some(0))
                    .count()
                    != 1
                {
                    return None;
                }
                out.extend(marked(value, mark));
            } else if let Some(symbol) = symbol(name) {
                let value: String = symbol.chars().map(|c| styled(c, prefix)).collect();
                text(out, &value);
            } else if name.chars().all(|c| c.is_ascii_alphabetic()) && !name.is_empty() {
                // Unknown command: show the call, name(a,b), rather than
                // drop the formula.
                text(out, name);
                for (k, group) in args.iter().enumerate() {
                    text(out, if k == 0 { "(" } else { "," });
                    out.extend(row(group, prefix, style)?);
                }
                if !args.is_empty() {
                    text(out, ")");
                }
            } else {
                return None;
            }
        }
    }
    Some(false)
}

/// The unit of a siunitx command, read in text mode.
fn unit_of(arg: &[Node]) -> Option<String> {
    match arg {
        [Node::Text { items, .. }] => units(items),
        _ => None,
    }
}

fn accented_text(items: &[Item], mark: char) -> Option<Row> {
    let mut base = literal(items, true)?;
    let text = plain(&base);
    if text
        .chars()
        .filter(|letter| letter.width().unwrap_or(0) > 0)
        .count()
        != 1
    {
        return None;
    }
    if mark == '\u{307}' && (text == "ı" || text == "ȷ") {
        return Some(vec![(
            if text == "ı" { "i" } else { "j" }.into(),
            Kind::Text,
        )]);
    }
    // TeX authors remove i/j's dot explicitly before adding an accent.
    // Unicode encodes í/ĵ with ordinary i/j plus that accent.
    if ('\u{300}'..='\u{30c}').contains(&mark) {
        for (text, _) in &mut base {
            *text = text.replace('ı', "i").replace('ȷ', "j");
        }
    }
    Some(marked(base, mark))
}

/// Text-mode contents: words with their own spacing, a run of spaces as one,
/// and math between dollars written as math.
/// `dashes`: `--` and `---` are ligatures, in every text font but `\texttt`.
/// In math, `\mathrm` included, TeX sets each hyphen as a minus sign.
pub(crate) fn literal(items: &[Item], dashes: bool) -> Option<Row> {
    let mut out = Line::default();
    let mut i = 0;
    while i < items.len() {
        let item = &items[i];
        i += 1;
        let spaced = |out: &Line| plain(&out.0).ends_with(' ');
        match item {
            Ch(c) if c.is_whitespace() => {
                if !spaced(&out) {
                    out.push(" ", Kind::Text);
                }
            }
            Ch('$') => {
                let close = i + items[i..].iter().position(|item| *item == Ch('$'))?;
                out.extend(row(&tree::build(&items[i..close])?, "", Style::Text)?);
                i = close + 1;
            }
            Ch('&' | '#' | '^' | '_') => return None,
            Ch('~') => out.push(" ", Kind::Text),
            Ch('-') if dashes && items.get(i) == Some(&Ch('-')) => {
                let em = items.get(i + 1) == Some(&Ch('-'));
                out.push(if em { "—" } else { "–" }, Kind::Text);
                i += if em { 2 } else { 1 };
            }
            Ch(c) => out.push(&c.to_string(), Kind::Text),
            Group(group) => out.extend(literal(group, dashes)?),
            Cmd(name) if ["_", "%", "&", "#", "$", "{", "}"].contains(&name.as_str()) => {
                out.push(name, Kind::Text)
            }
            Cmd(name) if name == " " || name == "," => out.push(" ", Kind::Text),
            Cmd(name) if text_accent(name).is_some() => {
                out.extend(accented_text(
                    &tex::argument(items, &mut i)?,
                    text_accent(name)?,
                )?);
            }
            Cmd(name) if name == "i" || name == "j" => {
                out.push(if name == "i" { "ı" } else { "ȷ" }, Kind::Text);
            }
            Cmd(name)
                if [
                    "text",
                    "textrm",
                    "textbf",
                    "textit",
                    "textsf",
                    "texttt",
                    "textup",
                    "textnormal",
                    "textsl",
                    "textsc",
                    "emph",
                    "mbox",
                ]
                .contains(&name.as_str()) =>
            {
                out.extend(literal(
                    &tex::argument(items, &mut i)?,
                    dashes && name != "texttt",
                )?)
            }
            Cmd(name) if tree::ignored(name) => {}
            Cmd(name) if name == "textdollar" => out.push("$", Kind::Text),
            Cmd(name) if symbol(name).is_some() => out.push(symbol(name)?, Kind::Text),
            _ => return None,
        }
    }
    Some(out.0)
}

/// siunitx units as written: \micro\metre is μm, \cubic\metre is m³.
fn units(items: &[Item]) -> Option<String> {
    fn unit(name: &str) -> &str {
        match name {
            "metre" | "meter" => "m",
            "hertz" => "Hz",
            "pascal" => "Pa",
            "kilogram" => "kg",
            "gram" => "g",
            "second" => "s",
            "minute" => "min",
            "ampere" => "A",
            "volt" => "V",
            "ohm" => "Ω",
            "watt" => "W",
            "joule" => "J",
            "newton" => "N",
            "celsius" => "°C",
            "percent" => "%",
            "milli" => "m",
            "nano" => "n",
            "micro" => "μ",
            "mega" => "M",
            "giga" => "G",
            "kilo" => "k",
            "centi" => "c",
            "pico" => "p",
            "per" => "/",
            "mu" => "μ",
            "cubic" => "³",
            "squared" | "square" => "²",
            "um" => "μm",
            "degree" => "°",
            "arcminute" => "′",
            "arcsecond" => "″",
            other => other,
        }
    }
    let mut parts: Vec<String> = Vec::new();
    let mut word = String::new();
    for item in items {
        match item {
            Ch(c) if !c.is_whitespace() => word.push(*c),
            Ch(_) => {}
            // Units written as math, `\SI{20}{\mathrm{\mu s}}`.
            Cmd(name) if name == "mathrm" || name == "text" => {}
            Cmd(name) => {
                if !word.is_empty() {
                    parts.push(std::mem::take(&mut word));
                }
                parts.push(unit(name).to_string());
            }
            Group(group) => {
                if !word.is_empty() {
                    parts.push(std::mem::take(&mut word));
                }
                parts.push(units(group)?);
            }
            Param(_) => return None,
        }
    }
    if !word.is_empty() {
        parts.push(word);
    }
    const PREFIXES: &[&str] = &["μ", "n", "m", "k", "M", "G", "c", "p"];
    const BASES: &[&str] = &[
        "m", "Hz", "Pa", "kg", "g", "s", "min", "A", "V", "Ω", "W", "J", "N", "°C", "%", "nm",
        "mm", "cm", "km", "um", "ms", "ns", "MHz", "GHz", "kHz", "GPa", "MPa", "kPa",
    ];
    let mut tokens = Vec::new();
    let mut k = 0;
    while k < parts.len() {
        if PREFIXES.contains(&parts[k].as_str())
            && parts
                .get(k + 1)
                .is_some_and(|base| BASES.contains(&base.as_str()))
        {
            tokens.push(format!("{}{}", parts[k], parts[k + 1]));
            k += 2;
        } else {
            tokens.push(parts[k].clone());
            k += 1;
        }
    }
    let mut result: Vec<String> = Vec::new();
    let mut exponent = String::new();
    for token in tokens {
        if token == "²" || token == "³" {
            exponent.push_str(&token);
        } else {
            result.push(token + &std::mem::take(&mut exponent));
        }
    }
    if let Some(last) = result.last_mut() {
        last.push_str(&exponent);
    }
    Some(result.concat())
}

/// An inline row, or None to keep the source visible.
pub fn inline(raw: &str, defs: &Definitions) -> Option<Inline> {
    let body = if let Some(rest) = raw.strip_prefix("$$") {
        rest.strip_suffix("$$")?
    } else if let Some(rest) = raw.strip_prefix('$') {
        rest.strip_suffix('$')?
    } else if let Some(rest) = raw.strip_prefix("\\(").or_else(|| raw.strip_prefix("\\[")) {
        &rest[..rest.len().checked_sub(2)?]
    } else if raw.starts_with("\\begin") {
        return None;
    } else {
        raw // A siunitx command in prose.
    };
    let nodes = tree::build(&tex::expand(&tex::parse(body)?, defs, 0)?)?;
    let pieces = marked_scripts(row(&nodes, "", Style::Text)?);
    let total = width(&plain(&pieces));
    if total == 0 {
        return None;
    }
    Some(Inline {
        segments: pieces,
        width: total,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::glyph::{set_cells, Cells};

    fn line(source: &str, defs: &str) -> String {
        let mut scope = crate::scan::definitions(include_str!("prelude.tex"));
        scope.extend(crate::scan::definitions(defs));
        let layout = inline(source, &scope).expect(source);
        layout
            .segments
            .iter()
            .map(|(text, kind)| match kind {
                Kind::Sub => format!("_[{text}]"),
                Kind::Sup => format!("^[{text}]"),
                Kind::Text | Kind::Rule => text.clone(),
            })
            .collect()
    }

    #[test]
    fn scripts_fonts_and_symbols() {
        assert_eq!(
            line(
                r"$Q_{22}^{\mathrm{all}}(\omega;\pvec)$",
                r"\newcommand{\pvec}{\bm{\phi}}"
            ),
            "Q₂₂^[all](ω;𝛟)"
        );
        assert_eq!(
            line(r"$e^{j\omega t}+x^{-1}+128^\circ+f''$", ""),
            "e^[jωt]+x⁻¹+128°+f″"
        );
        assert_eq!(
            line(r"$\mathcal{L}+\mathbb{R}^n+\mathscr{S}+\varphi$", ""),
            "ℒ+ℝ^[n]+𝓢+φ"
        );
        assert_eq!(
            line(r"$\widetilde N_{\mathrm{in}}\leq\bar{xy}$", ""),
            "Ñ_[in]≤x̄ȳ"
        );
    }

    #[test]
    fn fractions_roots_and_operators() {
        assert_eq!(
            line(r"$\frac{a+b}{c}+\frac{1}{2}^n+\sqrt{-1}$", ""),
            "(a+b)/c+½^[n]+√(−1)"
        );
        assert_eq!(
            line(
                r"$\sin x+\argmin_k f+A\op B$",
                r"\DeclareMathOperator{\op}{op}"
            ),
            "sin x+arg min_[k] f+A op B"
        );
        assert_eq!(
            line(r"$f:A\to B,\ a:=b,\ a\bmod p$", ""),
            "f : A→B, a:=b, a mod p"
        );
    }

    #[test]
    fn ambiguous_width_follows_vim() {
        // UAX #11 as Vim reads it: α and ─ are Ambiguous, − is not.
        assert_eq!(width("α−─x"), 4);
        set_cells(Cells {
            wide: true,
            overrides: vec![],
            ..Default::default()
        });
        assert_eq!(width("α−─x"), 6);
        // setcellwidths() wins, as many set box drawing back to one cell.
        set_cells(Cells {
            wide: true,
            overrides: vec![(0x2500, 0x257f, 1)],
            ..Default::default()
        });
        assert_eq!(width("α−─x"), 5);
        set_cells(Cells::default());
    }

    #[test]
    fn delimiters_render_as_written() {
        // The previous layout engine drew \left| as ⎢ and the first \| as |.
        assert_eq!(
            line(r"$\left\lvert x\right\rvert+\|y\|_2+\left.z\right|_0$", ""),
            "|x|+‖y‖₂+z|₀"
        );
    }

    #[test]
    fn units_and_unknown_commands() {
        // SI Brochure: a non-breaking space before a unit, none before an angle.
        assert_eq!(line(r"\SI{3.6}{\micro\metre}", ""), "3.6\u{a0}μm");
        assert_eq!(line(r"\SI{64}{\degree}", ""), "64°");
        assert_eq!(line(r"\SI{20}{\celsius}", ""), "20\u{a0}°C");
        // UTR #25: the minus sign, and no canonical singleton such as U+212B.
        assert_eq!(line(r"$a-b^{-1}+\Angstrom$", ""), "a−b⁻¹+\u{c5}");
        assert_eq!(
            line(r"$\binom{n}{k}+\custom{y}$", ""),
            "binom(n,k)+custom(y)"
        );
        let scope = crate::scan::definitions(include_str!("prelude.tex"));
        assert!(
            inline(r"$\input{secret}$", &scope).is_none(),
            "file commands stay source"
        );
        assert!(
            inline(r"$\vphantom{x}$", &scope).is_none(),
            "nothing visible stays source"
        );
    }

    #[test]
    fn text_accents_compose_and_dotless_letters_keep_their_meaning() {
        assert_eq!(
            line(r#"$\text{\'a \"o \H{u} \c{c} \v{s}}$"#, ""),
            "á ö ű ç š"
        );
        assert_eq!(line(r"$\text{\'\i \^\j \i \j}$", ""), "í ĵ ı ȷ");
        assert_eq!(line(r"$\text{\r A \k{a} \d{a}}$", ""), "Å ą ạ");
        assert_eq!(line(r"$\text{\'{\i} and \`{e}}$", ""), "í and è");
        assert_eq!(line(r"$\text{\H e e̋}$", ""), "e̋ e̋");
        assert_eq!(line(r"$\text{\.\i \.\j}$", ""), "i j");
        let scope = crate::scan::definitions(include_str!("prelude.tex"));
        assert!(inline(r"$\text{\'{ab}}$", &scope).is_none());
    }
}
