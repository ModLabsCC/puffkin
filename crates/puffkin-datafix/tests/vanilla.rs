//! Compares the fixes with vanilla's: `vanilla.tsv` has block entities, entities and items of older
//! versions and what `DataFixers` of the current version makes of them. Old fields that vanilla only
//! leaves behind next to the new ones are not in there.

#![allow(clippy::unwrap_used, clippy::panic)]

use puffkin_datafix::{
    DataFixType, FixContext,
    client::{from_client, to_client},
    update_to_current,
};
use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

struct Case {
    fix_type: DataFixType,
    version: i32,
    old: NbtCompound,
    expected: NbtCompound,
}

fn cases() -> impl Iterator<Item = Case> {
    let lines = include_str!("vanilla.tsv").lines();
    lines.filter(|line| !line.starts_with('#')).map(|line| {
        let [kind, version, old, expected] =
            line.split('\t').collect::<Vec<_>>().try_into().unwrap();
        Case {
            fix_type: match kind {
                "block_entity" => DataFixType::BlockEntity,
                "entity" => DataFixType::Entity,
                "item" => DataFixType::ItemStack,
                other => panic!("unknown type {other}"),
            },
            version: version.parse().unwrap(),
            old: parse(old),
            expected: sorted(parse(expected)),
        }
    })
}

fn parse(snbt: &str) -> NbtCompound {
    let mut rest = snbt;
    match value(&mut rest) {
        NbtTag::Compound(compound) if rest.is_empty() => compound,
        other => panic!("{snbt}: {other:?}, then {rest}"),
    }
}

/// Reads the SNBT that vanilla writes, and the same with other quotes. Lists of numbers have a
/// type in front.
fn value(rest: &mut &str) -> NbtTag {
    if skip(rest, "{") {
        let mut compound = NbtCompound::new();
        while !skip(rest, "}") {
            let key = string(rest);
            assert!(skip(rest, ":"), "{rest}");
            compound.put(&key, value(rest));
            skip(rest, ",");
        }
        NbtTag::Compound(compound)
    } else if skip(rest, "[I;") {
        NbtTag::IntArray(
            values(rest)
                .iter()
                .filter_map(NbtTag::as_numeric_int)
                .collect(),
        )
    } else if skip(rest, "[") {
        NbtTag::List(values(rest))
    } else if rest.starts_with(['"', '\'']) {
        NbtTag::String(string(rest).into())
    } else {
        number(&string(rest))
    }
}

fn values(rest: &mut &str) -> Vec<NbtTag> {
    let mut values = Vec::new();
    while !skip(rest, "]") {
        values.push(value(rest));
        skip(rest, ",");
    }
    values
}

fn string(rest: &mut &str) -> String {
    let Some(quote) = rest.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
        let end = rest.find([':', ',', '}', ']']).unwrap();
        let (text, after) = rest.split_at(end);
        *rest = after;
        return text.to_string();
    };
    let mut text = String::new();
    let mut chars = rest[1..].char_indices();
    while let Some((index, mut char)) = chars.next() {
        if char == quote {
            *rest = &rest[index + 2..];
            return text;
        }
        if char == '\\' {
            (_, char) = chars.next().unwrap();
        }
        text.push(char);
    }
    panic!("unclosed string");
}

fn number(text: &str) -> NbtTag {
    let digits = text.trim_end_matches(['b', 's', 'L', 'f', 'd']);
    match &text[digits.len()..] {
        "b" => NbtTag::Byte(digits.parse().unwrap()),
        "s" => NbtTag::Short(digits.parse().unwrap()),
        "L" => NbtTag::Long(digits.parse().unwrap()),
        "f" => NbtTag::Float(digits.parse().unwrap()),
        "d" => NbtTag::Double(digits.parse().unwrap()),
        _ => NbtTag::Int(digits.parse().unwrap()),
    }
}

fn skip(rest: &mut &str, prefix: &str) -> bool {
    rest.strip_prefix(prefix)
        .map(|after| *rest = after)
        .is_some()
}

/// Vanilla collects the hidden components in a set.
fn sorted(mut nbt: NbtCompound) -> NbtCompound {
    for (key, value) in &mut nbt.child_tags {
        match value {
            NbtTag::Compound(compound) => *compound = sorted(std::mem::take(compound)),
            NbtTag::List(list) => {
                for value in list.iter_mut() {
                    if let NbtTag::Compound(compound) = value {
                        *compound = sorted(std::mem::take(compound));
                    }
                }
                if &**key == "hidden_components" {
                    list.sort_by_key(ToString::to_string);
                }
            }
            _ => {}
        }
    }
    nbt
}

fn upgraded(mut nbt: NbtCompound, case: &Case) -> NbtCompound {
    update_to_current(
        case.fix_type,
        &mut nbt,
        case.version,
        &FixContext::default(),
    );
    sorted(nbt)
}

#[test]
fn upgrades_like_vanilla() {
    for case in cases() {
        let actual = upgraded(case.old.clone(), &case);
        assert_eq!(actual, case.expected, "{} {}", case.version, case.old);
    }
}

#[test]
fn data_comes_back_from_clients() {
    for case in cases() {
        let mut old = case.expected.clone();
        to_client(case.fix_type, &mut old, case.version);
        let mut actual = old.clone();
        from_client(case.fix_type, &mut actual, case.version);
        assert_eq!(sorted(actual), case.expected, "{} {old}", case.version);
    }
}
