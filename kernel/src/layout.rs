//! Display math as a block of rows.
//!
//! The structure tree is cut into runs that fit on one row, written by the
//! row writer with their scripts and fonts, and blocks for what is truly two
//! dimensional: fractions, roots, limits of large operators, tall delimiters
//! and environments. Blocks line up on a baseline, as TeX boxes do. Anything
//! this cannot lay out gives `None` and stays source in the editor.

use crate::glyph::{self, Kind, Line, Row};
use crate::row::{self, Around};
use crate::scan::Definitions;
use crate::tex;
use crate::tree::{self, Node, Style};
use serde::Serialize;
use unicode_width::UnicodeWidthChar;

#[derive(Debug, Serialize)]
pub struct Display {
    pub rows: Vec<Row>,
    /// Zero-based row aligned with adjoining ordinary text.
    pub baseline: usize,
    pub width: usize,
}

use Style::*;

/// `cells` of a stroke. Box drawing can take two cells while a numerator
/// takes one; a narrow stand-in fills the odd cell, so even a one-cell
/// fraction keeps its bar.
fn stroke(glyph: &str, narrow: &str, cells: usize) -> String {
    let size = glyph::width(glyph);
    let narrow = if glyph::width(narrow) == 1 {
        narrow
    } else {
        "-"
    };
    format!(
        "{}{}",
        glyph.repeat(cells / size),
        narrow.repeat(cells % size)
    )
}

fn rule(cells: usize) -> String {
    stroke("─", "−", cells)
}

#[derive(Clone, Debug)]
struct Block {
    rows: Vec<Row>,
    base: usize,
    width: usize,
    edges: [Edge; 2],
}

/// What meets the next block on the baseline. A fraction owns its rule;
/// a drawn minus is an operator, even when a one-cell rule uses that glyph.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Edge {
    Other,
    Space,
    Operator,
    Rule,
    /// A large operator with limits, or a labelled relation: it stays a cell
    /// clear of its neighbours, on every row where they would touch.
    Stacked,
}

impl Edge {
    fn of(row: &Row, right: bool) -> Self {
        // A combining negation decorates an operator; it is not a new edge.
        let mut glyphs = row
            .iter()
            .flat_map(|(text, kind)| text.chars().map(move |c| (c, *kind)))
            .filter(|(c, _)| c.width().unwrap_or(0) > 0);
        let piece = if right {
            glyphs.next_back()
        } else {
            glyphs.next()
        };
        match piece {
            None => Self::Space,
            Some((c, _)) if c.is_whitespace() => Self::Space,
            Some((c, Kind::Text)) if glyph::spacing_operator(c) => Self::Operator,
            _ => Self::Other,
        }
    }

    fn separates(self, next: Self) -> bool {
        matches!(
            (self, next),
            (Self::Rule, Self::Operator) | (Self::Operator, Self::Rule)
        )
    }
}

fn measure(row: &Row) -> usize {
    glyph::width(&glyph::plain(row))
}

/// Extend `row` with spaces to `column`, then with `pieces`.
fn put(row: &mut Row, column: usize, pieces: &Row) {
    let mut line = Line(std::mem::take(row));
    let gap = column.saturating_sub(measure(&line.0));
    line.push(&" ".repeat(gap), Kind::Text);
    line.extend(pieces.clone());
    *row = line.0;
}

impl Block {
    fn from_rows(rows: Vec<Row>, base: usize) -> Block {
        let width = rows.iter().map(measure).max().unwrap_or(0);
        let axis = &rows[base];
        let edges = [
            Edge::of(axis, false),
            if measure(axis) < width {
                Edge::Space
            } else {
                Edge::of(axis, true)
            },
        ];
        Block {
            rows,
            base,
            width,
            edges,
        }
    }

    fn line(row: Row) -> Block {
        Block::from_rows(vec![row], 0)
    }

    fn text(text: &str) -> Block {
        Block::line(vec![(text.to_string(), Kind::Text)])
    }

    fn rule(text: &str) -> Block {
        Block::line(vec![(text.to_string(), Kind::Rule)])
    }

    fn below(&self) -> usize {
        self.rows.len() - 1 - self.base
    }

    fn stacked(mut self) -> Block {
        self.edges = [Edge::Stacked; 2];
        self
    }

    /// The cells to leave before `next`. A cell is coarse, so space that is
    /// already there, written or left by a narrower row, counts.
    fn gap(&self, next: &Block) -> usize {
        let (left, right) = (self.edges[1], next.edges[0]);
        if left != Edge::Stacked && right != Edge::Stacked {
            return left.separates(right).into();
        }
        self.touches(next, self.base as isize - next.base as isize)
            .into()
    }

    /// Is there ink on both sides of the join when the next block's top
    /// row sits at 'offset' relative to ours? Padding already counts as a gap.
    fn touches(&self, next: &Block, offset: isize) -> bool {
        let left = self.rows.iter().skip(offset.max(0) as usize);
        let right = next.rows.iter().skip((-offset).max(0) as usize);
        left.zip(right).any(|(a, b)| {
            !b.is_empty()
                && !glyph::plain(b).starts_with(' ')
                && self.width > 0
                && glyph::width(glyph::plain(a).trim_end()) == self.width
        })
    }
}

/// Height and baseline of adjacent blocks. Fences need only the extent,
/// not a second copy of the grid they enclose.
fn extent(blocks: &[Block]) -> (usize, usize) {
    let above = blocks.iter().map(|b| b.base).max().unwrap_or(0);
    let below = blocks.iter().map(Block::below).max().unwrap_or(0);
    (above + below + 1, above)
}

/// Blocks side by side on a common baseline.
fn beside(blocks: Vec<Block>) -> Block {
    let (height, above) = extent(&blocks);
    let rows = vec![Row::new(); height];
    let mut joined = Block {
        rows,
        base: above,
        width: 0,
        edges: [Edge::Space; 2],
    };
    for block in blocks {
        if block.width > 0 {
            if joined.width == 0 {
                joined.edges[0] = block.edges[0];
            } else {
                joined.width += joined.gap(&block);
            }
            joined.edges[1] = block.edges[1];
        }
        for (k, row) in block.rows.iter().enumerate() {
            put(&mut joined.rows[above - block.base + k], joined.width, row);
        }
        joined.width += block.width;
    }
    joined
}

/// Blocks one above another, centered; the baseline is row `base`.
fn stack(blocks: Vec<Block>, base: usize) -> Block {
    let width = blocks.iter().map(|b| b.width).max().unwrap_or(0);
    let mut axis = None;
    let mut offset = 0;
    for block in &blocks {
        if offset + block.base == base {
            axis = Some(((width - block.width + 1) / 2, block.width, block.edges));
        }
        offset += block.rows.len();
    }
    let rows = blocks
        .into_iter()
        .flat_map(|block| {
            let indent = (width - block.width + 1) / 2;
            block.rows.into_iter().map(move |row| {
                let mut out = Row::new();
                put(&mut out, indent, &row);
                out
            })
        })
        .collect();
    let mut stacked = Block::from_rows(rows, base);
    if let Some((indent, size, edges)) = axis {
        if indent == 0 {
            stacked.edges[0] = edges[0]
        }
        if indent + size == width {
            stacked.edges[1] = edges[1]
        }
    }
    stacked
}

fn fraction(numerator: Block, denominator: Block) -> Block {
    let width = numerator.width.max(denominator.width);
    let base = numerator.rows.len();
    let mut bar = Block::rule(&rule(width));
    bar.edges = [Edge::Rule; 2];
    stack(vec![numerator, bar, denominator], base)
}

/// The canonical character of a delimiter, "" for `.`.
fn delimiter_of(node: &Node) -> Option<&'static str> {
    Some(match node {
        Node::Char('(') => "(",
        Node::Char(')') => ")",
        Node::Char('[') => "[",
        Node::Char(']') => "]",
        Node::Char('|') => "|",
        Node::Char('/') => "/",
        Node::Char('.') => "",
        Node::Command { name, .. } => match name.as_str() {
            "{" | "lbrace" => "{",
            "}" | "rbrace" => "}",
            "langle" => "⟨",
            "rangle" => "⟩",
            "vert" | "lvert" | "rvert" => "|",
            "|" | "Vert" | "lVert" | "rVert" => "‖",
            "lceil" => "⌈",
            "rceil" => "⌉",
            "lfloor" => "⌊",
            "rfloor" => "⌋",
            _ => return None,
        },
        _ => return None,
    })
}

/// A delimiter `height` rows tall; a brace points at row `base`.
fn delimiter(symbol: &str, height: usize, base: usize) -> Block {
    if height == 1 || symbol.is_empty() {
        let mut block = Block::text(symbol);
        block.rows.resize(height, Row::new());
        block.base = base;
        return block;
    }
    let last = height - 1;
    let tip = if 0 < base && base < last {
        base
    } else {
        last / 2
    };
    let rows = (0..height)
        .map(|r| {
            let (top, middle, bottom) = match symbol {
                "(" => ("⎛", "⎜", "⎝"),
                ")" => ("⎞", "⎟", "⎠"),
                "[" => ("⎡", "⎢", "⎣"),
                "]" => ("⎤", "⎥", "⎦"),
                "⌈" => ("⎡", "⎢", "⎢"),
                "⌉" => ("⎤", "⎥", "⎥"),
                "⌊" => ("⎢", "⎢", "⎣"),
                "⌋" => ("⎥", "⎥", "⎦"),
                "|" => ("│", "│", "│"),
                "‖" => ("‖", "‖", "‖"),
                "{" if height == 2 => ("⎰", "", "⎱"),
                "}" if height == 2 => ("⎱", "", "⎰"),
                "{" => ("⎧", if r == tip { "⎨" } else { "⎪" }, "⎩"),
                "}" => ("⎫", if r == tip { "⎬" } else { "⎪" }, "⎭"),
                "⟨" => (
                    "╱",
                    if 2 * r < last {
                        "╱"
                    } else if 2 * r > last {
                        "╲"
                    } else {
                        "⟨"
                    },
                    "╲",
                ),
                "⟩" => (
                    "╲",
                    if 2 * r < last {
                        "╲"
                    } else if 2 * r > last {
                        "╱"
                    } else {
                        "⟩"
                    },
                    "╱",
                ),
                other => ("", if r == base { other } else { " " }, ""),
            };
            let piece = if r == 0 && !top.is_empty() {
                top
            } else if r == last && !bottom.is_empty() {
                bottom
            } else {
                middle
            };
            vec![(piece.to_string(), Kind::Text)]
        })
        .collect();
    Block::from_rows(rows, base)
}

/// Content between delimiters, the delimiters as tall as the content.
fn fenced(symbols: &[&str], parts: Vec<Block>) -> Block {
    let (height, base) = extent(&parts);
    let mut blocks = vec![delimiter(symbols[0], height, base)];
    for (part, pair) in parts.into_iter().zip(symbols.windows(2)) {
        // A roof meeting a fence looks like a closed box. Leave the same
        // breathing room on both sides, without padding invisible fences.
        let roof = part.base > 0
            && matches!(part.rows[0].last(), Some((_, Kind::Rule)))
            && measure(&part.rows[0]) == part.width;
        if roof && !pair[0].is_empty() {
            blocks.push(Block::text(" "));
        }
        blocks.push(part);
        if roof && !pair[1].is_empty() {
            blocks.push(Block::text(" "));
        }
        blocks.push(delimiter(pair[1], height, base));
    }
    beside(blocks)
}

fn root(radicand: Block, mut degree: Row, scripted: bool) -> Block {
    let index = glyph::plain(&degree);
    if degree.iter().all(|(_, kind)| *kind == Kind::Text) {
        // A following script belongs to the whole radical, not its letter.
        if !scripted && radicand.rows.len() == 1 && glyph::single_symbol(&radicand.rows[0]) {
            if let Some(symbol) = glyph::radical(&index) {
                return beside(vec![Block::rule(symbol), radicand]);
            }
        }
        if index == "2" {
            degree.clear();
        }
    }
    let width = radicand.width;
    // A tall radical: a rule over the radicand and a stroke down its side,
    // with the degree at the shoulder, not down beside the stroke's foot.
    let hook = glyph::width("╲");
    let indent = measure(&degree).max(hook);
    let last = radicand.rows.len() - 1;
    let side = (0..=last)
        .map(|r| {
            let stroke = if r == last {
                format!("{}╲│", " ".repeat(indent - hook))
            } else {
                format!("{}│", " ".repeat(indent))
            };
            vec![(stroke, Kind::Rule)]
        })
        .collect();
    let body = beside(vec![Block::from_rows(side, radicand.base), radicand]);
    let mut roof = Row::new();
    put(&mut roof, indent - measure(&degree), &degree);
    put(
        &mut roof,
        indent,
        &Block::rule(&format!("┌{}", rule(width))).rows[0],
    );
    let mut rows = vec![roof];
    rows.extend(body.rows);
    Block {
        rows,
        base: body.base + 1,
        width: body.width,
        edges: body.edges,
    }
}

/// Operators whose scripts are limits above and below in display math.
fn has_limits(name: &str) -> bool {
    matches!(
        name,
        "sum"
            | "prod"
            | "coprod"
            | "bigcup"
            | "bigcap"
            | "bigoplus"
            | "bigotimes"
            | "bigvee"
            | "bigwedge"
            | "bigsqcup"
            | "lim"
            | "liminf"
            | "limsup"
            | "max"
            | "min"
            | "sup"
            | "inf"
            | "det"
            | "gcd"
            | "Pr"
            | "argmax"
            | "argmin"
    )
}

/// The two attachment slots of one base.
#[derive(Clone, Copy, Default)]
struct Pair<'a> {
    sub: Option<&'a [Node]>,
    sup: Option<&'a [Node]>,
}

impl<'a> Pair<'a> {
    fn of(node: Option<&'a Node>) -> Self {
        match node {
            Some(Node::Scripts { sub, sup }) => Pair {
                sub: sub.as_deref(),
                sup: sup.as_deref(),
            },
            _ => Pair::default(),
        }
    }

    fn any(self) -> bool {
        self.sub.is_some() || self.sup.is_some()
    }
}

/// Whether math needs rows of its own: a nested attachment does, whichever
/// small letters the terminal has. Unchosen mathchoice branches take no room.
fn needs_rows(nodes: &[Node], mut style: Style, in_script: bool) -> bool {
    nodes.iter().any(|node| match node {
        Node::Style(next) => {
            style = *next;
            false
        }
        Node::Scripts { .. } => in_script || spatial(Pair::of(Some(node)), style.script()),
        Node::Group(group) => needs_rows(group, style, in_script),
        Node::Fence { .. } | Node::Environment { .. } => true,
        Node::Command {
            name, args, limits, ..
        } => match name.as_str() {
            "frac" | "tfrac" | "sqrt" => written(node, style, in_script).is_none(),
            "mathchoice" => needs_rows(style.choice(args), style, in_script),
            "dfrac" | "cfrac" | "binom" | "dbinom" | "substack" | "overbrace" | "underbrace" => {
                true
            }
            _ if *limits == Some(true) => true,
            _ if style == Style::Display
                && (name == "operatorname" || name == "mathop" || has_limits(name)) =>
            {
                true
            }
            _ if tree::invisible(name) => false,
            _ => args.iter().any(|arg| needs_rows(arg, style, in_script)),
        },
        _ => false,
    })
}

/// An operator with its limits stacked over and under it.
fn limits(operator: Block, Pair { sub, sup }: Pair, style: Style) -> Option<Block> {
    let mut blocks = Vec::new();
    if let Some(sup) = sup {
        blocks.push(block(sup, style)?);
    }
    let base = blocks.first().map_or(0, |b| b.rows.len());
    blocks.push(operator);
    if let Some(sub) = sub {
        blocks.push(block(sub, style)?);
    }
    Some(stack(blocks, base).stacked())
}

/// A large operator or operator name, with its scripts stacked as limits or
/// a tall integral if display math sets them so; None keeps it on the row.
fn operator(node: &Node, pair: Pair, style: Style) -> Option<Option<Block>> {
    let Node::Command {
        name,
        star,
        args,
        limits: written,
        ..
    } = node
    else {
        return Some(None);
    };
    // Integrals keep side scripts; starred operator names take limits.
    let starred = name != "operatorname" || *star;
    let stacked = written.unwrap_or(
        starred && style == Style::Display && (has_limits(name) || glyph::large(name).is_none()),
    );
    let signs = ["int", "iint", "iiint"]
        .iter()
        .position(|sign| sign == name);
    if let Some(signs) = signs.filter(|_| style == Style::Display && !stacked && pair.any()) {
        return Some(Some(integral(signs + 1, pair)?));
    }
    if !stacked || !pair.any() {
        return Some(None);
    }
    let row = match name.as_str() {
        "operatorname" | "mathop" => row::row(args.first()?, "", style)?,
        _ => row::row(std::slice::from_ref(node), "", style)?,
    };
    Some(Some(limits(Block::line(row), pair, style.script())?))
}

fn spatial(pair: Pair, style: Style) -> bool {
    [pair.sub, pair.sup]
        .into_iter()
        .flatten()
        .any(|arg| needs_rows(arg, style, true))
}

fn script_block(c: char, script: &[Node], style: Style) -> Option<(Block, bool)> {
    Some(if needs_rows(script, style, true) {
        (block(script, style)?, true)
    } else {
        (
            Block::line(vec![row::scripted(c, script, "", style)?]),
            false,
        )
    })
}

/// A display integral drawn tall from ⌠⎮⌡, its limits at the hooks beside
/// the sign as TeX sets them, so a flat limit adds no row of its own. That
/// place marks a limit, so it is full size and unstyled, as over a sum.
/// Unlike ∑, the pieces are in every terminal font that has box drawing.
fn integral(signs: usize, Pair { sub, sup }: Pair) -> Option<Block> {
    let sup = match sup {
        Some(sup) => Some(block(sup, Style::Script)?),
        None => None,
    };
    let above = sup.as_ref().map_or(0, |sup| sup.rows.len() - 1);
    let mut rows = vec![Row::new(); above];
    rows.extend(["⌠", "⎮", "⌡"].map(|piece| vec![(piece.repeat(signs), Kind::Text)]));
    let column = glyph::width("⌠") * signs;
    for (k, row) in sup.iter().flat_map(|sup| &sup.rows).enumerate() {
        put(&mut rows[k], column, row);
    }
    if let Some(sub) = sub {
        for (k, row) in block(sub, Style::Script)?.rows.iter().enumerate() {
            if rows.len() <= above + 2 + k {
                rows.push(Row::new());
            }
            put(&mut rows[above + 2 + k], column, row);
        }
    }
    Some(Block::from_rows(rows, above + 1).stacked())
}

/// Flat scripts stay compact. A structured script keeps its rows and styles,
/// beside a tall base or outside a one-row base. Both start at the same
/// column; a wider script never pushes its opposite further to the right.
fn attach(base: Block, scripts: Pair, style: Style) -> Option<Block> {
    let mut pieces = Vec::new();
    let mut above = 0;
    let mut below = 0;
    let mut gap = false;
    for (c, script) in [('_', scripts.sub), ('^', scripts.sup)] {
        let Some(script) = script else { continue };
        let (piece, spatial) = script_block(c, script, style)?;

        let r = if c == '^' {
            // Reuse a tall base's rows before adding height. A nested
            // superscript must still end above the base's baseline.
            if spatial {
                (base.base as isize - piece.rows.len() as isize).min(0)
            } else {
                0
            }
        } else if spatial {
            base.rows
                .len()
                .saturating_sub(piece.rows.len())
                .max(base.base + 1) as isize
        } else {
            base.rows.len() as isize - 1
        };
        above = above.max((-r).max(0) as usize);
        below =
            below.max((r + piece.rows.len() as isize - base.rows.len() as isize).max(0) as usize);
        // A script on the fraction belongs to the whole, even when the
        // adjacent numerator or denominator ends in a script of its own.
        let exposed = base.edges[1] == Edge::Rule || spatial;
        if exposed && base.rows.len() > 1 {
            gap |= base.touches(&piece, r);
        }
        pieces.push((r, piece));
    }
    let column = base.width + usize::from(gap);
    let mut rows = vec![Row::new(); above + base.rows.len() + below];
    for (r, row) in base.rows.into_iter().enumerate() {
        rows[above + r] = row;
    }
    for (r, piece) in pieces {
        for (offset, row) in piece.rows.into_iter().enumerate() {
            put(
                &mut rows[(above as isize + r) as usize + offset],
                column,
                &row,
            );
        }
    }
    let mut attached = Block::from_rows(rows, above + base.base);
    if base.width > 0 {
        attached.edges[0] = base.edges[0]
    }
    if attached.width == base.width {
        attached.edges[1] = base.edges[1]
    }
    Some(attached)
}

/// Cells laid out in columns. `align` gives each column's alignment
/// ('l', 'c' or 'r') and `gap` the space before it; -1 joins it to the column
/// before, as one formula cut at `&`.
fn grid(
    rows: &[Vec<Vec<Node>>],
    style: Style,
    align: impl Fn(usize) -> char,
    gap: impl Fn(usize) -> isize,
) -> Option<Block> {
    let note = |row: &Vec<Vec<Node>>| row.first().is_some_and(|cell| tree::interjection(cell));
    let blocks: Vec<Vec<Block>> = rows
        .iter()
        .map(|row| {
            row.iter()
                .enumerate()
                .map(|(c, cell)| {
                    let before = c > 0 && gap(c) < 0;
                    let after = c + 1 < row.len() && gap(c + 1) < 0;
                    block_in(
                        cell,
                        style,
                        Around {
                            before,
                            operand: before,
                            after,
                        },
                    )
                })
                .collect()
        })
        .collect::<Option<_>>()?;
    let columns = blocks.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns)
        .map(|c| {
            let cells = blocks.iter().zip(rows).filter(|(_, source)| !note(source));
            cells
                .filter_map(|(row, _)| row.get(c))
                .map(|b| b.width)
                .max()
                .unwrap_or(0)
        })
        .collect();
    let indent = |c: usize, width: usize| match align(c) {
        'r' => widths[c] - width,
        'c' => (widths[c] - width + 1) / 2,
        _ => 0,
    };
    // A boundary belongs to the column: one row needing rule/operator space
    // must not shift its relation away from the other rows' relations.
    let gaps: Vec<usize> = (0..columns)
        .map(|c| {
            let mut space = gap(c).max(0) as usize;
            if c > 0 && space == 0 {
                for (row, _) in blocks.iter().zip(rows).filter(|(_, source)| !note(source)) {
                    if let (Some(left), Some(right)) = (row.get(c - 1), row.get(c)) {
                        let before = indent(c - 1, left.width) + left.width == widths[c - 1];
                        let after = indent(c, right.width) == 0;
                        if before && after {
                            space = space.max(left.gap(right));
                        }
                    }
                }
            }
            space
        })
        .collect();
    let mut lines = Vec::new();
    let mut bases = Vec::new();
    for (row, source) in blocks.into_iter().zip(rows) {
        if note(source) {
            lines.extend(row.into_iter().next()?.rows);
            continue;
        }
        let mut parts = Vec::new();
        let (mut start, mut cursor) = (0, 0);
        for (c, cell) in row.into_iter().enumerate() {
            if c > 0 {
                start += widths[c - 1] + gaps[c];
            }
            let column = start + indent(c, cell.width);
            parts.push(Block::text(&" ".repeat(column - cursor)));
            cursor = column + cell.width;
            parts.push(cell);
        }
        let line = beside(parts);
        bases.push((lines.len() + line.base, line.width, line.edges));
        lines.extend(line.rows);
    }
    let (base, width, edges) = bases[bases.len() / 2];
    let mut laid = Block::from_rows(lines, base);
    laid.edges[0] = edges[0];
    if laid.width == width {
        laid.edges[1] = edges[1]
    }
    Some(laid)
}

/// An environment's rows laid out by its kind.
fn environment(name: &str, spec: &str, rows: &[Vec<Vec<Node>>]) -> Option<Block> {
    let matrix = |open: &str, close: &str| -> Option<Block> {
        let size = if name == "smallmatrix" { Script } else { Text };
        let block = grid(rows, size, |_| 'c', |_| 1)?;
        Some(fenced(&[open, close], vec![block]))
    };
    match name {
        // One row, unless broken with \\; often a stray one ends it.
        "equation" | "displaymath" | "math" => grid(rows, Display, |_| 'c', |_| 0),
        "align" | "aligned" | "flalign" | "alignat" | "alignedat" | "split" => grid(
            rows,
            Display,
            |c| if c % 2 == 0 { 'r' } else { 'l' },
            |c| if c % 2 == 0 { 3 } else { -1 },
        ),
        "eqnarray" => grid(rows, Display, |c| ['r', 'c', 'l'][c.min(2)], |_| -1),
        "subarray" | "substack" => grid(rows, Script, |_| 'c', |_| 0),
        "gather" | "gathered" | "multline" | "multlined" => grid(rows, Display, |_| 'c', |_| 0),
        "cases" => Some(fenced(&["{", ""], vec![grid(rows, Text, |_| 'l', |_| 3)?])),
        "dcases" => Some(fenced(
            &["{", ""],
            vec![grid(rows, Display, |_| 'l', |_| 3)?],
        )),
        "rcases" => Some(fenced(&["", "}"], vec![grid(rows, Text, |_| 'l', |_| 3)?])),
        "matrix" | "smallmatrix" => matrix("", ""),
        "pmatrix" => matrix("(", ")"),
        "bmatrix" => matrix("[", "]"),
        "Bmatrix" => matrix("{", "}"),
        "vmatrix" => matrix("|", "|"),
        "Vmatrix" => matrix("‖", "‖"),
        "array" => {
            let columns: Vec<char> = spec.chars().filter(|c| "lcr".contains(*c)).collect();
            grid(
                rows,
                Text,
                |c| columns.get(c).copied().unwrap_or('c'),
                |_| 2,
            )
        }
        _ => None,
    }
}

/// A brace under or over a block, its tip toward the annotation.
fn braced(content: Block, over: bool, note: Option<Block>) -> Block {
    let (left, middle, right) = if over {
        ("┌", "┴", "┐")
    } else {
        ("└", "┬", "┘")
    };
    let corners = glyph::width(left) + glyph::width(right);
    let spare = content.width.max(corners) - corners;
    let tip = glyph::width(middle);
    let stroke = if spare >= tip {
        let arm = (spare - tip) / 2;
        format!(
            "{left}{}{middle}{}{right}",
            rule(arm),
            rule(spare - tip - arm)
        )
    } else {
        format!("{left}{}{right}", rule(spare))
    };
    let mut blocks = vec![content, Block::rule(&stroke)];
    if over {
        blocks.reverse();
    }
    if let Some(note) = note {
        if over {
            blocks.insert(0, note)
        } else {
            blocks.push(note)
        }
    }
    let at = if over { blocks.len() - 1 } else { 0 };
    let base = blocks[..at].iter().map(|b| b.rows.len()).sum::<usize>() + blocks[at].base;
    stack(blocks, base)
}

/// An arrow `cells` wide: heads and a shaft of `glyph`.
fn shaft([left, glyph, right]: [&str; 3], cells: usize) -> String {
    let narrow = if glyph == "═" { "=" } else { "−" };
    let heads = glyph::width(left) + glyph::width(right);
    format!(
        "{left}{}{right}",
        stroke(glyph, narrow, cells.saturating_sub(heads))
    )
}

/// An arrow drawn over (true) or under a block, from its accent's name.
fn arrow_accent(name: &str) -> Option<(bool, [&'static str; 3])> {
    Some(match name {
        "overrightarrow" | "vec" => (true, ["", "─", "→"]),
        "overleftarrow" => (true, ["←", "─", ""]),
        "overleftrightarrow" => (true, ["←", "─", "→"]),
        "Overrightarrow" => (true, ["", "═", "⇒"]),
        "overleftharpoon" => (true, ["↼", "─", ""]),
        "overrightharpoon" => (true, ["", "─", "⇀"]),
        "underrightarrow" => (false, ["", "─", "→"]),
        "underleftarrow" => (false, ["←", "─", ""]),
        "underleftrightarrow" => (false, ["←", "─", "→"]),
        _ => return None,
    })
}

fn decoration(name: &str) -> bool {
    matches!(
        name,
        "widehat"
            | "widetilde"
            | "widecheck"
            | "hat"
            | "tilde"
            | "check"
            | "overline"
            | "underline"
            | "boxed"
    ) || arrow_accent(name).is_some()
}

/// A mark drawn on a row of its own over or under a block, or a frame.
fn decorated(name: &str, content: Block) -> Block {
    let width = content.width;
    let (mark, over) = match name {
        "widehat" | "hat" => ("╱╲".to_string(), true),
        "widecheck" | "check" => ("╲╱".to_string(), true),
        "widetilde" | "tilde" => ("~".repeat((width / 2).max(1)), true),
        // Eighth blocks sit at the edge of their cell, against the content.
        "overline" => (stroke("▁", "_", width), true),
        "underline" => (stroke("▔", "‾", width), false),
        "boxed" => return framed(content),
        _ => match arrow_accent(name) {
            Some((over, pieces)) => (shaft(pieces, width.max(2)), over),
            None => return content,
        },
    };
    let base = content.base + usize::from(over);
    let mark = Block::text(&mark);
    stack(
        if over {
            vec![mark, content]
        } else {
            vec![content, mark]
        },
        base,
    )
}

/// `\boxed`: the block in a frame, a space inside each side.
fn framed(content: Block) -> Block {
    let edge = |glyph: &str| vec![(glyph.to_string(), Kind::Rule)];
    let inner = content.width + 2;
    let side = glyph::width("│");
    let mut rows = vec![edge(&format!("┌{}┐", rule(inner)))];
    for row in &content.rows {
        let mut line = edge("│");
        put(&mut line, side + 1, row);
        put(&mut line, side + inner, &edge("│"));
        rows.push(line);
    }
    rows.push(edge(&format!("└{}┘", rule(inner))));
    Block::from_rows(rows, content.base + 1)
}

/// A compact root or fraction can stay in the run if its visible operands
/// fit. Inspect them in their own style: a different mathchoice branch can
/// contain a whole display. The root index is always written on one row.
fn written(node: &Node, style: Style, in_script: bool) -> Option<()> {
    let inner = match node.name() {
        "sqrt" if style != Display => style,
        "tfrac" => style.fraction("tfrac"),
        "frac" if style != Display => style.fraction("frac"),
        _ => return None,
    };
    (!node
        .args()
        .iter()
        .any(|arg| needs_rows(arg, inner, in_script)))
    .then_some(())
}

/// Lay out math in `style`.
fn block(nodes: &[Node], style: Style) -> Option<Block> {
    block_in(nodes, style, Around::default())
}

/// Lay out a part of a formula that stands between others.
fn block_in(nodes: &[Node], mut style: Style, around: Around) -> Option<Block> {
    let mut parts: Vec<Block> = Vec::new();
    let mut pending: Vec<Node> = Vec::new();
    let flush = |parts: &mut Vec<Block>, pending: &mut Vec<Node>, style: Style, after: bool| {
        if !pending.is_empty() {
            let (before, operand) = match parts.last() {
                Some(part) => (true, part.edges[1] != Edge::Stacked),
                None => (around.before, around.operand),
            };
            // In text style too, a run beside a block is on a display row.
            let mut row = if style == Display || before || after {
                row::spaced(
                    pending,
                    style,
                    Around {
                        before,
                        operand,
                        after,
                    },
                )?
            } else {
                row::row(pending, "", style)?
            };
            // A block that ends blank on the baseline has left the space.
            if parts
                .last()
                .is_some_and(|part| part.width > 0 && part.edges[1] == Edge::Space)
            {
                if let Some(rest) = row.first().and_then(|(text, _)| text.strip_prefix(' ')) {
                    row[0].0 = rest.to_string();
                }
            }
            parts.push(Block::line(row));
            pending.clear();
        }
        Some(())
    };
    let mut i = 0;
    while i < nodes.len() {
        let node = &nodes[i];
        i += 1;
        let name = node.name();
        let following = Pair::of(nodes.get(i));
        // Set when this node's block owns the scripts after it.
        let mut owns = false;
        let group = match node {
            Node::Style(next) => {
                flush(&mut parts, &mut pending, style, true)?;
                style = *next;
                continue;
            }
            Node::Group(group) => Some(group.as_slice()),
            _ if name == "mathchoice" => Some(style.choice(node.args())),
            _ => None,
        };
        if let Some(group) = group {
            // Keep flat groups in the run so operator-name spacing crosses them.
            let grouped = block(group, style)?;
            if grouped.rows.len() > 1 || needs_rows(group, style, false) {
                flush(&mut parts, &mut pending, style, true)?;
                parts.push(grouped);
            } else {
                pending.push(Node::Group(group.to_vec()));
            }
            continue;
        }
        let drawn = |parts: &mut Vec<Block>, pending: &mut Vec<Node>, block: Block| {
            flush(parts, pending, style, true)?;
            parts.push(block);
            Some(())
        };
        // A wide accent may need a drawn row even in a small style.
        if matches!(name, "frac" | "tfrac" | "sqrt")
            && written(node, style, false).is_some()
            && row::command(&mut Line::default(), node, nodes.get(i), "", style).is_some()
        {
            pending.push(node.clone());
            continue;
        }
        let args = node.args();
        match node {
            Node::Fence {
                delimiters,
                parts: inner,
            } => {
                let symbols = delimiters
                    .iter()
                    .map(delimiter_of)
                    .collect::<Option<Vec<_>>>()?;
                let blocks = inner
                    .iter()
                    .map(|part| block(part, style))
                    .collect::<Option<_>>()?;
                drawn(&mut parts, &mut pending, fenced(&symbols, blocks))?;
            }
            Node::Environment { name, spec, rows } => {
                drawn(&mut parts, &mut pending, environment(name, spec, rows)?)?;
            }
            Node::Scripts { .. } => {
                let pair = Pair::of(Some(node));
                let child = style.script();
                let on_block = pending.is_empty() && !parts.is_empty();
                if on_block || spatial(pair, child) {
                    flush(&mut parts, &mut pending, style, true)?;
                    let base = parts.pop()?;
                    parts.push(attach(base, pair, child)?);
                } else {
                    pending.push(node.clone());
                }
            }
            _ if matches!(
                name,
                "frac" | "tfrac" | "dfrac" | "cfrac" | "binom" | "dbinom"
            ) =>
            {
                let inner = style.fraction(name);
                let top = block(&args[0], inner)?;
                let bottom = block(&args[1], inner)?;
                drawn(
                    &mut parts,
                    &mut pending,
                    if name.ends_with("binom") {
                        let base = top.rows.len();
                        fenced(
                            &["(", ")"],
                            vec![stack(vec![top, bottom], base.saturating_sub(1))],
                        )
                    } else {
                        fraction(top, bottom)
                    },
                )?;
            }
            Node::Command { optional, .. } if name == "sqrt" => {
                let degree = match optional {
                    Some(degree) => row::row(degree, "", ScriptScript)?,
                    None => Row::new(),
                };
                drawn(
                    &mut parts,
                    &mut pending,
                    root(block(&args[0], style)?, degree, following.any()),
                )?;
            }
            _ if name == "left" => return None,
            _ if name == "overbrace" || name == "underbrace" => {
                let over = name == "overbrace";
                let content = block(&args[0], style)?;
                let note = match (over, following) {
                    (
                        true,
                        Pair {
                            sup: Some(note),
                            sub: None,
                        },
                    ) => Some(note),
                    (
                        false,
                        Pair {
                            sub: Some(note),
                            sup: None,
                        },
                    ) => Some(note),
                    _ => None,
                };
                let note = match note {
                    Some(note) => {
                        owns = true;
                        Some(block(note, style.script())?)
                    }
                    None => None,
                };
                drawn(&mut parts, &mut pending, braced(content, over, note))?;
            }
            _ if style == Display && matches!(name, "overset" | "stackrel" | "underset") => {
                let note = block(&args[0], style.script())?;
                let base = block(&args[1], style)?;
                let relation = base.edges[0] == Edge::Operator;
                let noted = if name == "underset" {
                    let at = base.base;
                    stack(vec![base, note], at)
                } else {
                    let at = note.rows.len() + base.base;
                    stack(vec![note, base], at)
                };
                drawn(
                    &mut parts,
                    &mut pending,
                    if relation { noted.stacked() } else { noted },
                )?;
            }
            Node::Command { optional, .. } if style == Display && glyph::arrow(name).is_some() => {
                let [left, glyph, right, _] = glyph::arrow(name)?;
                let below = optional.as_deref().unwrap_or_default();
                let labels = [block(&args[0], Script)?, block(below, Script)?];
                // The shaft reaches a cell past its longer label on each side.
                let cells = (labels.iter().map(|b| b.width).max()? + 2).max(3);
                let shaft = Block::text(&shaft([left, glyph, right], cells));
                let [above, below] = labels;
                let at = if above.width > 0 { above.rows.len() } else { 0 };
                let blocks = [above, shaft, below].into_iter().enumerate();
                let blocks = blocks
                    .filter(|(k, b)| *k == 1 || b.width > 0)
                    .map(|(_, b)| b)
                    .collect();
                drawn(&mut parts, &mut pending, stack(blocks, at).stacked())?;
            }
            // Drawn in text style too: a matrix cell has rows to spare.
            _ if decoration(name) => {
                let content = block(&args[0], style)?;
                // A combining mark serves one symbol, and an overline joins
                // across a row. A hat or arrow over more is drawn above it,
                // as one mark, not one per letter.
                let draw = match name {
                    // Unicode has no combining double arrow.
                    "boxed" | "Overrightarrow" => true,
                    "overline" | "underline" => content.rows.len() > 1,
                    _ => content.width > 1 || content.rows.len() > 1,
                };
                if draw {
                    drawn(&mut parts, &mut pending, decorated(name, content))?;
                } else {
                    pending.push(node.clone());
                }
            }
            _ if has_limits(name)
                || glyph::large(name).is_some()
                || name == "operatorname"
                || name == "mathop" =>
            {
                match operator(node, following, style)? {
                    None => pending.push(node.clone()),
                    Some(block) => {
                        owns = true;
                        drawn(&mut parts, &mut pending, block)?;
                    }
                }
            }
            _ => pending.push(node.clone()),
        }
        if owns {
            i += 1;
        }
    }
    flush(&mut parts, &mut pending, style, around.after)?;
    Some(if parts.is_empty() {
        Block::line(Row::new())
    } else {
        beside(parts)
    })
}

/// A display grid, or None to keep the source visible.
pub fn display(raw: &str, defs: &Definitions) -> Option<Display> {
    let body = if let Some(rest) = raw.strip_prefix("$$") {
        rest.strip_suffix("$$")?
    } else if let Some(rest) = raw.strip_prefix("\\[") {
        rest.strip_suffix("\\]")?
    } else if let Some(rest) = raw.strip_prefix('$') {
        rest.strip_suffix('$')? // Inline math standing on lines of its own.
    } else {
        raw
    };
    let items = tex::expand(&tex::parse(body)?, defs, 0)?;
    // Rows broken at the top level, as KaTeX allows, are centered.
    let laid = if tree::broken(&items) {
        grid(&tree::rows(&items)?, Display, |_| 'c', |_| 0)?
    } else {
        block(&tree::build(&items)?, Display)?
    };

    let mut baseline = laid.base;
    let mut rows: Vec<Row> = laid.rows;
    for row in &mut rows {
        while let Some((text, _)) = row.last_mut() {
            let kept = text.trim_end().len();
            text.truncate(kept);
            if !text.is_empty() {
                break;
            }
            row.pop();
        }
    }
    while rows.first().is_some_and(Vec::is_empty) {
        rows.remove(0);
        baseline = baseline.saturating_sub(1);
    }
    while rows.last().is_some_and(Vec::is_empty) {
        rows.pop();
    }
    // Drop the indentation every row shares.
    let lead = |row: &Row| {
        row.first().map_or(usize::MAX, |(text, _)| {
            text.len() - text.trim_start_matches(' ').len()
        })
    };
    let indent = rows
        .iter()
        .filter(|row| !row.is_empty())
        .map(lead)
        .min()
        .unwrap_or(0);
    for row in rows.iter_mut().filter(|row| !row.is_empty()) {
        row[0].0.drain(..indent);
        if row[0].0.is_empty() {
            row.remove(0);
        }
    }
    let width = rows.iter().map(measure).max().unwrap_or(0);
    if width == 0 {
        return None;
    }
    let rows: Vec<_> = rows.into_iter().map(glyph::marked_scripts).collect();
    Some(Display {
        baseline: baseline.min(rows.len() - 1),
        rows,
        width,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(source: &str, defs: &str) -> Vec<String> {
        let mut scope = crate::scan::definitions(include_str!("prelude.tex"));
        scope.extend(crate::scan::definitions(defs));
        let layout = display(source, &scope).expect(source);
        layout
            .rows
            .iter()
            .map(|row| {
                row.iter()
                    .map(|(text, kind)| match kind {
                        Kind::Sub => format!("_[{text}]"),
                        Kind::Sup => format!("^[{text}]"),
                        Kind::Text | Kind::Rule => text.clone(),
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn fractions_center_on_their_bar() {
        assert_eq!(
            rows(
                r"\[ Y(\omega)=\frac{I(\omega)}{V(\omega)}=P_{33}^{\mathrm{tot}},\qquad \omega=2\pi f. \]",
                ""
            ),
            [
                "       I(ω)",
                "Y(ω) = ──── = P₃₃^[tot],    ω = 2πf.",
                "       V(ω)"
            ]
        );
    }

    #[test]
    fn grouping_does_not_change_baselines_or_boundary_spacing() {
        let scope = crate::scan::definitions(include_str!("prelude.tex"));
        let atoms: Vec<Block> = [
            "",
            "x",
            "=",
            "-",
            "+",
            r"\quad",
            r"\frac ab",
            r"\sqrt{\frac ab}",
            r"\frac ab_i^n",
            r"\frac ab_{i_j}^{n^p}",
            r"\left(\frac ab\right)",
        ]
        .iter()
        .map(|source| {
            let items = tree::build(&tex::expand(&tex::parse(source).unwrap(), &scope, 0).unwrap())
                .unwrap();
            block(&items, Display).unwrap()
        })
        .collect();
        for a in &atoms {
            for b in &atoms {
                for c in &atoms {
                    let left = beside(vec![beside(vec![a.clone(), b.clone()]), c.clone()]);
                    let right = beside(vec![a.clone(), beside(vec![b.clone(), c.clone()])]);
                    assert_eq!(left.rows, right.rows);
                    assert_eq!(left.base, right.base);
                    assert_eq!(left.width, right.width);
                    assert_eq!(left.edges, right.edges);
                    assert_eq!(left.width, left.rows.iter().map(measure).max().unwrap());
                }
            }
        }
    }

    #[test]
    fn rule_spacing_preserves_aligned_relation_columns() {
        for source in [
            r"\begin{aligned}\frac ab&=x\\c&=\frac de\end{aligned}",
            r"\begin{aligned}\frac ab&=\frac cd\\x&=y\end{aligned}",
            r"\begin{aligned}x&=y\\\sqrt{\frac ab}&=z\end{aligned}",
        ] {
            let grid = rows(source, "");
            let columns: Vec<_> = grid
                .iter()
                .filter_map(|row| row.find('=').map(|at| glyph::width(&row[..at])))
                .collect();
            assert_eq!(columns.len(), 2, "{source}");
            assert_eq!(columns[0], columns[1], "{source}: {grid:?}");
        }
    }

    #[test]
    fn scripts_after_blocks_ignore_math_whitespace() {
        for (base, expected) in [
            (r"\frac{a}{b}", vec!["a ^[n]", "─  + z", "b _[i]"]),
            (r"\sqrt{x}", vec![" ┌─^[n]", "╲│x_[i] + z"]),
            (
                r"\left(\frac{a}{b}\right)",
                vec!["⎛a⎞^[n]", "⎜─⎟ + z", "⎝b⎠_[i]"],
            ),
            (
                r"\begin{pmatrix}a\\b\end{pmatrix}",
                vec!["⎛a⎞^[n]", "⎝b⎠_[i] + z"],
            ),
            (
                r"{\frac{a}{b}+c}",
                vec!["a    ^[n]", "─ + c + z", "b    _[i]"],
            ),
        ] {
            for gap in ["", " ", "\n", " % comment\n "] {
                for script in ["_i^n", "^n_i"] {
                    let source = format!(r"\[{base}{gap}{script}+z\]");
                    assert_eq!(rows(&source, ""), expected, "{source}");
                }
            }
        }
        assert_eq!(rows(r"\[x _i ^n+y^2\]", ""), ["x_[i]^[n] + y²"]);
    }

    #[test]
    fn style_declarations_after_scripts_keep_their_scope() {
        assert_eq!(
            rows(
                r"\[\textstyle\sum\limits_i\displaystyle\frac{a}{b}+\sqrt{x}\]",
                ""
            ),
            ["  a", "∑ ─ + √x", "i b"]
        );
        assert_eq!(
            rows(
                r"\[\textstyle{\displaystyle\frac{a}{b}}_i\displaystyle\frac{c}{d}\]",
                ""
            ),
            ["a  c", "─  ─", "b _[i]d"]
        );
        assert_eq!(
            rows(
                r"\[\textstyle{\sum\limits_i\displaystyle\frac{a}{b}}+\frac{c}{d}\]",
                ""
            ),
            ["  a", "∑ ─ + c/d", "i b"]
        );
    }

    #[test]
    fn an_odd_cell_keeps_a_visible_fraction_rule() {
        glyph::set_cells(glyph::Cells {
            wide: true,
            overrides: vec![(0x03b1, 0x03b1, 1)],
            ..Default::default()
        });
        assert_eq!(rows(r"\[ \frac{\alpha}{b} \]", ""), ["α", "−", "b"]);
        assert_eq!(rows(r"\[ \frac{abc}{d} \]", ""), ["abc", "─−", " d"]);
        glyph::set_cells(glyph::Cells {
            wide: true,
            overrides: vec![(0x2212, 0x2212, 2)],
            ..Default::default()
        });
        assert_eq!(rows(r"\[ \frac{a}{b} \]", ""), ["a", "-", "b"]);
        glyph::set_cells(glyph::Cells::default());
    }

    #[test]
    fn wide_delimiters_and_braces_report_their_drawn_width() {
        glyph::set_cells(glyph::Cells {
            wide: true,
            overrides: vec![],
            ..Default::default()
        });
        let scope = crate::scan::definitions(include_str!("prelude.tex"));
        for source in [
            r"\left\langle\frac{a}{b}\right\rangle",
            r"\sqrt{\left|\frac{a}{b}\right|}",
            r"\overbrace{abcdef}^{n}=\underbrace{abc}_{m}",
        ] {
            let items = tree::build(&tex::expand(&tex::parse(source).unwrap(), &scope, 0).unwrap())
                .unwrap();
            let laid = block(&items, Display).unwrap();
            assert_eq!(
                laid.width,
                laid.rows.iter().map(measure).max().unwrap(),
                "{source}"
            );
        }
        let brace = braced(Block::text("abcdef"), true, None);
        assert_eq!(brace.width, 6);
        assert_eq!(glyph::plain(&brace.rows[0]), "┌┴┐");
        glyph::set_cells(glyph::Cells::default());
    }

    #[test]
    fn limits_stack_and_integrals_stand_tall() {
        assert_eq!(
            rows(
                r"\[ L=\frac{1}{N}\sum_{i=1}^{N}\min_{k}e_{ik}+\int_0^1 f \]",
                ""
            ),
            [
                "    1  N           ⌠1",
                "L = ─  ∑ min e_[ik] + ⎮ f",
                "    N i=1 k        ⌡0"
            ]
        );
    }

    #[test]
    fn environments_align_and_fence() {
        assert_eq!(
            rows(
                r"\begin{align} a&=b+c,\label{x}\\ dd&=\frac{1}{2}. \end{align}",
                ""
            ),
            [" a = b + c,", "     1", "dd = ─.", "     2"]
        );
        assert_eq!(
            rows(
                r"\[ |x|=\begin{cases} x & x\geq0,\\ -x & x<0. \end{cases} \]",
                ""
            ),
            ["      ⎰x    x≥0,", "|x| = ⎱−x   x<0."]
        );
        assert_eq!(
            rows(
                r"\[ \left\{ x\in X : \begin{aligned} &a,\\ &b \end{aligned} \right\} \]",
                ""
            ),
            ["⎰        a,⎱", "⎱x ∈ X : b ⎰"]
        );
    }

    #[test]
    fn roots_binomials_and_intertext() {
        assert_eq!(
            rows(r"\[ s=\sqrt{a^2+b}+\binom{n}{k} \]", ""),
            ["     ┌──────", "s = ╲│a² + b + ⎛n⎞", "               ⎝k⎠"]
        );
        assert_eq!(
            rows(
                r"\begin{align} a&=1,\\ \intertext{and} bb&=2. \end{align}",
                ""
            ),
            [" a = 1,", "and", "bb = 2."]
        );
        assert_eq!(
            rows("$\\displaystyle\n\\sum_{\\substack{i<m\\\\ j<n}} P$", ""),
            [" ∑ P", "i<m", "j<n"]
        );
    }

    #[test]
    fn fraction_parts_and_matrix_cells_are_text_style() {
        // As in TeX: inside a display fraction, fractions, roots and limits
        // are written on the row.
        assert_eq!(
            rows(
                r"\[ e=\frac{\sum_{m=1}^{F}|y_m|^2}{\frac{a}{b}+\sqrt{2}} \]",
                ""
            ),
            ["    ∑_[m=1]^[F]|y_[m]|²", "e = ──────────", "      a/b+√2"]
        );
        assert_eq!(
            rows(r"\[ \begin{pmatrix}\frac12&0\\0&1\end{pmatrix} \]", ""),
            ["⎛½ 0⎞", "⎝0 1⎠"]
        );
        assert_eq!(
            rows("\\begin{equation} a=b \\\\ \\end{equation}", ""),
            ["a = b"]
        );
    }

    #[test]
    fn nested_environments_and_top_level_rows() {
        assert_eq!(
            rows(
                r"\begin{align} x&=\begin{pmatrix}1&2\\3&4\end{pmatrix}\\ y&=0 \end{align}",
                ""
            ),
            ["    ⎛1 2⎞", "x = ⎝3 4⎠", "y = 0"]
        );
        assert_eq!(rows(r"\[ a+b \\ c \]", ""), ["a + b", "  c"]);
    }

    #[test]
    fn braces_carry_their_notes() {
        assert_eq!(
            rows(
                r"\[ \overbrace{a+b+c}^{n}=\underbrace{xyz}_{\text{one}} \]",
                ""
            ),
            [
                "    n",
                "┌───┴───┐",
                "a + b + c = xyz",
                "            └┬┘",
                "            one"
            ]
        );
    }

    #[test]
    fn text_math_and_kerns() {
        assert_eq!(
            rows(
                r"\[ \partial_s f = g\quad\text{for $x=x_0$.}\kern-2em \]",
                ""
            ),
            ["∂_[s]f = g   for x=x₀."]
        );
    }
}
