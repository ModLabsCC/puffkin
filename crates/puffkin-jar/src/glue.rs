//! Writes the code between converted methods and the plugin interface.
//!
//! Values cross in the way the component model defines: numbers and handles as they are, and
//! everything else through memory that `puffkin/Memory` hands out for the time of a call.

use std::sync::Arc;

use wasm_encoder::{
    BlockType, Catch, Function, HeapType, Instruction as W, MemArg, MemArgTarget, RefType, ValType,
};
use wit_parser::{Function as WitFunction, Type};

use crate::{
    Refusal,
    class::{Member, Result, broken},
    function::Builder,
    module::{Aux, FunctionType, Module, OBJECT_TYPE, TAG, raw_type, reference, value_type},
    program::{MethodId, Program},
    types::{Element, Kind, class_of_desc},
    wit::{Export, Form, Interface, Native, Number, Shape, Sum},
};

/// Hands out memory and moves texts.
pub const MEMORY: &str = "puffkin/Memory";
const MEMORY_METHODS: [(&str, &str); 7] = [
    ("enter", "()V"),
    ("leave", "()V"),
    ("lifted", "()V"),
    ("reserve", "(II)I"),
    ("write", "(Ljava/lang/String;)I"),
    ("read", "(II)Ljava/lang/String;"),
    ("reallocate", "(IIII)I"),
];
/// Knows the handles to give back after a call.
pub const SCOPE: &str = "puffkin/Scope";
const SCOPE_METHODS: [(&str, &str); 4] = [
    ("enter", "()V"),
    ("exit", "()V"),
    ("own", "(II)I"),
    ("give", "(II)I"),
];
/// Longer lists of parameters are passed in memory.
const MAX_PARAMETERS: usize = 16;

fn field(class: &str, name: &str, desc: &str) -> Member {
    Member {
        class: class.into(),
        name: name.into(),
        desc: desc.into(),
    }
}

/// The method that gives the number in an object, and the one that makes the object.
fn box_methods(class: &str, desc: &str) -> [(String, String); 2] {
    let name = match desc {
        "Z" => "booleanValue",
        "J" => "longValue",
        "F" => "floatValue",
        "D" => "doubleValue",
        _ => "intValue",
    };
    [
        (name.to_owned(), format!("(){desc}")),
        ("valueOf".to_owned(), format!("({desc})L{class};")),
    ]
}

/// Marks what the code of a native method needs.
pub fn reach_native(program: &mut Program<'_>, class: &str, name: &str, desc: &str) -> Result<()> {
    let interface = program.interface.ok_or_else(|| broken())?;
    if let Native::Function(function) = interface.native(class, name, desc)? {
        reach_function(program, interface, function, false)?;
    }
    Ok(())
}

pub fn reach_function(
    program: &mut Program<'_>,
    interface: &Interface,
    function: &WitFunction,
    is_export: bool,
) -> Result<()> {
    for (name, desc) in MEMORY_METHODS {
        program.reach_member(MEMORY, name, desc)?;
    }
    for (name, desc) in SCOPE_METHODS {
        program.reach_member(SCOPE, name, desc)?;
    }
    for parameter in &function.params {
        reach_type(program, interface, &parameter.ty, is_export)?;
    }
    if let Some(result) = &function.result {
        reach_type(program, interface, result, !is_export)?;
    }
    Ok(())
}

/// Marks the classes for a type, whose objects the code makes when they come from the server.
fn reach_type(
    program: &mut Program<'_>,
    interface: &Interface,
    ty: &Type,
    is_made: bool,
) -> Result<()> {
    let desc = interface.desc(ty)?;
    let fields = match interface.shape(ty)? {
        Shape::Bool | Shape::Number(_) | Shape::Text => return Ok(()),
        Shape::Handle { resource, .. } => {
            if !program.resources.contains(&resource) {
                program.resources.push(resource);
            }
            return Ok(());
        }
        Shape::List(element) => {
            let class = program.class(&desc)?;
            if is_made {
                program.create(class)?;
            }
            return reach_type(program, interface, &element, is_made);
        }
        Shape::Fields(fields) => fields,
        Shape::Sum(sum) => match sum.form {
            Form::Success => return Ok(()),
            Form::Present(case) => {
                if let Some((class, desc)) = interface.boxed(&sum, case)? {
                    for (name, desc) in box_methods(class, desc) {
                        program.reach_member(class, &name, &desc)?;
                    }
                    let class = program.class(class)?;
                    program.initialize(class)?;
                }
                return reach_type(program, interface, &sum.value(case)?, is_made);
            }
            Form::Class => {
                program.field(&field(class_of_desc(&desc), "tag", "I"))?;
                let cases = sum.cases.into_iter();
                cases.filter_map(|(name, ty)| Some((name, ty?))).collect()
            }
        },
    };
    let class = program.class(class_of_desc(&desc))?;
    if is_made {
        program.create(class)?;
    }
    for (name, ty) in fields {
        let member = field(class_of_desc(&desc), &name, &interface.desc(&ty)?);
        program.field(&member)?;
        reach_type(program, interface, &ty, is_made)?;
    }
    Ok(())
}

/// The WebAssembly values a type becomes.
fn flat(interface: &Interface, ty: &Type) -> Result<Vec<ValType>> {
    let int = ValType::I32;
    Ok(match interface.shape(ty)? {
        Shape::Bool | Shape::Handle { .. } => vec![int],
        Shape::Number(number) => vec![value_type(number.kind)],
        Shape::Text | Shape::List(_) => vec![int, int],
        Shape::Fields(fields) => {
            let mut all = Vec::new();
            for (_, ty) in fields {
                all.extend(flat(interface, &ty)?);
            }
            all
        }
        Shape::Sum(sum) => {
            let mut all = vec![int];
            for ty in sum.cases.iter().filter_map(|(_, ty)| ty.as_ref()) {
                for (index, kind) in flat(interface, ty)?.into_iter().enumerate() {
                    match all.get_mut(index + 1) {
                        Some(known) => *known = join(*known, kind),
                        None => all.push(kind),
                    }
                }
            }
            all
        }
    })
}

/// The type that holds values of both.
fn join(a: ValType, b: ValType) -> ValType {
    match (a, b) {
        _ if a == b => a,
        (ValType::I32, ValType::F32) | (ValType::F32, ValType::I32) => ValType::I32,
        _ => ValType::I64,
    }
}

/// Turns the value on the stack into one of a type that holds it.
fn widen(from: ValType, to: ValType) -> Vec<W<'static>> {
    match (from, to) {
        (ValType::F32, ValType::I32) => vec![W::I32ReinterpretF32],
        (ValType::F32, ValType::I64) => vec![W::I32ReinterpretF32, W::I64ExtendI32U],
        (ValType::I32, ValType::I64) => vec![W::I64ExtendI32U],
        (ValType::F64, ValType::I64) => vec![W::I64ReinterpretF64],
        _ => vec![],
    }
}

/// The reverse of [`widen`].
fn narrow(from: ValType, to: ValType) -> Vec<W<'static>> {
    match (from, to) {
        (ValType::I32, ValType::F32) => vec![W::F32ReinterpretI32],
        (ValType::I64, ValType::F32) => vec![W::I32WrapI64, W::F32ReinterpretI32],
        (ValType::I64, ValType::I32) => vec![W::I32WrapI64],
        (ValType::I64, ValType::F64) => vec![W::F64ReinterpretI64],
        _ => vec![],
    }
}

fn parameters(interface: &Interface, function: &WitFunction) -> Result<Vec<ValType>> {
    let mut all = Vec::new();
    for parameter in &function.params {
        all.extend(flat(interface, &parameter.ty)?);
    }
    Ok(all)
}

fn results(interface: &Interface, function: &WitFunction) -> Result<Vec<ValType>> {
    let result = function.result.as_ref();
    result.map_or(Ok(vec![]), |result| flat(interface, result))
}

fn in_memory(values: Vec<ValType>, most: usize) -> Vec<ValType> {
    if values.len() > most {
        vec![ValType::I32]
    } else {
        values
    }
}

/// The type of an imported function.
pub fn import_type(interface: &Interface, function: &WitFunction) -> Result<FunctionType> {
    let mut parameters = in_memory(parameters(interface, function)?, MAX_PARAMETERS);
    let mut results = results(interface, function)?;
    if results.len() > 1 {
        parameters.push(ValType::I32);
        results.clear();
    }
    Ok((parameters, results))
}

/// The type of an exported function, and that of the one that takes its result.
pub fn export_types(
    interface: &Interface,
    export: &Export<'_>,
) -> Result<(FunctionType, Option<FunctionType>)> {
    let parameters = in_memory(parameters(interface, export.function)?, MAX_PARAMETERS);
    let results = results(interface, export.function)?;
    Ok(if export.function.kind.is_async() {
        let taken = in_memory(results, MAX_PARAMETERS);
        ((parameters, vec![]), Some((taken, vec![])))
    } else {
        ((parameters, in_memory(results, 1)), None)
    })
}

fn memory_place(offset: u32, bytes: u32) -> MemArg {
    MemArg {
        offset: offset.into(),
        align: bytes.trailing_zeros(),
        target: MemArgTarget::Memory(0),
        ordering: None,
    }
}

fn load_number(number: Number, offset: u32) -> W<'static> {
    let place = memory_place(offset, number.bytes);
    match (number.kind, number.bytes, number.is_signed) {
        (Kind::Float, ..) => W::F32Load(place),
        (Kind::Double, ..) => W::F64Load(place),
        (Kind::Long, ..) => W::I64Load(place),
        (_, 1, false) => W::I32Load8U(place),
        (_, 1, true) => W::I32Load8S(place),
        (_, 2, false) => W::I32Load16U(place),
        (_, 2, true) => W::I32Load16S(place),
        _ => W::I32Load(place),
    }
}

fn store_number(number: Number, offset: u32) -> W<'static> {
    let place = memory_place(offset, number.bytes);
    match (number.kind, number.bytes) {
        (Kind::Float, _) => W::F32Store(place),
        (Kind::Double, _) => W::F64Store(place),
        (Kind::Long, _) => W::I64Store(place),
        (_, 1) => W::I32Store8(place),
        (_, 2) => W::I32Store16(place),
        _ => W::I32Store(place),
    }
}

const fn int(bytes: u32) -> Number {
    Number {
        bytes,
        is_signed: false,
        kind: Kind::Int,
    }
}

struct Glue<'b, 'm, 'p> {
    builder: &'b mut Builder<'m, 'p>,
    interface: &'p Interface,
}

impl Glue<'_, '_, '_> {
    fn put(&mut self, insns: impl IntoIterator<Item = W<'static>>) {
        self.builder.put(insns);
    }

    fn call(&mut self, class: &str, name: &str) -> Result<()> {
        let function = self.builder.module.method_of(class, name)?;
        self.put([W::Call(function)]);
        Ok(())
    }

    /// A local for a value of a Java type.
    fn local(&mut self, desc: &str) -> Result<u32> {
        let kind = Kind::of(desc).ok_or_else(|| broken())?;
        Ok(self.builder.local(value_type(kind)))
    }

    /// Puts a field of the object in `object` in a new local.
    fn get(&mut self, object: u32, class: &str, name: &str, desc: &str) -> Result<u32> {
        let value = self.local(desc)?;
        self.put([W::LocalGet(object)]);
        self.builder.get_field(&field(class, name, desc))?;
        self.put([W::LocalSet(value)]);
        Ok(value)
    }

    fn set(&mut self, object: u32, class: &str, name: &str, desc: &str, value: u32) -> Result<()> {
        let (class, field, _) = self.builder.module.field(&field(class, name, desc))?;
        self.put([
            W::LocalGet(object),
            W::RefCastNonNull(HeapType::Concrete(class)),
            W::LocalGet(value),
            W::StructSet {
                struct_type_index: class,
                field_index: field,
            },
        ]);
        Ok(())
    }

    /// Runs `write` when the int in `value` is `number`.
    fn when(
        &mut self,
        value: u32,
        number: usize,
        write: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        self.put([W::LocalGet(value), W::I32Const(number as i32), W::I32Eq]);
        self.builder.open_if();
        write(self)?;
        self.builder.close();
        Ok(())
    }

    /// Pushes the handle in `value`, which the server owns from now on when `is_owned`.
    fn give(&mut self, ty: &Type, value: u32) -> Result<()> {
        self.put([W::LocalGet(value)]);
        if let Shape::Handle {
            resource,
            is_owned: true,
        } = self.interface.shape(ty)?
        {
            let resources = &self.builder.module.program.resources;
            let kind = resources.iter().position(|known| *known == resource);
            self.put([W::I32Const(kind.ok_or_else(|| broken())? as i32)]);
            self.call(SCOPE, "give")?;
        }
        Ok(())
    }

    /// Notes the handle on the stack, and leaves it there.
    fn own(&mut self, ty: &Type) -> Result<()> {
        if let Shape::Handle { resource, .. } = self.interface.shape(ty)? {
            let resources = &self.builder.module.program.resources;
            let kind = resources.iter().position(|known| *known == resource);
            self.put([W::I32Const(kind.ok_or_else(|| broken())? as i32)]);
            self.call(SCOPE, "own")?;
        }
        Ok(())
    }

    /// Gives the case a value is, and the value in it, by case.
    fn take_apart(&mut self, ty: &Type, sum: &Sum, value: u32) -> Result<u32> {
        let tag = self.builder.local(ValType::I32);
        match sum.form {
            Form::Success => self.put([W::LocalGet(value), W::I32Eqz]),
            Form::Present(case) => {
                self.put([W::LocalGet(value)]);
                if self.interface.desc(ty)? == "I" {
                    self.put([W::I32Eqz]);
                } else {
                    self.put([W::RefIsNull]);
                }
                if case == 1 {
                    self.put([W::I32Eqz]);
                }
            }
            Form::Class => {
                self.builder.check_object(value)?;
                let desc = self.interface.desc(ty)?;
                let known = self.get(value, class_of_desc(&desc), "tag", "I")?;
                self.put([W::LocalGet(known)]);
            }
        }
        self.put([W::LocalSet(tag)]);
        Ok(tag)
    }

    /// Puts the value of a case in a local.
    fn value_of(&mut self, ty: &Type, sum: &Sum, case: usize, value: u32) -> Result<u32> {
        if sum.form == Form::Class {
            let class = self.interface.desc(ty)?;
            let desc = self.interface.desc(&sum.value(case)?)?;
            return self.get(value, class_of_desc(&class), &sum.cases[case].0, &desc);
        }
        let Some((class, desc)) = self.interface.boxed(sum, case)? else {
            return Ok(value);
        };
        let number = self.local(desc)?;
        self.put([W::LocalGet(value)]);
        self.call(class, &box_methods(class, desc)[0].0)?;
        self.put([W::LocalSet(number)]);
        Ok(number)
    }

    /// Makes the Java value of a case into `made`, from what `write` pushes.
    fn make_case(
        &mut self,
        ty: &Type,
        sum: &Sum,
        case: usize,
        made: u32,
        write: impl FnOnce(&mut Self, &Type) -> Result<()>,
    ) -> Result<()> {
        let payload = sum.cases[case].1;
        match sum.form {
            Form::Success => self.put([W::I32Const(i32::from(case == 0)), W::LocalSet(made)]),
            Form::Present(present) => {
                if let Some(payload) = payload.filter(|_| case == present) {
                    write(self, &payload)?;
                    if let Some((class, desc)) = self.interface.boxed(sum, case)? {
                        self.call(class, &box_methods(class, desc)[1].0)?;
                    }
                    self.put([W::LocalSet(made)]);
                }
            }
            Form::Class => {
                let class = self.interface.desc(ty)?;
                let class = class_of_desc(&class);
                let id = self.builder.module.program.class(class)?;
                self.builder.new_object(id, made);
                let tag = self.builder.local(ValType::I32);
                self.put([W::I32Const(case as i32), W::LocalSet(tag)]);
                self.set(made, class, "tag", "I", tag)?;
                if let Some(payload) = payload {
                    let desc = self.interface.desc(&payload)?;
                    let value = self.local(&desc)?;
                    write(self, &payload)?;
                    self.put([W::LocalSet(value)]);
                    self.set(made, class, &sum.cases[case].0, &desc, value)?;
                }
            }
        }
        Ok(())
    }

    /// Clears a local, which matters when the code runs in a loop.
    fn clear(&mut self, desc: &str, local: u32) {
        self.put([match Kind::of(desc) {
            Some(Kind::Ref) => W::RefNull(HeapType::Concrete(OBJECT_TYPE)),
            _ => W::I32Const(0),
        }]);
        self.put([W::LocalSet(local)]);
    }

    /// Turns the Java value in a local into WebAssembly values.
    fn lower(&mut self, ty: &Type, value: u32) -> Result<Vec<u32>> {
        match self.interface.shape(ty)? {
            Shape::Bool | Shape::Number(_) => Ok(vec![value]),
            Shape::Handle { .. } => {
                let given = self.builder.local(ValType::I32);
                self.give(ty, value)?;
                self.put([W::LocalSet(given)]);
                Ok(vec![given])
            }
            Shape::Text => {
                let (at, length) = self.write_text(value)?;
                Ok(vec![at, length])
            }
            Shape::List(element) => {
                let (at, length) = self.write_list(ty, &element, value)?;
                Ok(vec![at, length])
            }
            Shape::Fields(fields) => {
                self.builder.check_object(value)?;
                let class = self.interface.desc(ty)?;
                let mut all = Vec::new();
                for (name, ty) in fields {
                    let desc = self.interface.desc(&ty)?;
                    let value = self.get(value, class_of_desc(&class), &name, &desc)?;
                    all.extend(self.lower(&ty, value)?);
                }
                Ok(all)
            }
            Shape::Sum(sum) => {
                let tag = self.take_apart(ty, &sum, value)?;
                let kinds = flat(self.interface, ty)?;
                let mut all = vec![tag];
                for kind in &kinds[1..] {
                    all.push(self.builder.local(*kind));
                }
                for (case, (_, payload)) in sum.cases.iter().enumerate() {
                    let Some(payload) = payload else { continue };
                    self.when(tag, case, |glue| {
                        let value = glue.value_of(ty, &sum, case, value)?;
                        let parts = glue.lower(payload, value)?;
                        let have = flat(glue.interface, payload)?;
                        for (index, (part, from)) in parts.into_iter().zip(have).enumerate() {
                            glue.put([W::LocalGet(part)]);
                            glue.put(widen(from, kinds[index + 1]));
                            glue.put([W::LocalSet(all[index + 1])]);
                        }
                        Ok(())
                    })?;
                }
                Ok(all)
            }
        }
    }

    /// Pushes the Java value of WebAssembly values.
    fn lift(&mut self, ty: &Type, values: &[u32]) -> Result<()> {
        match self.interface.shape(ty)? {
            Shape::Bool | Shape::Number(_) => self.put([W::LocalGet(values[0])]),
            Shape::Handle { .. } => {
                self.put([W::LocalGet(values[0])]);
                self.own(ty)?;
            }
            Shape::Text => {
                self.put([W::LocalGet(values[0]), W::LocalGet(values[1])]);
                self.call(MEMORY, "read")?;
            }
            Shape::List(element) => self.read_list(ty, &element, values[0], values[1])?,
            Shape::Fields(fields) => {
                let mut rest = values;
                self.make_fields(ty, fields, |glue, ty, _| {
                    let (first, others) = rest.split_at(flat(glue.interface, ty)?.len());
                    rest = others;
                    glue.lift(ty, first)
                })?;
            }
            Shape::Sum(sum) => {
                let kinds = flat(self.interface, ty)?;
                let desc = self.interface.desc(ty)?;
                let made = self.local(&desc)?;
                self.clear(&desc, made);
                for case in 0..sum.cases.len() {
                    self.when(values[0], case, |glue| {
                        glue.make_case(ty, &sum, case, made, |glue, payload| {
                            let mut parts = Vec::new();
                            for (index, to) in flat(glue.interface, payload)?.iter().enumerate() {
                                let part = glue.builder.local(*to);
                                glue.put([W::LocalGet(values[index + 1])]);
                                glue.put(narrow(kinds[index + 1], *to));
                                glue.put([W::LocalSet(part)]);
                                parts.push(part);
                            }
                            glue.lift(payload, &parts)
                        })
                    })?;
                }
                self.put([W::LocalGet(made)]);
            }
        }
        Ok(())
    }

    /// Makes an object from its fields, which `write` pushes, and pushes it.
    fn make_fields(
        &mut self,
        ty: &Type,
        fields: Vec<(Arc<str>, Type)>,
        mut write: impl FnMut(&mut Self, &Type, usize) -> Result<()>,
    ) -> Result<()> {
        let class = self.interface.desc(ty)?;
        let class = class_of_desc(&class);
        let id = self.builder.module.program.class(class)?;
        let made = self.builder.local(reference());
        self.builder.new_object(id, made);
        for (index, (name, ty)) in fields.into_iter().enumerate() {
            let desc = self.interface.desc(&ty)?;
            let value = self.local(&desc)?;
            write(self, &ty, index)?;
            self.put([W::LocalSet(value)]);
            self.set(made, class, &name, &desc, value)?;
        }
        self.put([W::LocalGet(made)]);
        Ok(())
    }

    /// Writes the Java value in a local to memory.
    fn store(&mut self, ty: &Type, value: u32, at: u32, offset: u32) -> Result<()> {
        match self.interface.shape(ty)? {
            Shape::Bool => self.put([
                W::LocalGet(at),
                W::LocalGet(value),
                store_number(int(1), offset),
            ]),
            Shape::Number(number) => self.put([
                W::LocalGet(at),
                W::LocalGet(value),
                store_number(number, offset),
            ]),
            Shape::Handle { .. } => {
                self.put([W::LocalGet(at)]);
                self.give(ty, value)?;
                self.put([store_number(int(4), offset)]);
            }
            Shape::Text | Shape::List(_) => {
                for (index, part) in self.lower(ty, value)?.into_iter().enumerate() {
                    self.put([
                        W::LocalGet(at),
                        W::LocalGet(part),
                        store_number(int(4), offset + index as u32 * 4),
                    ]);
                }
            }
            Shape::Fields(fields) => {
                self.builder.check_object(value)?;
                let class = self.interface.desc(ty)?;
                let offsets = self.interface.offsets(fields.iter().map(|(_, ty)| ty));
                for ((name, ty), place) in fields.iter().zip(offsets) {
                    let desc = self.interface.desc(ty)?;
                    let value = self.get(value, class_of_desc(&class), name, &desc)?;
                    self.store(ty, value, at, offset + place)?;
                }
            }
            Shape::Sum(sum) => {
                let tag = self.take_apart(ty, &sum, value)?;
                self.put([
                    W::LocalGet(at),
                    W::LocalGet(tag),
                    store_number(int(sum.tag_bytes), offset),
                ]);
                let place = offset + self.interface.payload_offset(&sum);
                for (case, (_, payload)) in sum.cases.iter().enumerate() {
                    let Some(payload) = payload else { continue };
                    self.when(tag, case, |glue| {
                        let value = glue.value_of(ty, &sum, case, value)?;
                        glue.store(payload, value, at, place)
                    })?;
                }
            }
        }
        Ok(())
    }

    /// Pushes the Java value of what is in memory.
    fn load(&mut self, ty: &Type, at: u32, offset: u32) -> Result<()> {
        match self.interface.shape(ty)? {
            Shape::Bool => self.put([W::LocalGet(at), load_number(int(1), offset)]),
            Shape::Number(number) => self.put([W::LocalGet(at), load_number(number, offset)]),
            Shape::Handle { .. } => {
                self.put([W::LocalGet(at), load_number(int(4), offset)]);
                self.own(ty)?;
            }
            Shape::Text | Shape::List(_) => {
                let parts = [0, 4].map(|place| {
                    let part = self.builder.local(ValType::I32);
                    self.put([W::LocalGet(at), load_number(int(4), offset + place)]);
                    self.put([W::LocalSet(part)]);
                    part
                });
                self.lift(ty, &parts)?;
            }
            Shape::Fields(fields) => {
                let offsets = self.interface.offsets(fields.iter().map(|(_, ty)| ty));
                self.make_fields(ty, fields, |glue, ty, index| {
                    glue.load(ty, at, offset + offsets[index])
                })?;
            }
            Shape::Sum(sum) => {
                let desc = self.interface.desc(ty)?;
                let made = self.local(&desc)?;
                self.clear(&desc, made);
                let tag = self.builder.local(ValType::I32);
                self.put([
                    W::LocalGet(at),
                    load_number(int(sum.tag_bytes), offset),
                    W::LocalSet(tag),
                ]);
                let place = offset + self.interface.payload_offset(&sum);
                for case in 0..sum.cases.len() {
                    self.when(tag, case, |glue| {
                        glue.make_case(ty, &sum, case, made, |glue, payload| {
                            glue.load(payload, at, place)
                        })
                    })?;
                }
                self.put([W::LocalGet(made)]);
            }
        }
        Ok(())
    }

    fn write_text(&mut self, value: u32) -> Result<(u32, u32)> {
        let at = self.builder.local(ValType::I32);
        self.put([W::LocalGet(value)]);
        self.call(MEMORY, "write")?;
        self.put([W::LocalSet(at)]);
        let letters = self.get(value, "java/lang/String", "value", "[C")?;
        let length = self.builder.local(ValType::I32);
        self.put([W::LocalGet(letters)]);
        self.builder.content(Element::Char);
        self.put([W::ArrayLen, W::LocalSet(length)]);
        Ok((at, length))
    }

    /// Runs `write` for each place of a list, with the local that counts them.
    fn repeat(
        &mut self,
        count: u32,
        write: impl FnOnce(&mut Self, u32) -> Result<()>,
    ) -> Result<()> {
        let index = self.builder.local(ValType::I32);
        self.put([
            W::I32Const(0),
            W::LocalSet(index),
            W::Block(BlockType::Empty),
            W::Loop(BlockType::Empty),
            W::LocalGet(index),
            W::LocalGet(count),
            W::I32GeU,
            W::BrIf(1),
        ]);
        write(self, index)?;
        self.put([
            W::LocalGet(index),
            W::I32Const(1),
            W::I32Add,
            W::LocalSet(index),
            W::Br(0),
            W::End,
            W::End,
        ]);
        Ok(())
    }

    /// Puts the address of a place in a list in a local.
    fn place(&mut self, at: u32, index: u32, size: u32) -> u32 {
        let place = self.builder.local(ValType::I32);
        self.put([
            W::LocalGet(at),
            W::LocalGet(index),
            W::I32Const(size as i32),
            W::I32Mul,
            W::I32Add,
            W::LocalSet(place),
        ]);
        place
    }

    /// A local for the content of an array object.
    fn raw(&mut self, element: Element) -> u32 {
        self.builder.local(ValType::Ref(RefType {
            nullable: true,
            heap_type: HeapType::Concrete(raw_type(element)),
        }))
    }

    fn write_list(&mut self, ty: &Type, element: &Type, value: u32) -> Result<(u32, u32)> {
        self.builder.check_object(value)?;
        let desc = self.interface.desc(ty)?;
        let kind = Element::of_array(&desc).ok_or_else(|| broken())?;
        let raw = self.raw(kind);
        let (at, length) = (
            self.builder.local(ValType::I32),
            self.builder.local(ValType::I32),
        );
        let size = self.interface.size(element);
        self.put([W::LocalGet(value)]);
        self.builder.content(kind);
        self.put([
            W::LocalTee(raw),
            W::ArrayLen,
            W::LocalTee(length),
            W::I32Const(size as i32),
            W::I32Mul,
            W::I32Const(self.interface.align(element) as i32),
        ]);
        self.call(MEMORY, "reserve")?;
        self.put([W::LocalSet(at)]);
        self.repeat(length, |glue, index| {
            let place = glue.place(at, index, size);
            let item = glue.local(&desc[1..])?;
            glue.put([W::LocalGet(raw), W::LocalGet(index)]);
            glue.builder.array_get(kind);
            glue.put([W::LocalSet(item)]);
            glue.store(element, item, place, 0)
        })?;
        Ok((at, length))
    }

    fn read_list(&mut self, ty: &Type, element: &Type, at: u32, length: u32) -> Result<()> {
        let desc = self.interface.desc(ty)?;
        let kind = Element::of_array(&desc).ok_or_else(|| broken())?;
        let raw = self.raw(kind);
        let made = self.builder.local(reference());
        self.put([W::LocalGet(length)]);
        self.builder.call(Aux::NewArray(desc.as_str().into(), 1))?;
        self.put([W::LocalTee(made)]);
        self.builder.content(kind);
        self.put([W::LocalSet(raw)]);
        let size = self.interface.size(element);
        self.repeat(length, |glue, index| {
            let place = glue.place(at, index, size);
            let item = glue.local(&desc[1..])?;
            glue.load(element, place, 0)?;
            glue.put([
                W::LocalSet(item),
                W::LocalGet(raw),
                W::LocalGet(index),
                W::LocalGet(item),
                W::ArraySet(raw_type(kind)),
            ]);
            Ok(())
        })?;
        self.put([W::LocalGet(made)]);
        Ok(())
    }

    /// Reserves memory for values and gives the local with its address.
    fn reserve(&mut self, types: &[Type]) -> Result<u32> {
        let (size, align) = self.interface.record(types);
        let at = self.builder.local(ValType::I32);
        self.put([W::I32Const(size as i32), W::I32Const(align as i32)]);
        self.call(MEMORY, "reserve")?;
        self.put([W::LocalSet(at)]);
        Ok(at)
    }

    /// Pushes the parameters or the result of a function, in memory when they are too many.
    fn push_all(&mut self, types: &[Type], values: &[u32], most: usize) -> Result<()> {
        let mut count = 0;
        for ty in types {
            count += flat(self.interface, ty)?.len();
        }
        if count > most {
            let at = self.reserve(types)?;
            let offsets = self.interface.offsets(types);
            for ((ty, value), offset) in types.iter().zip(values).zip(offsets) {
                self.store(ty, *value, at, offset)?;
            }
            self.put([W::LocalGet(at)]);
            return Ok(());
        }
        let mut all = Vec::new();
        for (ty, value) in types.iter().zip(values) {
            all.extend(self.lower(ty, *value)?);
        }
        self.put(all.into_iter().map(W::LocalGet));
        Ok(())
    }

    /// Calls a function of the server and pushes its result.
    fn call_import(&mut self, function: &WitFunction, import: u32) -> Result<()> {
        let types: Vec<Type> = function.params.iter().map(|p| p.ty).collect();
        let values: Vec<u32> = (0..types.len() as u32).collect();
        self.push_all(&types, &values, MAX_PARAMETERS)?;
        let Some(result) = &function.result else {
            self.put([W::Call(import)]);
            return Ok(());
        };
        let kinds = flat(self.interface, result)?;
        if kinds.len() > 1 {
            let at = self.reserve(&[*result])?;
            self.put([W::LocalGet(at), W::Call(import)]);
            return self.load(result, at, 0);
        }
        self.put([W::Call(import)]);
        let locals: Vec<u32> = kinds.iter().map(|kind| self.builder.local(*kind)).collect();
        self.put(locals.iter().rev().map(|local| W::LocalSet(*local)));
        self.lift(result, &locals)
    }

    /// Whether a function only passes numbers, for which no memory is needed.
    fn is_plain(&self, function: &WitFunction) -> Result<bool> {
        for ty in function
            .params
            .iter()
            .map(|p| &p.ty)
            .chain(&function.result)
        {
            let is_number = matches!(
                self.interface.shape(ty)?,
                Shape::Bool | Shape::Number(_) | Shape::Handle { .. }
            );
            if !is_number {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// Writes the native method `id` of a class that stands for the interface.
pub fn write_native(mut builder: Builder<'_, '_>, id: MethodId) -> Result<Function> {
    let method = &builder.module.program.methods[id.0];
    let class = builder.module.program.info(method.class).name().clone();
    let (name, desc) = (method.name.clone(), method.desc.clone());
    let result = method.signature.result_kind();
    let interface = builder.module.program.interface.ok_or_else(|| broken())?;
    let function = match interface.native(&class, &name, &desc)? {
        Native::Constant(value) => {
            builder.put([W::I32Const(value)]);
            return Ok(builder.finish());
        }
        Native::Function(function) => function,
    };
    let import = builder.module.links.functions.get(&id).copied();
    let import = import.ok_or_else(|| broken())?;
    let mut glue = Glue {
        builder: &mut builder,
        interface,
    };
    if glue.is_plain(function)? {
        glue.call_import(function, import)?;
        return Ok(builder.finish());
    }
    // Memory is given back however the call ends
    let caught = glue.builder.local(reference());
    let made = result.map(|kind| glue.builder.local(value_type(kind)));
    glue.call(MEMORY, "enter")?;
    glue.put([
        W::Block(BlockType::Result(reference())),
        W::TryTable(
            BlockType::Empty,
            vec![Catch::One { tag: TAG, label: 0 }].into(),
        ),
    ]);
    glue.call_import(function, import)?;
    glue.put(made.map(W::LocalSet));
    glue.call(MEMORY, "leave")?;
    glue.put(made.map(W::LocalGet));
    glue.put([
        W::Return,
        W::End,
        W::Unreachable,
        W::End,
        W::LocalSet(caught),
    ]);
    glue.call(MEMORY, "leave")?;
    glue.put([W::LocalGet(caught), W::Throw(TAG)]);
    Ok(builder.finish())
}

/// Writes how a handle is given back: `(handle, kind)`.
pub fn write_drop(mut builder: Builder<'_, '_>) -> Result<Function> {
    let drops = builder.module.links.drops.clone().into_iter().enumerate();
    let cases = drops
        .map(|(kind, import)| (vec![kind as i32], import))
        .collect();
    Module::by_class(&mut builder, &[W::LocalGet(1)], cases, |builder, import| {
        builder.put([W::LocalGet(0), W::Call(import), W::Return]);
        Ok(())
    })?;
    Ok(builder.finish())
}

/// Writes a function the server calls. Without a method for it, the server never does.
pub fn write_export(
    module: &mut Module<'_>,
    interface: &Interface,
    export: &Export<'_>,
    method: Option<MethodId>,
    give_result: Option<u32>,
) -> Result<Function> {
    let types: Vec<Type> = export.function.params.iter().map(|p| p.ty).collect();
    let flat_types = parameters(interface, export.function)?;
    let is_in_memory = flat_types.len() > MAX_PARAMETERS;
    let count = if is_in_memory { 1 } else { flat_types.len() };
    let mut builder = Builder::new(module, count);
    let Some(method) = method else {
        builder.put([W::Unreachable]);
        return Ok(builder.finish());
    };
    let known = builder.module.program.interface.ok_or_else(|| broken())?;
    let mut glue = Glue {
        builder: &mut builder,
        interface: known,
    };
    glue.call(SCOPE, "enter")?;
    let mut values = Vec::new();
    let mut next = 0;
    for (ty, offset) in types.iter().zip(interface.offsets(&types)) {
        let value = glue.local(&interface.desc(ty)?)?;
        if is_in_memory {
            glue.load(ty, 0, offset)?;
        } else {
            let end = next + flat(interface, ty)?.len() as u32;
            glue.lift(ty, &(next..end).collect::<Vec<_>>())?;
            next = end;
        }
        glue.put([W::LocalSet(value)]);
        values.push(value);
    }
    glue.call(MEMORY, "lifted")?;
    let class = glue.builder.module.program.methods[method.0].class;
    glue.builder.initialize(class)?;
    glue.put(values.into_iter().map(W::LocalGet));
    glue.builder.call(Aux::Method(method))?;
    let most = if give_result.is_some() {
        MAX_PARAMETERS
    } else {
        1
    };
    let mut pushed = Vec::new();
    if let Some(result) = &export.function.result {
        let value = glue.local(&interface.desc(result)?)?;
        glue.put([W::LocalSet(value)]);
        glue.push_all(&[*result], &[value], most)?;
        // The handles go back before the result does, so it waits in locals
        for kind in in_memory(flat(interface, result)?, most) {
            pushed.push(glue.builder.local(kind));
        }
        glue.put(pushed.iter().rev().map(|local| W::LocalSet(*local)));
    }
    glue.call(SCOPE, "exit")?;
    glue.put(pushed.into_iter().map(W::LocalGet));
    glue.put(give_result.map(W::Call));
    Ok(builder.finish())
}

/// The refusal for a method of the entry that does not fit the interface.
pub fn unfit(export: &Export<'_>) -> Refusal {
    Refusal::new(format!(
        "{} does not fit the plugin interface",
        export.method
    ))
}
