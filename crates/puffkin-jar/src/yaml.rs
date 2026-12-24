//! Reads the simple YAML of a `plugin.yml`.
//!
//! Only what is certain to be read as Bukkit reads it is accepted. Anything unusual is refused.

use crate::{Refusal, class::Result};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Null,
    /// A quoted text, or a plain one that is no number, date or boolean.
    Text(String),
    /// A plain number or boolean, which Bukkit turns into a text of its own form.
    Plain(String),
    List(Vec<Self>),
    Map(Vec<(String, Self)>),
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Map(entries) => entries.iter().find(|(name, _)| name == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// The text Java makes of the value, when that is certain.
    pub fn text(&self) -> Result<Option<String>> {
        match self {
            Self::Null => Ok(None),
            Self::Text(text) => Ok(Some(text.clone())),
            Self::Plain(text) => {
                let digits = text.strip_prefix('-').unwrap_or(text);
                let is_whole = |digits: &str| {
                    digits.bytes().all(|byte| byte.is_ascii_digit())
                        && (1..=6).contains(&digits.len())
                        && (digits == "0" || !digits.starts_with('0'))
                };
                let is_same = matches!(&**text, "true" | "false")
                    || is_whole(digits)
                    || digits.split_once('.').is_some_and(|(whole, rest)| {
                        is_whole(whole)
                            && (1..=6).contains(&rest.len())
                            && rest.bytes().all(|byte| byte.is_ascii_digit())
                            && (rest == "0" || !rest.ends_with('0'))
                            && (whole != "0" || rest == "0" || rest.starts_with(|c| c != '0'))
                    });
                if is_same {
                    Ok(Some(text.clone()))
                } else {
                    Err(refused(&format!("the value {text}")))
                }
            }
            Self::List(_) | Self::Map(_) => Err(refused("a list in place of a text")),
        }
    }
}

fn refused(what: &str) -> Refusal {
    Refusal::new(format!("{what} in the plugin.yml"))
}

struct Line<'a> {
    indent: usize,
    text: &'a str,
}

pub fn parse(text: &str) -> Result<Value> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = Vec::new();
    for raw in text.lines() {
        let line = without_comment(raw)?.trim_end();
        let content = line.trim_start_matches(' ');
        if content.is_empty() {
            continue;
        }
        if content.starts_with('\t') || content.starts_with("---") || content.starts_with("...") {
            return Err(refused("a tab or document mark"));
        }
        lines.push(Line {
            indent: line.len() - content.len(),
            text: content,
        });
    }
    let mut at = 0;
    let value = block(&lines, &mut at, 0)?;
    if at < lines.len() {
        return Err(refused("an odd indent"));
    }
    Ok(value)
}

/// Cuts a comment, which starts at the start or after a space, outside of quotes.
fn without_comment(line: &str) -> Result<&str> {
    let mut quote = None;
    let mut before = ' ';
    for (index, letter) in line.char_indices() {
        match quote {
            Some(open) if letter == open && !(open == '"' && before == '\\') => quote = None,
            None if letter == '#' && before.is_whitespace() => return Ok(&line[..index]),
            // Quotes only count at the start of a value
            None if matches!(letter, '"' | '\'') && " [,{".contains(before) => quote = Some(letter),
            _ => {}
        }
        before = letter;
    }
    if quote.is_some() {
        return Err(refused("a text over several lines"));
    }
    Ok(line)
}

/// The value made of the lines from `at` on that are indented by at least `least`.
fn block(lines: &[Line<'_>], at: &mut usize, least: usize) -> Result<Value> {
    let Some(first) = lines.get(*at).filter(|line| line.indent >= least) else {
        return Ok(Value::Null);
    };
    let indent = first.indent;
    if is_item(first.text) {
        return list(lines, at, indent);
    }
    let mut entries: Vec<(String, Value)> = Vec::new();
    while let Some(line) = lines.get(*at).filter(|line| line.indent == indent) {
        if is_item(line.text) {
            return Err(refused("a list in a list of names"));
        }
        let (key, rest) = key(line.text)?;
        *at += 1;
        let value = if rest.is_empty() {
            match lines.get(*at) {
                // A list may start as far left as the name it is for
                Some(next) if next.indent == indent && is_item(next.text) => {
                    list(lines, at, indent)?
                }
                _ => block(lines, at, indent + 1)?,
            }
        } else {
            let value = scalar(rest)?;
            if lines.get(*at).is_some_and(|next| next.indent > indent) {
                return Err(refused("a text over several lines"));
            }
            value
        };
        if entries.iter().any(|(known, _)| *known == key) {
            return Err(refused("a name twice"));
        }
        entries.push((key, value));
    }
    Ok(Value::Map(entries))
}

fn is_item(text: &str) -> bool {
    text == "-" || text.starts_with("- ")
}

fn list(lines: &[Line<'_>], at: &mut usize, indent: usize) -> Result<Value> {
    let mut items = Vec::new();
    while let Some(line) = lines.get(*at).filter(|line| line.indent == indent) {
        if !is_item(line.text) {
            break;
        }
        let rest = line.text[1..].trim_start();
        *at += 1;
        let is_nested = lines.get(*at).is_some_and(|next| next.indent > indent);
        if rest.is_empty() || is_nested || is_item(rest) || has_key(rest) {
            return Err(refused("a list of more than texts"));
        }
        items.push(scalar(rest)?);
    }
    Ok(Value::List(items))
}

fn has_key(text: &str) -> bool {
    !text.starts_with(['"', '\'', '[']) && (text.ends_with(':') || text.contains(": "))
}

fn key(text: &str) -> Result<(String, &str)> {
    let (key, rest) = if text.starts_with(['"', '\'']) {
        let (key, rest) = quoted(text)?;
        let rest = rest.strip_prefix(':').ok_or_else(|| refused("a name"))?;
        (key, rest)
    } else {
        let end = text
            .find(": ")
            .or_else(|| text.strip_suffix(':').map(str::len));
        let end = end.ok_or_else(|| refused("a line without a name"))?;
        let key = &text[..end];
        let is_simple = |c: char| c.is_ascii_alphanumeric() || "-_.*".contains(c);
        if key.is_empty() || !key.chars().all(is_simple) || key.starts_with(['-', '*']) {
            return Err(refused("a name"));
        }
        if !matches!(plain(key)?, Value::Text(_)) {
            return Err(refused("a number as name"));
        }
        (key.to_owned(), &text[end + 1..])
    };
    if !rest.is_empty() && !rest.starts_with(' ') {
        return Err(refused("a name"));
    }
    Ok((key, rest.trim_start()))
}

fn scalar(text: &str) -> Result<Value> {
    if text.starts_with(['"', '\'']) {
        let (value, rest) = quoted(text)?;
        return if rest.trim().is_empty() {
            Ok(Value::Text(value))
        } else {
            Err(refused("letters after a quoted text"))
        };
    }
    if let Some(inside) = text.strip_prefix('[') {
        return flow_list(inside);
    }
    if text == "{}" {
        return Ok(Value::Map(Vec::new()));
    }
    if text.contains(": ") || text.ends_with(':') {
        return Err(refused("a colon in a text without quotes"));
    }
    plain(text)
}

fn flow_list(mut rest: &str) -> Result<Value> {
    let mut items = Vec::new();
    loop {
        rest = rest.trim_start();
        if let Some(after) = rest.strip_prefix(']') {
            return if after.trim().is_empty() {
                Ok(Value::List(items))
            } else {
                Err(refused("letters after a list"))
            };
        }
        let item;
        if rest.starts_with(['"', '\'']) {
            let (text, after) = quoted(rest)?;
            item = Value::Text(text);
            rest = after.trim_start();
        } else {
            let end = rest
                .find([',', ']'])
                .ok_or_else(|| refused("a list over several lines"))?;
            let text = rest[..end].trim_end();
            if text.is_empty() || text.contains(['[', '{', '}', ':', '"', '\'']) {
                return Err(refused("a list of more than texts"));
            }
            item = plain(text)?;
            rest = &rest[end..];
        }
        items.push(item);
        match rest.strip_prefix(',') {
            Some(after) => rest = after,
            None if rest.starts_with(']') => {}
            None => return Err(refused("a list")),
        }
    }
}

/// The text in quotes at the start, and what follows it.
fn quoted(text: &str) -> Result<(String, &str)> {
    let mut letters = text.char_indices();
    let open = letters.next().map_or('"', |(_, quote)| quote);
    let mut value = String::new();
    while let Some((index, letter)) = letters.next() {
        if letter == open {
            let rest = &text[index + 1..];
            if open == '\'' && rest.starts_with('\'') {
                letters.next();
                value.push('\'');
                continue;
            }
            return Ok((value, rest));
        }
        if open == '"' && letter == '\\' {
            value.push(match letters.next() {
                Some((_, 'n')) => '\n',
                Some((_, 't')) => '\t',
                Some((_, same @ ('"' | '\\' | '/'))) => same,
                _ => return Err(refused("a special letter")),
            });
            continue;
        }
        value.push(letter);
    }
    Err(refused("a text over several lines"))
}

/// A text without quotes, which may be something else to YAML.
fn plain(text: &str) -> Result<Value> {
    let odd = [
        '&', '*', '!', '|', '>', '%', '@', '`', '{', '}', ']', ',', '?', '=',
    ];
    if text.starts_with(odd) || text.contains(" #") || text.contains('\t') {
        return Err(refused(&format!("the value {text}")));
    }
    let lower = text.to_ascii_lowercase();
    match &*lower {
        "~" | "null" => return Ok(Value::Null),
        "true" | "false" if lower == text => return Ok(Value::Plain(text.to_owned())),
        "true" | "false" | "yes" | "no" | "on" | "off" | "y" | "n" | ".nan" | ".inf" | "-.inf"
        | "+.inf" | "<<" => {
            return Err(refused(&format!("the value {text}")));
        }
        _ => {}
    }
    let is_number_like = text.starts_with(|c: char| c.is_ascii_digit() || "+-.".contains(c))
        && !text.contains(|c: char| c.is_ascii_alphabetic() && !"eExXoObB_".contains(c))
        && !text.contains(' ')
        && text.matches('.').count() < 2;
    Ok(if is_number_like {
        Value::Plain(text.to_owned())
    } else {
        Value::Text(text.to_owned())
    })
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use super::*;

    fn text(value: &str) -> Value {
        Value::Text(value.to_owned())
    }

    #[test]
    fn reads_a_plugin_file() {
        let value = parse(
            "# A comment\nname: Hello\nversion: 1.0.0 # last\napi-version: '26.3'\n\
             authors: [A, \"B, C\"]\ncommands:\n  hello:\n    description: \"Says: hi\\n\"\n\
             \x20   aliases:\n    - hi\n    - 'it''s'\n  bye:\nload: POSTWORLD\n",
        )
        .unwrap();
        assert_eq!(value.get("version"), Some(&text("1.0.0")));
        assert_eq!(value.get("api-version"), Some(&text("26.3")));
        let authors = Value::List(vec![text("A"), text("B, C")]);
        assert_eq!(value.get("authors"), Some(&authors));
        let commands = value.get("commands").unwrap();
        let hello = commands.get("hello").unwrap();
        assert_eq!(hello.get("description"), Some(&text("Says: hi\n")));
        let aliases = Value::List(vec![text("hi"), text("it's")]);
        assert_eq!(hello.get("aliases"), Some(&aliases));
        assert_eq!(commands.get("bye"), Some(&Value::Null));
        assert_eq!(value.get("load"), Some(&text("POSTWORLD")));
    }

    #[test]
    fn numbers_only_pass_in_the_form_java_gives_them() {
        let number = |text: &str| Value::Plain(text.to_owned()).text();
        for same in ["1", "1.0", "1.21", "0.5", "-3"] {
            assert_eq!(number(same), Ok(Some(same.to_owned())));
        }
        for other in ["1.10", "01", "1e3", "0x10", "1_000", "0.05"] {
            assert!(number(other).is_err(), "{other}");
        }
    }

    #[test]
    fn refuses_what_is_not_certain() {
        for odd in [
            "a: &x 1",
            "a: *x",
            "a: !t b",
            "a: |\n  b",
            "a: b\n  c",
            "a: yes",
            "a: b: c",
            "a: 1\na: 2",
            "\ta: b",
            "a:\n  - b: c",
            "a: [b\n  c]",
            "a: 'b",
            "just text",
        ] {
            assert!(parse(odd).is_err(), "{odd}");
        }
    }
}
