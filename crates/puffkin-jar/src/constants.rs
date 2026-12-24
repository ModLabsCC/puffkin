//! Makes the constants of the library's largest enums in a loop.
//!
//! What javac writes for them is code for each constant, which is slow to compile.

use std::{collections::HashMap, sync::Arc};

use crate::{
    bytecode::{Body, Compare, Condition, Insn, Stack},
    class::{Class, Loadable, Member},
    types::{Element, Kind},
};

const FEWEST: usize = 256;
const NAMES: &str = "puffkin/Names";

/// The place of each constant in the array with all of them.
pub type Places = HashMap<Arc<str>, i32>;

/// The array with the constants of an enum.
pub fn values(class: &str) -> Member {
    Member {
        class: class.into(),
        name: "$VALUES".into(),
        desc: format!("[L{class};").into(),
    }
}

/// Replaces the initializer of an enum that only makes its constants.
pub fn shorten(class: &Class, body: &mut Body) -> Option<Places> {
    let (rest, made) = (body.insns.len() % 6, body.insns.len() / 6);
    if rest != 3 || made < FEWEST || !body.handlers.is_empty() {
        return None;
    }
    let desc = format!("L{};", class.name);
    let is_own = |member: &Member| member.class == class.name;
    let (mut places, mut names, mut make) = (Places::new(), String::new(), None);
    for (index, insns) in body.insns.as_chunks().0.iter().enumerate() {
        let [
            Insn::New(new),
            Insn::Stack(Stack::Dup),
            Insn::Const(Loadable::Text(name)),
            Insn::Const(Loadable::Int(place)),
            Insn::InvokeSpecial(init),
            Insn::PutStatic(field),
        ] = insns
        else {
            return None;
        };
        let is_plain = *new == class.name
            && usize::try_from(*place) == Ok(index)
            && is_own(init)
            && &*init.desc == "(Ljava/lang/String;I)V"
            && is_own(field)
            && field.name == *name
            && *field.desc == *desc;
        if !is_plain {
            return None;
        }
        places.insert(name.clone(), *place);
        names.push_str(name);
        names.push('\0');
        make = Some(init.clone());
    }
    let values = values(&class.name);
    let [
        Insn::InvokeStatic(all),
        Insn::PutStatic(field),
        Insn::Return(None),
    ] = &body.insns[made * 6..]
    else {
        return None;
    };
    if !is_own(all) || &*all.name != "$values" || *field != values {
        return None;
    }

    let split = Member {
        class: NAMES.into(),
        name: "split".into(),
        desc: "(Ljava/lang/String;)[Ljava/lang/String;".into(),
    };
    let (all_names, array, place) = (0, 1, 2);
    let (start, end) = (9, 25);
    body.insns = vec![
        Insn::Const(Loadable::Text(names.into())),
        Insn::InvokeStatic(split),
        Insn::Store(Kind::Ref, all_names),
        Insn::Load(Kind::Ref, all_names),
        Insn::ArrayLength,
        Insn::NewArray(values.desc.clone(), 1),
        Insn::Store(Kind::Ref, array),
        Insn::Const(Loadable::Int(0)),
        Insn::Store(Kind::Int, place),
        Insn::Load(Kind::Int, place),
        Insn::Load(Kind::Ref, all_names),
        Insn::ArrayLength,
        Insn::Branch(Compare::Ints, Condition::Ge, end),
        Insn::Load(Kind::Ref, array),
        Insn::Load(Kind::Int, place),
        Insn::New(class.name.clone()),
        Insn::Stack(Stack::Dup),
        Insn::Load(Kind::Ref, all_names),
        Insn::Load(Kind::Int, place),
        Insn::ArrayLoad(Element::Ref),
        Insn::Load(Kind::Int, place),
        Insn::InvokeSpecial(make?),
        Insn::ArrayStore(Element::Ref),
        Insn::Increment(place, 1),
        Insn::Goto(start),
        Insn::Load(Kind::Ref, array),
        Insn::PutStatic(values),
        Insn::Return(None),
    ];
    Some(places)
}
