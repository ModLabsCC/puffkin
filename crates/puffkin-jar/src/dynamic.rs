//! Writes out what Java makes at runtime for lambdas, joined strings, records and patterns.
//!
//! Each such place in the code becomes a call of a static method in a class of its own.

use std::sync::Arc;

use crate::{
    Refusal,
    bytecode::{Body, Compare, Condition, Insn, Math, Stack},
    class::{
        Class, Code, Dynamic, Field, HandleKind, Loadable, Member, Method, Result, STATIC, broken,
    },
    program::{ClassId, Program},
    types::{Kind, Signature, class_of_desc, desc_of_class},
};

const MAKE: &str = "make";
const SERIALIZABLE: i32 = 1;
const MARKERS: i32 = 2;
const BRIDGES: i32 = 4;

pub fn member(class: &str, name: &str, desc: &str) -> Member {
    Member {
        class: class.into(),
        name: name.into(),
        desc: desc.into(),
    }
}

pub fn method(access: u16, name: &str, desc: &str, insns: Vec<Insn>) -> Method {
    Method {
        access,
        name: name.into(),
        desc: desc.into(),
        code: Some(Code::Ready(Body {
            insns,
            handlers: Vec::new(),
        })),
        event_handler: None,
    }
}

fn text(text: &str) -> Insn {
    Insn::Const(Loadable::Text(text.into()))
}

const fn int(value: i32) -> Insn {
    Insn::Const(Loadable::Int(value))
}

/// The static method that does what `site` asks for.
pub fn expand(program: &mut Program<'_>, caller: ClassId, site: &Dynamic) -> Result<Member> {
    let bootstrap = (&*site.bootstrap.class, &*site.bootstrap.name);
    let name: Arc<str> = {
        program.made += 1;
        let caller = program.info(caller).name();
        format!("{caller}$$Made{}", program.made).into()
    };
    let mut class = Class::made(name.clone(), "java/lang/Object".into(), Vec::new());
    let insns = match bootstrap {
        ("java/lang/invoke/StringConcatFactory", "makeConcatWithConstants") => {
            let Some(Loadable::Text(recipe)) = site.arguments.first() else {
                return Err(broken());
            };
            concat(site, recipe, &site.arguments[1..])?
        }
        ("java/lang/invoke/StringConcatFactory", "makeConcat") => {
            let count = Signature::parse(&site.desc)?.parameters.len();
            concat(site, &"\u{1}".repeat(count), &[])?
        }
        ("java/lang/invoke/LambdaMetafactory", "metafactory" | "altMetafactory") => {
            lambda(&mut class, site)?
        }
        ("java/lang/runtime/ObjectMethods", "bootstrap") => record(site)?,
        ("java/lang/runtime/SwitchBootstraps", "typeSwitch" | "enumSwitch") => pattern(site)?,
        (class, name) => {
            return Err(Refusal::new(format!("{}.{name}", class.replace('/', "."))));
        }
    };
    class.methods.push(method(STATIC, MAKE, &site.desc, insns));
    let id = program.add(class, true)?;
    // Its objects are created by the method itself
    debug_assert!(program.info(id).known);
    Ok(member(&name, MAKE, &site.desc))
}

/// Loads for all parameters, with their types.
fn loads(parameters: &[Arc<str>], first: u16) -> Result<Vec<(Insn, Arc<str>)>> {
    let mut place = first;
    let mut found = Vec::new();
    for desc in parameters {
        let kind = Kind::of(desc).ok_or_else(|| broken())?;
        found.push((Insn::Load(kind, place), desc.clone()));
        place += 1 + u16::from(kind.is_wide());
    }
    Ok(found)
}

const BUILDER: &str = "java/lang/StringBuilder";

fn append(insns: &mut Vec<Insn>, value: Insn, desc: &str) {
    let desc = match desc {
        "B" | "S" => "I",
        "Ljava/lang/String;" | "I" | "J" | "F" | "D" | "C" | "Z" => desc,
        _ => "Ljava/lang/Object;",
    };
    insns.push(value);
    let desc = format!("({desc})L{BUILDER};");
    insns.push(Insn::InvokeVirtual(member(BUILDER, "append", &desc)));
}

fn start_text(insns: &mut Vec<Insn>) {
    insns.extend([
        Insn::New(BUILDER.into()),
        Insn::Stack(Stack::Dup),
        Insn::InvokeSpecial(member(BUILDER, "<init>", "()V")),
    ]);
}

fn end_text(insns: &mut Vec<Insn>) {
    insns.extend([
        Insn::InvokeVirtual(member(BUILDER, "toString", "()Ljava/lang/String;")),
        Insn::Return(Some(Kind::Ref)),
    ]);
}

fn concat(site: &Dynamic, recipe: &str, constants: &[Loadable]) -> Result<Vec<Insn>> {
    let parameters = Signature::parse(&site.desc)?.parameters;
    let mut values = loads(&parameters, 0)?.into_iter();
    let mut constants = constants.iter();
    let mut insns = Vec::new();
    start_text(&mut insns);
    let mut plain = String::new();
    for part in recipe.chars() {
        if !matches!(part, '\u{1}' | '\u{2}') {
            plain.push(part);
            continue;
        }
        if part == '\u{2}' {
            match constants.next() {
                Some(Loadable::Text(constant)) => plain.push_str(constant),
                _ => return Err(Refusal::new("an unusual constant in a text")),
            }
            continue;
        }
        if !plain.is_empty() {
            append(&mut insns, text(&plain), "Ljava/lang/String;");
            plain.clear();
        }
        let (value, desc) = values.next().ok_or_else(|| broken())?;
        append(&mut insns, value, &desc);
    }
    if !plain.is_empty() {
        append(&mut insns, text(&plain), "Ljava/lang/String;");
    }
    end_text(&mut insns);
    Ok(insns)
}

/// The class that boxes a primitive type, and the method that gives the value back.
const fn boxed(desc: &str) -> Option<(&'static str, &'static str)> {
    Some(match desc.as_bytes() {
        b"I" => ("java/lang/Integer", "intValue"),
        b"J" => ("java/lang/Long", "longValue"),
        b"F" => ("java/lang/Float", "floatValue"),
        b"D" => ("java/lang/Double", "doubleValue"),
        b"Z" => ("java/lang/Boolean", "booleanValue"),
        b"C" => ("java/lang/Character", "charValue"),
        b"B" => ("java/lang/Byte", "byteValue"),
        b"S" => ("java/lang/Short", "shortValue"),
        _ => return None,
    })
}

fn unboxed(class: &str) -> Option<&'static str> {
    let types = ["I", "J", "F", "D", "Z", "C", "B", "S"];
    types
        .into_iter()
        .find(|desc| boxed(desc).is_some_and(|(name, _)| name == class))
}

/// Turns the value on the stack from one type into another, as calls of lambdas do.
fn adapt(insns: &mut Vec<Insn>, from: &str, to: &str) -> Result<()> {
    if from == to {
        return Ok(());
    }
    match (boxed(from), boxed(to)) {
        (Some(_), Some(_)) => {
            let kinds = Kind::of(from).zip(Kind::of(to)).ok_or_else(|| broken())?;
            if kinds.0 != kinds.1 {
                insns.push(Insn::Convert(kinds.0, kinds.1));
            }
        }
        (Some((class, _)), None) => {
            let desc = format!("({from})L{class};");
            insns.push(Insn::InvokeStatic(member(class, "valueOf", &desc)));
        }
        (None, Some((wanted, _))) => {
            let class = class_of_desc(from);
            let own = unboxed(class);
            let class = if own.is_some() { class } else { wanted };
            if own.is_none() {
                insns.push(Insn::CheckCast(class.into()));
            }
            let value = own.unwrap_or(to);
            let (_, name) = boxed(value).ok_or_else(|| broken())?;
            insns.push(Insn::InvokeVirtual(member(
                class,
                name,
                &format!("(){value}"),
            )));
            adapt(insns, value, to)?;
        }
        (None, None) => {
            if to != "Ljava/lang/Object;" {
                insns.push(Insn::CheckCast(class_of_desc(to).into()));
            }
        }
    }
    Ok(())
}

fn lambda(class: &mut Class, site: &Dynamic) -> Result<Vec<Insn>> {
    let made = Signature::parse(&site.desc)?;
    let interface = made.result.clone().ok_or_else(|| broken())?;
    class.interfaces.push(class_of_desc(&interface).into());
    let [
        Loadable::MethodType(erased),
        Loadable::Handle(kind, target),
        Loadable::MethodType(exact),
        rest @ ..,
    ] = &site.arguments[..]
    else {
        return Err(broken());
    };
    let mut descs = vec![erased.clone()];
    let mut rest = rest.iter();
    let number = |value: Option<&Loadable>| match value {
        Some(Loadable::Int(value)) => Ok(*value),
        _ => Err(broken()),
    };
    let flags = if &*site.bootstrap.name == "altMetafactory" {
        number(rest.next())?
    } else {
        0
    };
    if flags & SERIALIZABLE != 0 {
        return Err(Refusal::new("a lambda that can be saved"));
    }
    if flags & MARKERS != 0 {
        for _ in 0..number(rest.next())? {
            match rest.next() {
                Some(Loadable::Class(name)) => class.interfaces.push(name.clone()),
                _ => return Err(broken()),
            }
        }
    }
    if flags & BRIDGES != 0 {
        for _ in 0..number(rest.next())? {
            match rest.next() {
                Some(Loadable::MethodType(desc)) if !descs.contains(desc) => {
                    descs.push(desc.clone());
                }
                Some(Loadable::MethodType(_)) => {}
                _ => return Err(broken()),
            }
        }
    }
    let captured = &made.parameters;
    for (index, desc) in captured.iter().enumerate() {
        class.fields.push(Field {
            access: 0,
            name: format!("c{index}").into(),
            desc: desc.clone(),
            constant: None,
        });
    }
    for desc in &descs {
        let insns = lambda_body(&class.name, captured, desc, *kind, target, exact)?;
        class.methods.push(method(0, &site.name, desc, insns));
    }
    let name = class.name.clone();
    if captured.is_empty() {
        // Java makes one object for all uses of this place
        let one = member(&name, "one", &interface);
        class.fields.push(Field {
            access: STATIC,
            name: one.name.clone(),
            desc: one.desc.clone(),
            constant: None,
        });
        return Ok(vec![
            Insn::GetStatic(one.clone()),
            Insn::Branch(Compare::RefNull, Condition::Ne, 4),
            Insn::New(name),
            Insn::PutStatic(one.clone()),
            Insn::GetStatic(one),
            Insn::Return(Some(Kind::Ref)),
        ]);
    }
    let mut insns = vec![Insn::New(name.clone())];
    for (index, (load, desc)) in loads(captured, 0)?.into_iter().enumerate() {
        insns.extend([
            Insn::Stack(Stack::Dup),
            load,
            Insn::PutField(member(&name, &format!("c{index}"), &desc)),
        ]);
    }
    insns.push(Insn::Return(Some(Kind::Ref)));
    Ok(insns)
}

fn lambda_body(
    class: &str,
    captured: &[Arc<str>],
    desc: &str,
    kind: HandleKind,
    target: &Member,
    exact: &str,
) -> Result<Vec<Insn>> {
    let own = Signature::parse(desc)?;
    let exact = Signature::parse(exact)?;
    let wanted = Signature::parse(&target.desc)?;
    let mut parameters = wanted.parameters.clone();
    if matches!(kind, HandleKind::Virtual | HandleKind::Special) {
        parameters.insert(0, desc_of_class(&target.class));
    }
    let mut parameters = parameters.into_iter();
    let mut insns = Vec::new();
    if kind == HandleKind::New {
        insns.extend([Insn::New(target.class.clone()), Insn::Stack(Stack::Dup)]);
    }
    for (index, desc) in captured.iter().enumerate() {
        parameters.next().ok_or_else(|| broken())?;
        insns.extend([
            Insn::Load(Kind::Ref, 0),
            Insn::GetField(member(class, &format!("c{index}"), desc)),
        ]);
    }
    let arguments = loads(&own.parameters, 1)?;
    if arguments.len() != exact.parameters.len() {
        return Err(broken());
    }
    for ((load, desc), exact) in arguments.into_iter().zip(&exact.parameters) {
        insns.push(load);
        adapt(&mut insns, &desc, exact)?;
        let wanted = parameters.next().ok_or_else(|| broken())?;
        // What the compiler checked needs no second cast
        if Kind::of(exact) != Some(Kind::Ref) || Kind::of(&wanted) != Some(Kind::Ref) {
            adapt(&mut insns, exact, &wanted)?;
        }
    }
    let mut result = wanted.result;
    insns.push(match kind {
        HandleKind::Static => Insn::InvokeStatic(target.clone()),
        HandleKind::Virtual => Insn::InvokeVirtual(target.clone()),
        HandleKind::Special => Insn::InvokeSpecial(target.clone()),
        HandleKind::New => {
            result = Some(desc_of_class(&target.class));
            Insn::InvokeSpecial(target.clone())
        }
        HandleKind::Field => return Err(Refusal::new("a handle of a field")),
    });
    match (&own.result, &result) {
        (None, None) => insns.push(Insn::Return(None)),
        (None, Some(result)) => {
            let is_wide = Kind::of(result).is_some_and(Kind::is_wide);
            insns.push(Insn::Stack(if is_wide { Stack::Pop2 } else { Stack::Pop }));
            insns.push(Insn::Return(None));
        }
        (Some(own), Some(result)) => {
            if Kind::of(own) != Some(Kind::Ref) || Kind::of(result) != Some(Kind::Ref) {
                adapt(&mut insns, result, own)?;
            }
            insns.push(Insn::Return(Kind::of(own)));
        }
        (Some(_), None) => return Err(broken()),
    }
    Ok(insns)
}

/// `toString`, `hashCode` or `equals` of a record.
fn record(site: &Dynamic) -> Result<Vec<Insn>> {
    let [Loadable::Class(class), Loadable::Text(names), getters @ ..] = &site.arguments[..] else {
        return Err(broken());
    };
    let mut fields = Vec::new();
    for getter in getters {
        match getter {
            Loadable::Handle(HandleKind::Field, field) => fields.push(field),
            _ => return Err(broken()),
        }
    }
    let mut insns = Vec::new();
    match &*site.name {
        "toString" => {
            // A record inside a method has a number before its name
            let simple = class.rsplit(['/', '$']).next().unwrap_or(class);
            let simple = simple.trim_start_matches(|letter: char| letter.is_ascii_digit());
            start_text(&mut insns);
            let string = "Ljava/lang/String;";
            append(&mut insns, text(&format!("{simple}[")), string);
            for (index, (field, name)) in fields.iter().zip(names.split(';')).enumerate() {
                let comma = if index == 0 { "" } else { ", " };
                append(&mut insns, text(&format!("{comma}{name}=")), string);
                insns.push(Insn::Load(Kind::Ref, 0));
                append(&mut insns, Insn::GetField((*field).clone()), &field.desc);
            }
            append(&mut insns, text("]"), string);
            end_text(&mut insns);
        }
        "hashCode" => {
            insns.push(int(0));
            for field in fields {
                insns.extend([
                    int(31),
                    Insn::Math(Math::Mul, Kind::Int),
                    Insn::Load(Kind::Ref, 0),
                    Insn::GetField(field.clone()),
                ]);
                let (class, desc) = match boxed(&field.desc) {
                    Some((class, _)) => (class, format!("({})I", field.desc)),
                    None => ("java/util/Objects", "(Ljava/lang/Object;)I".to_owned()),
                };
                insns.push(Insn::InvokeStatic(member(class, "hashCode", &desc)));
                insns.push(Insn::Math(Math::Add, Kind::Int));
            }
            insns.push(Insn::Return(Some(Kind::Int)));
        }
        "equals" => {
            // The end, which returns false, is known once all fields are in
            const END: usize = usize::MAX;
            insns.extend([
                Insn::Load(Kind::Ref, 1),
                Insn::InstanceOf(class.clone()),
                Insn::Branch(Compare::IntZero, Condition::Eq, END),
            ]);
            for field in fields {
                for side in 0..2 {
                    insns.push(Insn::Load(Kind::Ref, side));
                    if side == 1 {
                        insns.push(Insn::CheckCast(class.clone()));
                    }
                    insns.push(Insn::GetField(field.clone()));
                }
                let (class, name, desc, condition) = match &*field.desc {
                    "F" => ("java/lang/Float", "compare", "(FF)I", Condition::Ne),
                    "D" => ("java/lang/Double", "compare", "(DD)I", Condition::Ne),
                    "J" => ("java/lang/Long", "compare", "(JJ)I", Condition::Ne),
                    desc if boxed(desc).is_some() => {
                        insns.push(Insn::Branch(Compare::Ints, Condition::Ne, END));
                        continue;
                    }
                    _ => (
                        "java/util/Objects",
                        "equals",
                        "(Ljava/lang/Object;Ljava/lang/Object;)Z",
                        Condition::Eq,
                    ),
                };
                insns.push(Insn::InvokeStatic(member(class, name, desc)));
                insns.push(Insn::Branch(Compare::IntZero, condition, END));
            }
            insns.extend([int(1), Insn::Return(Some(Kind::Int))]);
            let end = insns.len();
            for insn in &mut insns {
                if let Insn::Branch(_, _, to) = insn {
                    *to = end;
                }
            }
            insns.extend([int(0), Insn::Return(Some(Kind::Int))]);
        }
        _ => return Err(broken()),
    }
    Ok(insns)
}

/// Finds the first label from a place on that fits a value: -1 for null, their count for none.
fn pattern(site: &Dynamic) -> Result<Vec<Insn>> {
    let is_enum = &*site.bootstrap.name == "enumSwitch";
    let value = || Insn::Load(Kind::Ref, 0);
    let equals = |class| Insn::InvokeVirtual(member(class, "equals", "(Ljava/lang/Object;)Z"));
    let mut insns = vec![
        value(),
        Insn::Branch(Compare::RefNull, Condition::Ne, 4),
        int(-1),
        Insn::Return(Some(Kind::Int)),
    ];
    for (index, label) in site.arguments.iter().enumerate() {
        let index = index as i32;
        let mut test = vec![Insn::Load(Kind::Int, 1), int(index)];
        let mut exits = vec![test.len()];
        test.push(Insn::Branch(Compare::Ints, Condition::Gt, 0));
        match label {
            Loadable::Class(class) => {
                test.extend([value(), Insn::InstanceOf(class.clone())]);
            }
            Loadable::Text(name) if is_enum => test.extend([
                text(name),
                value(),
                Insn::CheckCast("java/lang/Enum".into()),
                Insn::InvokeVirtual(member("java/lang/Enum", "name", "()Ljava/lang/String;")),
                equals("java/lang/String"),
            ]),
            Loadable::Text(name) => test.extend([text(name), value(), equals("java/lang/String")]),
            Loadable::Int(number) => test.extend([
                int(*number),
                value(),
                Insn::InvokeStatic(member("puffkin/Vm", "isNumber", "(ILjava/lang/Object;)Z")),
            ]),
            _ => return Err(Refusal::new("an unusual switch")),
        }
        exits.push(test.len());
        test.push(Insn::Branch(Compare::IntZero, Condition::Eq, 0));
        test.extend([int(index), Insn::Return(Some(Kind::Int))]);
        let next = insns.len() + test.len();
        for exit in exits {
            if let Insn::Branch(_, _, to) = &mut test[exit] {
                *to = next;
            }
        }
        insns.extend(test);
    }
    let count = site.arguments.len() as i32;
    insns.extend([int(count), Insn::Return(Some(Kind::Int))]);
    Ok(insns)
}
