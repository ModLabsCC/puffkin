//! The methods of the library that no Java code can express.

use wasm_encoder::{Function, HeapType, Instruction as W, MemArg, MemArgTarget};

use crate::{
    Refusal,
    class::{Result, broken},
    function::Builder,
    glue,
    module::{Aux, Module, OBJECT_TYPE, array_type, raw_type},
    plugin::{self, PLUGIN_CODE},
    program::{ClassId, MethodId, VM},
    types::Element,
    wit::PACKAGE,
};

const fn at(align: u32) -> MemArg {
    MemArg {
        offset: 0,
        align,
        target: MemArgTarget::Memory(0),
        ordering: None,
    }
}

/// The single instruction a method stands for.
fn simple(name: &str) -> Option<W<'static>> {
    Some(match name {
        "loadByte" => W::I32Load8U(at(0)),
        "loadChar" => W::I32Load16U(at(1)),
        "loadInt" => W::I32Load(at(2)),
        "loadLong" => W::I64Load(at(3)),
        "loadFloat" => W::F32Load(at(2)),
        "loadDouble" => W::F64Load(at(3)),
        "storeByte" => W::I32Store8(at(0)),
        "storeChar" => W::I32Store16(at(1)),
        "storeInt" => W::I32Store(at(2)),
        "storeLong" => W::I64Store(at(3)),
        "storeFloat" => W::F32Store(at(2)),
        "storeDouble" => W::F64Store(at(3)),
        "pages" => W::MemorySize(0),
        "grow" => W::MemoryGrow(0),
        "sqrt" => W::F64Sqrt,
        "floor" => W::F64Floor,
        "ceil" => W::F64Ceil,
        "rint" => W::F64Nearest,
        "abs" => W::F64Abs,
        "copySign" => W::F64Copysign,
        "bits" => W::I64ReinterpretF64,
        "ofBits" => W::F64ReinterpretI64,
        "floatBits" => W::I32ReinterpretF32,
        "floatOfBits" => W::F32ReinterpretI32,
        "leadingZeros" => W::I32Clz,
        "trailingZeros" => W::I32Ctz,
        "bitCount" => W::I32Popcnt,
        "leadingZerosLong" => W::I64Clz,
        "trailingZerosLong" => W::I64Ctz,
        "bitCountLong" => W::I64Popcnt,
        _ => return None,
    })
}

#[expect(clippy::too_many_lines, reason = "one arm for each native method")]
pub fn write(mut builder: Builder<'_, '_>, id: MethodId) -> Result<Function> {
    let method = &builder.module.program.methods[id.0];
    let (class, name) = (method.class, method.name.clone());
    let parameters = method.signature.parameters.len() as u32;
    let class = builder.module.program.info(class).name().clone();
    if class.starts_with(PACKAGE) {
        return glue::write_native(builder, id);
    }
    if &*class == glue::SCOPE {
        return glue::write_drop(builder);
    }
    if &*class == PLUGIN_CODE {
        return plugin::write_native(builder, &name);
    }
    if &*class != VM {
        return Err(Refusal::new(format!("the native method {class}.{name}")));
    }
    if let Some(insn) = simple(&name) {
        builder.put((0..parameters).map(W::LocalGet));
        builder.put([insn]);
        if matches!(
            &*name,
            "leadingZerosLong" | "trailingZerosLong" | "bitCountLong"
        ) {
            builder.put([W::I32WrapI64]);
        }
        return Ok(builder.finish());
    }
    let header = |field_index| W::StructGet {
        struct_type_index: OBJECT_TYPE,
        field_index,
    };
    match &*name {
        "number" => builder.put([W::LocalGet(0), header(0)]),
        "hash" => builder.put([W::LocalGet(0), header(1)]),
        "setHash" => builder.put([
            W::LocalGet(0),
            W::LocalGet(1),
            W::StructSet {
                struct_type_index: OBJECT_TYPE,
                field_index: 1,
            },
        ]),
        "arrayLength" => {
            builder.put([W::LocalGet(0)]);
            builder.call(Aux::ArrayLength)?;
        }
        "newArray" => builder.put([
            W::LocalGet(0),
            W::I32Const(0),
            W::LocalGet(1),
            W::ArrayNewDefault(raw_type(Element::Ref)),
            W::StructNew(array_type(Element::Ref)),
        ]),
        // (from, from place, to, to place, length), between arrays of the same kind
        "copy" => Module::by_element(&mut builder, |builder, element| {
            builder.put([W::LocalGet(2)]);
            builder.content(element);
            builder.put([W::LocalGet(3), W::LocalGet(0)]);
            builder.content(element);
            builder.put([
                W::LocalGet(1),
                W::LocalGet(4),
                W::ArrayCopy {
                    array_type_index_dst: raw_type(element),
                    array_type_index_src: raw_type(element),
                },
                W::Return,
            ]);
            Ok(())
        })?,
        // 0 for no array, otherwise the first letter of what it holds
        "elementKind" => {
            Module::by_element(&mut builder, |builder, element| {
                let letter = b"BCSIJFDL"[element as usize];
                builder.put([W::I32Const(letter.into()), W::Return]);
                Ok(())
            })?;
            builder.put([W::I32Const(0)]);
        }
        "className" => {
            let program = &builder.module.program;
            let mut cases = Vec::new();
            for id in (0..program.classes.len()).map(ClassId) {
                let name = program.info(id).name().replace('/', ".");
                cases.push((vec![builder.module.number(id)], name));
            }
            Module::by_class(&mut builder, &[W::LocalGet(0)], cases, |builder, name| {
                builder.call(Aux::Text(name.into()))?;
                builder.put([W::Return]);
                Ok(())
            })?;
            builder.put([W::Unreachable]);
        }
        // The number of the class above; -1 for Object
        "parent" => {
            let program = &builder.module.program;
            let mut cases = Vec::new();
            for id in (0..program.classes.len()).map(ClassId) {
                if let Some(parent) = program.info(id).parent {
                    let parent = builder.module.number(parent);
                    cases.push((vec![builder.module.number(id)], parent));
                }
            }
            Module::by_class(&mut builder, &[W::LocalGet(0)], cases, |builder, parent| {
                builder.put([W::I32Const(parent), W::Return]);
                Ok(())
            })?;
            builder.put([W::I32Const(-1)]);
        }
        // Whether an object is of the class with a number
        "isInstance" => {
            let program = &builder.module.program;
            let ids = (0..program.classes.len()).map(ClassId);
            let cases = ids
                .map(|id| (vec![builder.module.number(id)], id))
                .collect();
            Module::by_class(&mut builder, &[W::LocalGet(1)], cases, |builder, id| {
                builder.put([W::LocalGet(0)]);
                builder.is_of(id)?;
                builder.put([W::Return]);
                Ok(())
            })?;
            builder.put([W::I32Const(0)]);
        }
        "enumValues" => {
            let program = &builder.module.program;
            let mut cases = Vec::new();
            for id in (0..program.classes.len()).map(ClassId) {
                let desc = format!("()[L{};", program.info(id).name());
                if let Some(method) = program.method_id(id, "values", &desc) {
                    cases.push((vec![builder.module.number(id)], (id, method)));
                }
            }
            Module::by_class(
                &mut builder,
                &[W::LocalGet(0)],
                cases,
                |builder, (id, method)| {
                    builder.initialize(id)?;
                    builder.call(Aux::Method(method))?;
                    builder.put([W::Return]);
                    Ok(())
                },
            )?;
            builder.put([W::RefNull(HeapType::Concrete(OBJECT_TYPE))]);
        }
        _ => return Err(broken()),
    }
    Ok(builder.finish())
}
