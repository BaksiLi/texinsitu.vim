//! Glyphs: which Unicode characters stand for a symbol, and how many text
//! cells each takes. Structure and geometry above never pick characters.

use serde::Serialize;
use std::collections::HashMap;
use std::sync::OnceLock;
use unicode_normalization::UnicodeNormalization;
use unicode_width::UnicodeWidthChar;

#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
pub enum Kind {
    #[serde(rename = "")]
    Text,
    #[serde(rename = "sub")]
    Sub,
    #[serde(rename = "sup")]
    Sup,
    /// A drawn stroke that carries no symbol of its own: a fraction bar, a
    /// radical, a brace or a frame. Editors may let it recede.
    #[serde(rename = "rule")]
    Rule,
}

pub type Row = Vec<(String, Kind)>;

/// The operators TeX sets apart. A binary one without a left operand is a
/// sign, as in `=-x`, and stays tight.
#[derive(Clone, Copy, PartialEq)]
pub enum Class {
    Binary,
    Relation,
}

struct Symbols {
    text: HashMap<String, String>,
    /// Classic name of each upright Greek letter, for font lookups.
    greek: HashMap<char, String>,
    operators: HashMap<char, Class>,
}

fn symbols() -> &'static Symbols {
    static TABLE: OnceLock<Symbols> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut text = HashMap::new();
        let mut greek = HashMap::new();
        let mut operators = HashMap::from([
            ('+', Class::Binary),
            ('-', Class::Binary),
            ('−', Class::Binary),
            ('=', Class::Relation),
            ('<', Class::Relation),
            ('>', Class::Relation),
        ]);
        for line in include_str!("symbols.tsv")
            .lines()
            .filter(|l| !l.starts_with('#'))
        {
            let mut fields = line.split('\t');
            let (Some(name), Some(value)) = (fields.next(), fields.next()) else {
                continue;
            };
            let class = match fields.next() {
                // unicode-math files ⋮ and ⋱ under relations; they are operands.
                _ if name.ends_with("dots") => None,
                Some("bin") => Some(Class::Binary),
                Some("rel") => Some(Class::Relation),
                _ => None,
            };
            let mut chars = value.chars();
            if let (Some(class), Some(c), None) = (class, chars.next(), chars.next()) {
                operators.insert(c, class);
            }
            text.insert(name.to_string(), value.to_string());
        }
        for (name, value) in &text {
            if let Some(classic) = name.strip_prefix("mup") {
                let mut chars = value.chars();
                if let (Some(c), None) = (chars.next(), chars.next()) {
                    greek.entry(c).or_insert_with(|| classic.to_string());
                }
            }
        }
        Symbols {
            text,
            greek,
            operators,
        }
    })
}

/// A symbol's characters by its TeX or unicode-math name.
pub fn symbol(name: &str) -> Option<&'static str> {
    symbols().text.get(name).map(String::as_str)
}

/// The spacing class of a binary or relation symbol.
pub fn class(c: char) -> Option<Class> {
    symbols().operators.get(&c).copied()
}

/// Whether the consumer writes scripts as Unicode script letters.
pub fn script_letters() -> bool {
    CELLS.with(|cells| cells.borrow().script_letters)
}

pub fn spacing_operator(c: char) -> bool {
    symbols().operators.contains_key(&c)
}

pub const SUP: [(char, char); 16] = [
    ('0', '⁰'),
    ('1', '¹'),
    ('2', '²'),
    ('3', '³'),
    ('4', '⁴'),
    ('5', '⁵'),
    ('6', '⁶'),
    ('7', '⁷'),
    ('8', '⁸'),
    ('9', '⁹'),
    ('+', '⁺'),
    ('-', '⁻'),
    ('−', '⁻'),
    ('=', '⁼'),
    ('(', '⁽'),
    (')', '⁾'),
];

pub const SUB: [(char, char); 16] = [
    ('0', '₀'),
    ('1', '₁'),
    ('2', '₂'),
    ('3', '₃'),
    ('4', '₄'),
    ('5', '₅'),
    ('6', '₆'),
    ('7', '₇'),
    ('8', '₈'),
    ('9', '₉'),
    ('+', '₊'),
    ('-', '₋'),
    ('−', '₋'),
    ('=', '₌'),
    ('(', '₍'),
    (')', '₎'),
];

/// The letters Unicode has as scripts. The gaps are Unicode's: no subscript
/// b, c, d, f, g, q, w, y, z or capitals, no superscript q, and little Greek.
pub const SUP_LETTERS: (&str, &str) = (
    "abcdefghijklmnoprstuvwxyzABDEGHIJKLMNOPRTUVWβγδφχ",
    "ᵃᵇᶜᵈᵉᶠᵍʰⁱʲᵏˡᵐⁿᵒᵖʳˢᵗᵘᵛʷˣʸᶻᴬᴮᴰᴱᴳᴴᴵᴶᴷᴸᴹᴺᴼᴾᴿᵀᵁⱽᵂᵝᵞᵟᵠᵡ",
);

pub const SUB_LETTERS: (&str, &str) = ("aehijklmnoprstuvxβγρφχ", "ₐₑₕᵢⱼₖₗₘₙₒₚᵣₛₜᵤᵥₓᵦᵧᵨᵩᵪ");

pub fn radical(degree: &str) -> Option<&'static str> {
    match degree {
        "" | "2" => Some("√"),
        "3" => Some("∛"),
        "4" => Some("∜"),
        _ => None,
    }
}

/// A lone letter or digit needs no parentheses or drawn roof, even when
/// its font gives it two cells. Combining marks belong to that same glyph.
pub fn single_symbol(row: &Row) -> bool {
    let mut chars = row
        .iter()
        .flat_map(|(text, _)| text.chars())
        .filter(|c| c.width() != Some(0));
    chars.next().is_some_and(char::is_alphanumeric) && chars.next().is_none()
}

pub fn large(name: &str) -> Option<&'static str> {
    Some(match name {
        "sum" => "∑",
        "prod" => "∏",
        "coprod" => "∐",
        "int" => "∫",
        "iint" => "∬",
        "iiint" => "∭",
        "oint" => "∮",
        "bigcup" => "⋃",
        "bigcap" => "⋂",
        "bigoplus" => "⨁",
        "bigotimes" => "⨂",
        "bigvee" => "⋁",
        "bigwedge" => "⋀",
        _ => return None,
    })
}

/// An extensible arrow: its left head, shaft stroke and right head drawn
/// under a label, and the one long arrow that stands for it on a row.
pub fn arrow(name: &str) -> Option<[&'static str; 4]> {
    Some(match name {
        "xrightarrow" => ["", "─", "→", "⟶"],
        "xleftarrow" => ["←", "─", "", "⟵"],
        "xleftrightarrow" => ["←", "─", "→", "⟷"],
        "xRightarrow" => ["", "═", "⇒", "⟹"],
        "xLeftarrow" => ["⇐", "═", "", "⟸"],
        "xLeftrightarrow" => ["⇐", "═", "⇒", "⟺"],
        "xmapsto" => ["├", "─", "→", "⟼"],
        _ => return None,
    })
}

/// unicode-math's name prefix for a font command; "" keeps letters upright.
pub fn font(name: &str) -> Option<&'static str> {
    Some(match name {
        "mathbf" | "boldsymbol" | "textbf" | "pmb" => "mbf",
        "mathcal" => "mscr",
        "mathscr" => "mbfscr",
        "mathbb" => "Bbb",
        "mathfrak" => "mfrak",
        "mathsf" => "msans",
        "mathtt" => "mtt",
        // Named, so that `script_letters` can tell its words from variables.
        "mathrm" | "mathup" => "up",
        _ => return None,
    })
}

/// Combining mark of an accent over one symbol, and whether over a word of
/// letters it spreads to each letter.
pub fn accent(name: &str) -> Option<(char, Option<char>)> {
    Some(match name {
        "widetilde" => ('\u{303}', Some('\u{303}')),
        "widehat" => ('\u{302}', Some('\u{302}')),
        "bar" => ('\u{305}', Some('\u{304}')),
        "tilde" => ('\u{303}', None),
        "hat" => ('\u{302}', None),
        "vec" => ('\u{20d7}', None),
        "dot" => ('\u{307}', None),
        "ddot" => ('\u{308}', None),
        "breve" => ('\u{306}', None),
        "check" => ('\u{30c}', None),
        "acute" => ('\u{301}', None),
        "grave" => ('\u{300}', None),
        _ => return None,
    })
}

#[derive(Default)]
pub struct Line(pub Row);

impl Line {
    pub fn push(&mut self, text: &str, kind: Kind) {
        if text.is_empty() {
            return;
        }
        match self.0.last_mut() {
            Some((last, Kind::Text)) if kind == Kind::Text => last.push_str(text),
            _ => self.0.push((text.to_string(), kind)),
        }
    }

    pub fn extend(&mut self, row: Row) {
        for (text, kind) in row {
            self.push(&text, kind);
        }
    }
}

pub fn plain(row: &Row) -> String {
    row.iter().map(|(text, _)| text.as_str()).collect()
}

/// How the consumer draws text cells: their widths, including editor
/// overrides, and how it shows letter scripts.
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
pub struct Cells {
    /// 'ambiwidth' is double: East Asian Ambiguous characters (UAX #11),
    /// Greek letters and box drawing among them, take two cells.
    #[serde(default)]
    pub wide: bool,
    /// Inclusive codepoint ranges [first, last, width], which override the
    /// rest. Vim supplies these from getcellwidths().
    #[serde(default)]
    pub overrides: Vec<(u32, u32, usize)>,
    /// Write variables in scripts as Unicode script letters (`xᵢ`, `Aᵀ`), for
    /// a consumer that cannot draw smaller or italic type, and mark every
    /// script `sub` or `sup`, those included, for one colour. Off by default.
    #[serde(default)]
    pub script_letters: bool,
}

thread_local! {
    static CELLS: std::cell::RefCell<Cells> = std::cell::RefCell::default();
}

pub fn set_cells(cells: Cells) {
    CELLS.with(|c| *c.borrow_mut() = cells);
}

fn ambiguous(c: char) -> bool {
    // Our own table, not unicode-width's CJK mode, which keeps Greek narrow
    // where Vim does not.
    static RANGES: OnceLock<Vec<(u32, u32)>> = OnceLock::new();
    let ranges = RANGES.get_or_init(|| {
        include_str!("ambiguous.tsv")
            .lines()
            .filter(|l| !l.starts_with('#'))
            .map(|l| {
                let (a, b) = l.split_once('\t').unwrap();
                (
                    u32::from_str_radix(a, 16).unwrap(),
                    u32::from_str_radix(b, 16).unwrap(),
                )
            })
            .collect()
    });
    let c = c as u32;
    use std::cmp::Ordering::*;
    ranges
        .binary_search_by(|&(a, b)| {
            if b < c {
                Less
            } else if a > c {
                Greater
            } else {
                Equal
            }
        })
        .is_ok()
}

pub fn width(text: &str) -> usize {
    CELLS.with(|cells| {
        let cells = cells.borrow();
        text.chars()
            .map(|c| {
                let code = c as u32;
                let set = cells
                    .overrides
                    .iter()
                    .find(|&&(a, b, _)| a <= code && code <= b);
                if let Some(&(_, _, w)) = set {
                    return w;
                }
                let base = c.width().unwrap_or(0);
                if cells.wide && base == 1 && ambiguous(c) {
                    2
                } else {
                    base
                }
            })
            .sum()
    })
}

/// The letter, digit or Greek letter `c` in a unicode-math font.
pub fn styled(c: char, prefix: &str) -> String {
    // As in TeX, capital Greek, ∂ and ∇ are not italic variables.
    let variable = c.is_ascii_alphabetic() || c.is_lowercase();
    if matches!(prefix, "" | "up") || prefix == "mit" && !variable {
        return c.to_string();
    }
    if prefix == "mit" && c == 'h' {
        return "ℎ".into(); // Unicode encoded it earlier, as Planck's constant.
    }
    let table = symbols();
    const DIGITS: [&str; 10] = [
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine",
    ];
    let name = match c {
        'A'..='Z' | 'a'..='z' => c.to_string(),
        '0'..='9' => DIGITS[c as usize - '0' as usize].to_string(),
        _ => match table.greek.get(&c) {
            Some(name) => name.clone(),
            None => return c.to_string(),
        },
    };
    table
        .text
        .get(&format!("{prefix}{name}"))
        .cloned()
        .unwrap_or_else(|| c.to_string())
}

pub fn script_kind(c: char) -> Kind {
    let among = |table: &[(char, char)], letters: &str| {
        table.iter().any(|&(_, script)| script == c) || letters.contains(c)
    };
    if among(&SUB, SUB_LETTERS.1) {
        Kind::Sub
    } else if among(&SUP, SUP_LETTERS.1) {
        Kind::Sup
    } else {
        Kind::Text
    }
}

/// A finished row with its script characters marked as the scripts they are,
/// if `script_letters` asks. Layout before this treats them as plain text:
/// they carry their level, so they need no style and no rows.
pub fn marked_scripts(row: Row) -> Row {
    if !CELLS.with(|cells| cells.borrow().script_letters) {
        return row;
    }
    let mut out = Row::new();
    for (text, kind) in row {
        if kind != Kind::Text {
            out.push((text, kind));
            continue;
        }
        let mut run = String::new();
        let mut run_kind = Kind::Text;
        for c in text.chars() {
            let kind = script_kind(c);
            if kind != run_kind && !run.is_empty() {
                out.push((std::mem::take(&mut run), run_kind));
            }
            run_kind = kind;
            run.push(c);
        }
        if !run.is_empty() {
            out.push((run, run_kind));
        }
    }
    out
}

/// The mark of a symbol that is one combining character.
pub fn combining(symbol: &str) -> Option<char> {
    let mut chars = symbol.chars();
    chars
        .next()
        .filter(|c| c.width() == Some(0) && chars.next().is_none())
}

/// A row with `mark` over or under every visible character.
pub fn marked(row: Row, mark: char) -> Row {
    row.into_iter()
        .map(|(text, kind)| {
            let text: String = text
                .chars()
                .flat_map(|c| {
                    if c.width().unwrap_or(0) > 0 {
                        vec![c, mark]
                    } else {
                        vec![c]
                    }
                })
                .collect();
            (text.nfc().collect(), kind)
        })
        .collect()
}

pub fn text_accent(name: &str) -> Option<char> {
    Some(match name {
        "'" => '\u{301}',
        "`" => '\u{300}',
        "^" => '\u{302}',
        "~" => '\u{303}',
        "=" => '\u{304}',
        "u" => '\u{306}',
        "." => '\u{307}',
        "\"" => '\u{308}',
        "r" => '\u{30a}',
        "H" => '\u{30b}',
        "v" => '\u{30c}',
        "d" => '\u{323}',
        "c" => '\u{327}',
        "k" => '\u{328}',
        "b" => '\u{331}',
        _ => return None,
    })
}
