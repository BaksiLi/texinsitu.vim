//! Reading TeX: tokens, and the document's own definitions expanded in place.
//!
//! Nothing here knows what a command means. That is the structure layer's
//! business (`tree`); this layer only knows how TeX groups and substitutes.

use crate::glyph::{accent, font};
use crate::scan::Definitions;

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Ch(char),
    Cmd(String),
    Group(Vec<Item>),
    Param(usize),
}

use Item::*;

/// Groups, fences, environments and definitions nested deeper than this are
/// not a formula anyone reads. Layout recurses, so a resident kernel must
/// decline them instead of running out of stack.
const NESTING: usize = 64;

pub fn parse(source: &str) -> Option<Vec<Item>> {
    let chars: Vec<char> = source.chars().collect();
    let mut stack = vec![Vec::new()];
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        match c {
            '\\' => {
                let start = i;
                while i < chars.len() && chars[i].is_ascii_alphabetic() {
                    i += 1;
                }
                if i == start && i < chars.len() {
                    i += 1;
                }
                stack
                    .last_mut()?
                    .push(Cmd(chars[start..i].iter().collect()));
            }
            '{' if stack.len() > NESTING => return None,
            '{' => stack.push(Vec::new()),
            '}' => {
                let group = stack.pop()?;
                stack.last_mut()?.push(Group(group));
            }
            '#' if chars.get(i).is_some_and(|d| d.is_ascii_digit()) => {
                stack
                    .last_mut()?
                    .push(Param(chars[i].to_digit(10)? as usize));
                i += 1;
            }
            '%' => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            _ => stack.last_mut()?.push(Ch(c)),
        }
    }
    (stack.len() == 1).then(|| stack.pop().unwrap())
}

pub fn blank(item: &Item) -> bool {
    matches!(item, Ch(c) if c.is_whitespace())
}

pub fn next(items: &[Item], i: &mut usize) -> Option<Item> {
    while items.get(*i).is_some_and(blank) {
        *i += 1;
    }
    let item = items.get(*i)?.clone();
    *i += 1;
    Some(item)
}

pub fn peek(items: &[Item], i: usize) -> Option<&Item> {
    items[i.min(items.len())..].iter().find(|item| !blank(item))
}

/// A mandatory argument: a group's contents or a single item. A font, text
/// or accent command brings its own argument, as in `x_\mathrm{eff}`.
pub fn argument(items: &[Item], i: &mut usize) -> Option<Vec<Item>> {
    Some(match next(items, i)? {
        Group(group) => group,
        Ch('}') => return None,
        Cmd(name)
            if font(&name).is_some()
                || accent(&name).is_some()
                || name.starts_with("text")
                || ["mbox", "operatorname", "overline", "underline"].contains(&name.as_str()) =>
        {
            let mut j = *i;
            match next(items, &mut j) {
                Some(group @ Group(_)) => {
                    *i = j;
                    vec![Cmd(name), group]
                }
                _ => vec![Cmd(name)],
            }
        }
        item => vec![item],
    })
}

/// An optional `[...]` argument, if one follows.
pub fn optional(items: &[Item], i: &mut usize) -> Option<Vec<Item>> {
    let mut j = *i;
    if next(items, &mut j)? != Ch('[') {
        return None;
    }
    let close = j + items[j..].iter().position(|item| *item == Ch(']'))?;
    *i = close + 1;
    Some(items[j..close].to_vec())
}

/// Annotated equals signs Unicode has as one relation (after UniTeX).
fn relation(over: &[Item], base: &[Item]) -> Option<char> {
    let over: Vec<&Item> = over.iter().filter(|item| !blank(item)).collect();
    if base.iter().filter(|item| !blank(item)).collect::<Vec<_>>() != [&Ch('=')] {
        return None;
    }
    let word = |items: &[&Item]| -> Option<String> {
        items
            .iter()
            .map(|item| if let Ch(c) = item { Some(*c) } else { None })
            .collect()
    };
    match (over.as_slice(), word(&over).as_deref()) {
        ([Cmd(name)], _) if name == "Delta" => Some('≜'),
        ([Cmd(name)], _) if name == "star" => Some('≛'),
        ([Cmd(name), Group(g)], _)
            if name == "mathrm"
                && word(&g.iter().collect::<Vec<_>>()).as_deref() == Some("def") =>
        {
            Some('≝')
        }
        (_, Some("def")) => Some('≝'),
        (_, Some("?")) => Some('≟'),
        (_, Some("m")) => Some('≞'),
        _ => None,
    }
}

/// Replace defined commands by their bodies, arguments in place of `#n`.
pub fn expand(items: &[Item], defs: &Definitions, mut depth: usize) -> Option<Vec<Item>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < items.len() {
        let item = &items[i];
        i += 1;
        match item {
            Cmd(name) if name == "left" || name == "begin" => depth += 1,
            Cmd(name) if name == "right" || name == "end" => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth > NESTING {
            return None; // Or a definition that never ends.
        }
        match item {
            Group(group) => out.push(Group(expand(group, defs, depth + 1)?)),
            Cmd(name) if name == "overset" || name == "stackrel" => {
                let mut j = i;
                let found = argument(items, &mut j)
                    .zip(argument(items, &mut j))
                    .and_then(|(over, base)| relation(&over, &base));
                // Otherwise the writers stack it: over the base in display
                // math, as a superscript on the row.
                match found {
                    Some(symbol) => {
                        out.push(Ch(symbol));
                        i = j;
                    }
                    None => out.push(item.clone()),
                }
            }
            Cmd(name) if defs.contains_key(name) => {
                i = call(&mut out, name, items, i, defs, depth)?
            }
            other => out.push(other.clone()),
        }
    }
    Some(out)
}

fn call(
    out: &mut Vec<Item>,
    name: &str,
    items: &[Item],
    mut i: usize,
    defs: &Definitions,
    depth: usize,
) -> Option<usize> {
    let (spec, default, body) = defs.get(name)?;
    let mut values = Vec::new();
    for kind in spec.chars() {
        values.push(if kind == '[' {
            optional(items, &mut i).or_else(|| parse(default.as_deref()?))
        } else {
            Some(argument(items, &mut i)?)
        });
    }
    let body = substitute(&parse(body)?, &values)?;
    out.push(Group(expand(&body, defs, depth + 1)?));
    Some(i)
}

fn substitute(body: &[Item], values: &[Option<Vec<Item>>]) -> Option<Vec<Item>> {
    body.iter()
        .map(|item| {
            Some(match item {
                Param(n) => Group(values.get(n.checked_sub(1)?)?.clone()?),
                Group(group) => Group(substitute(group, values)?),
                other => other.clone(),
            })
        })
        .collect()
}

/// A formula's body without its delimiters: `$…$`, `$$…$$`, `\(…\)`, `\[…\]`.
/// Anything else, an environment or a bare body, is returned whole.
pub fn body(raw: &str) -> &str {
    for (open, close) in [("$$", "$$"), ("$", "$"), ("\\(", "\\)"), ("\\[", "\\]")] {
        if let Some(inner) = raw
            .strip_prefix(open)
            .and_then(|rest| rest.strip_suffix(close))
        {
            return inner;
        }
    }
    raw
}
