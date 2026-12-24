//! Puts the functions, types and texts of a program together as a WebAssembly module.
//!
//! Every Java object is a garbage collected struct that starts with the number of its class and
//! its identity hash. Virtual calls branch on that number, so there are no method tables.

use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

use wasm_encoder::{
    ArrayType, BlockType, Catch, CodeSection, CompositeInnerType, CompositeType, ConstExpr,
    DataCountSection, DataSection, EntityType, ExportKind, ExportSection, FieldType, FuncType,
    Function, FunctionSection, GlobalSection, GlobalType, HeapType, ImportSection,
    Instruction as W, MemorySection, MemoryType, RefType, StorageType, StructType, SubType,
    TagKind, TagSection, TagType, TypeSection, ValType,
};

use crate::{
    Refusal,
    class::{Loadable, Member, Result, STATIC, broken},
    function::Builder,
    native,
    program::{Call, ClassId, MethodId, OBJECT, Program, VM},
    types::{Element, Kind, class_of_desc},
};

/// The type of the arrays that hold an array object's elements.
pub const fn raw_type(element: Element) -> u32 {
    element as u32
}

/// The type every object has.
pub const OBJECT_TYPE: u32 = Element::ALL.len() as u32;

/// The type of array objects.
pub const fn array_type(element: Element) -> u32 {
    OBJECT_TYPE + 1 + element as u32
}

const FIRST_CLASS_TYPE: u32 = array_type(Element::Ref) + 1;
/// Of the exceptions, which hold a throwable.
pub const TAG: u32 = 0;

pub const fn reference() -> ValType {
    ValType::Ref(RefType {
        nullable: true,
        heap_type: HeapType::Concrete(OBJECT_TYPE),
    })
}

pub const fn value_type(kind: Kind) -> ValType {
    match kind {
        Kind::Int => ValType::I32,
        Kind::Long => ValType::I64,
        Kind::Float => ValType::F32,
        Kind::Double => ValType::F64,
        Kind::Ref => reference(),
    }
}

const fn storage(desc: &str) -> StorageType {
    match desc.as_bytes() {
        [b'Z' | b'B', ..] => StorageType::I8,
        [b'C' | b'S', ..] => StorageType::I16,
        [b'J', ..] => StorageType::Val(ValType::I64),
        [b'F', ..] => StorageType::Val(ValType::F32),
        [b'D', ..] => StorageType::Val(ValType::F64),
        [b'I', ..] => StorageType::Val(ValType::I32),
        _ => StorageType::Val(reference()),
    }
}

/// A function the module needs.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Aux {
    Method(MethodId),
    /// Finds the method of an object's class.
    Call(Call),
    /// Gives the one string object with this text.
    Text(Arc<str>),
    /// Whether an object is of a class.
    Is(ClassId),
    Initialize(ClassId),
    /// Makes an array type with this many sizes.
    NewArray(Arc<str>, u32),
    CopyArray,
    ArrayLength,
    /// Throws when an array cannot hold an object.
    CheckElement,
}

pub type FunctionType = (Vec<ValType>, Vec<ValType>);

/// A function of the host.
#[derive(Clone, Debug)]
pub struct Import {
    pub module: String,
    pub name: String,
    pub parameters: Vec<ValType>,
    pub results: Vec<ValType>,
}

/// The imports behind the classes that stand for the interface.
#[derive(Default)]
pub struct Links {
    pub functions: HashMap<MethodId, u32>,
    /// By the kind of handle.
    pub drops: Vec<u32>,
}

/// A field, by its class, name and type.
type FieldKey = (ClassId, Arc<str>, Arc<str>);

pub struct Module<'p> {
    pub program: Program<'p>,
    pub links: Links,
    numbers: Vec<i32>,
    struct_types: Vec<u32>,
    /// The classes of the struct types, the parents first.
    structs: Vec<ClassId>,
    fields: HashMap<FieldKey, (u32, StorageType)>,
    field_lists: HashMap<ClassId, Vec<FieldType>>,
    statics: HashMap<FieldKey, u32>,
    states: HashMap<ClassId, u32>,
    texts: BTreeMap<Arc<str>, u32>,
    globals: Vec<(GlobalType, ConstExpr)>,
    pub imports: Vec<Import>,
    types: Vec<FunctionType>,
    /// Functions in order, after the imports.
    functions: Vec<(FunctionType, Option<Function>)>,
    aux: BTreeMap<Aux, u32>,
    open: Vec<(usize, Aux)>,
    data: Vec<u8>,
}

impl<'p> Module<'p> {
    pub fn new(program: Program<'p>, imports: Vec<Import>) -> Self {
        let count = program.classes.len();
        let mut module = Self {
            program,
            links: Links::default(),
            numbers: vec![0; count],
            struct_types: vec![OBJECT_TYPE; count],
            structs: Vec::new(),
            fields: HashMap::new(),
            field_lists: HashMap::new(),
            statics: HashMap::new(),
            states: HashMap::new(),
            texts: BTreeMap::new(),
            globals: Vec::new(),
            imports,
            types: Vec::new(),
            functions: Vec::new(),
            aux: BTreeMap::new(),
            open: Vec::new(),
            data: Vec::new(),
        };
        module.lay_out();
        module
    }

    /// Numbers the classes, created ones first and next to their parents, and places fields.
    fn lay_out(&mut self) {
        let count = self.program.classes.len();
        let mut children = vec![Vec::new(); count];
        let mut open = Vec::new();
        for id in (0..count).map(ClassId) {
            match self.program.info(id).parent {
                Some(parent) => children[parent.0].push(id),
                None => open.push(id),
            }
        }
        let mut order = Vec::with_capacity(count);
        while let Some(id) = open.pop() {
            order.push(id);
            open.extend(&children[id.0]);
        }
        let is_created = |id: &ClassId| self.program.info(*id).created;
        let (created, others): (Vec<ClassId>, Vec<ClassId>) =
            order.iter().copied().partition(is_created);
        for (number, id) in created.into_iter().chain(others).enumerate() {
            self.numbers[id.0] = number as i32;
        }
        for id in order {
            let info = self.program.info(id);
            if info.is_array() {
                if let Some(element) = Element::of_array(info.name()) {
                    self.struct_types[id.0] = array_type(element);
                }
                continue;
            }
            if info.class.is_interface() || info.parent.is_none() {
                continue;
            }
            let class = info.class.clone();
            let mut list = info
                .parent
                .and_then(|parent| self.field_lists.get(&parent).cloned())
                .unwrap_or_default();
            for field in class.fields.iter().filter(|f| f.access & STATIC == 0) {
                let storage = storage(&field.desc);
                let place = HEADER.len() as u32 + list.len() as u32;
                let key = (id, field.name.clone(), field.desc.clone());
                self.fields.insert(key, (place, storage));
                list.push(FieldType {
                    element_type: storage,
                    mutable: true,
                });
            }
            self.field_lists.insert(id, list);
            self.struct_types[id.0] = FIRST_CLASS_TYPE + self.structs.len() as u32;
            self.structs.push(id);
        }
    }

    pub fn number(&self, class: ClassId) -> i32 {
        self.numbers[class.0]
    }

    pub fn struct_type(&self, class: ClassId) -> u32 {
        self.struct_types[class.0]
    }

    /// The type that all objects of a class have and no others, for a real class.
    pub fn struct_test(&self, class: ClassId) -> Option<u32> {
        let info = self.program.info(class);
        (!info.is_array() && !info.class.is_interface()).then(|| self.struct_type(class))
    }

    /// Whether every object is of this class.
    pub fn is_everything(&self, class: ClassId) -> bool {
        &**self.program.info(class).name() == OBJECT
    }

    /// The struct type, place and storage of an object's field.
    pub fn field(&mut self, member: &Member) -> Result<(u32, u32, StorageType)> {
        let class = self.program.field(member)?;
        let key = (class, member.name.clone(), member.desc.clone());
        let (place, storage) = self.fields.get(&key).ok_or_else(|| broken())?;
        Ok((self.struct_types[class.0], *place, *storage))
    }

    fn global(&mut self, kind: ValType, value: ConstExpr) -> u32 {
        let kind = GlobalType {
            val_type: kind,
            mutable: true,
            shared: false,
        };
        self.globals.push((kind, value));
        self.globals.len() as u32 - 1
    }

    fn constant(&mut self, member: &Member) -> Result<(ClassId, Option<Loadable>)> {
        let class = self.program.field(member)?;
        let info = self.program.info(class).class.clone();
        let mut fields = info.fields.iter();
        let field = fields.find(|f| f.name == member.name && f.desc == member.desc);
        Ok((class, field.and_then(|field| field.constant.clone())))
    }

    /// The text a static field always has, when it is a constant.
    pub fn constant_text(&mut self, member: &Member) -> Result<Option<Arc<str>>> {
        Ok(match self.constant(member)?.1 {
            Some(Loadable::Text(text)) => Some(text),
            _ => None,
        })
    }

    pub fn static_field(&mut self, member: &Member) -> Result<u32> {
        let (class, constant) = self.constant(member)?;
        let key = (class, member.name.clone(), member.desc.clone());
        if let Some(global) = self.statics.get(&key) {
            return Ok(*global);
        }
        let kind = Kind::of(&member.desc).ok_or_else(|| broken())?;
        let value = match (kind, constant) {
            (Kind::Int, Some(Loadable::Int(value))) => ConstExpr::i32_const(value),
            (Kind::Long, Some(Loadable::Long(value))) => ConstExpr::i64_const(value),
            (Kind::Float, Some(Loadable::Float(value))) => ConstExpr::f32_const(value.into()),
            (Kind::Double, Some(Loadable::Double(value))) => ConstExpr::f64_const(value.into()),
            (Kind::Int, _) => ConstExpr::i32_const(0),
            (Kind::Long, _) => ConstExpr::i64_const(0),
            (Kind::Float, _) => ConstExpr::f32_const(0.0.into()),
            (Kind::Double, _) => ConstExpr::f64_const(0.0.into()),
            (Kind::Ref, _) => ConstExpr::ref_null(HeapType::Concrete(OBJECT_TYPE)),
        };
        let global = self.global(value_type(kind), value);
        self.statics.insert(key, global);
        Ok(global)
    }

    /// The global with a class's state, for a class whose use may run an initializer: 0 before,
    /// 1 from the start of it, 2 when it failed.
    pub fn initializer_state(&mut self, class: ClassId) -> Option<u32> {
        let mut above = Some(class);
        while let Some(id) = above {
            let info = self.program.info(id);
            if info.initializer.is_some() {
                if let Some(state) = self.states.get(&class) {
                    return Some(*state);
                }
                let state = self.global(ValType::I32, ConstExpr::i32_const(0));
                self.states.insert(class, state);
                return Some(state);
            }
            above = info.parent;
        }
        None
    }

    pub fn type_index(&mut self, kind: &FunctionType) -> u32 {
        let index = self.types.iter().position(|known| known == kind);
        let index = index.unwrap_or_else(|| {
            self.types.push(kind.clone());
            self.types.len() - 1
        });
        FIRST_CLASS_TYPE + self.structs.len() as u32 + index as u32
    }

    /// Adds a function whose code is known, and gives its index.
    pub fn add(&mut self, kind: FunctionType, function: Option<Function>) -> u32 {
        self.functions.push((kind, function));
        (self.imports.len() + self.functions.len() - 1) as u32
    }

    pub fn method_type(&self, id: MethodId) -> FunctionType {
        let method = &self.program.methods[id.0];
        let mut parameters: Vec<ValType> = method
            .signature
            .kinds()
            .into_iter()
            .map(value_type)
            .collect();
        if !method.is_static {
            parameters.insert(0, reference());
        }
        let result = method.signature.result_kind().map(value_type);
        (parameters, result.into_iter().collect())
    }

    /// The index of a function, whose code is written later.
    pub fn aux(&mut self, aux: Aux) -> Result<u32> {
        let aux = match aux {
            Aux::Call(call) => self
                .single_target(&call)
                .map_or(Aux::Call(call), Aux::Method),
            aux => aux,
        };
        if let Some(index) = self.aux.get(&aux) {
            return Ok(*index);
        }
        let int = ValType::I32;
        let object = reference();
        let kind = match &aux {
            Aux::Method(id) => self.method_type(*id),
            Aux::Call((_, _, desc)) => {
                let signature = crate::types::Signature::parse(desc)?;
                let mut parameters = vec![object];
                parameters.extend(signature.kinds().into_iter().map(value_type));
                let result = signature.result_kind().map(value_type);
                (parameters, result.into_iter().collect())
            }
            Aux::Text(_) => (vec![], vec![object]),
            Aux::Is(_) | Aux::ArrayLength => (vec![object], vec![int]),
            Aux::Initialize(_) => (vec![], vec![]),
            Aux::NewArray(_, sizes) => (vec![int; *sizes as usize], vec![object]),
            Aux::CopyArray => (vec![object], vec![object]),
            Aux::CheckElement => (vec![object, object], vec![]),
        };
        let index = self.add(kind, None);
        self.aux.insert(aux.clone(), index);
        self.open.push((self.functions.len() - 1, aux));
        Ok(index)
    }

    /// Makes a function one of the host's.
    #[cfg(test)]
    pub fn bind(&mut self, aux: Aux, import: u32) {
        self.aux.insert(aux, import);
    }

    /// The method a call always runs.
    fn single_target(&self, call: &Call) -> Option<MethodId> {
        let mut targets = self.program.calls.get(call)?.values();
        let first = targets.next()?;
        targets.all(|other| other == first).then_some(*first)
    }

    /// The index of a method of the class that helps converted code.
    pub fn helper(&mut self, name: &str) -> Result<u32> {
        self.method_of(VM, name)
    }

    /// The index of the method in use with this name.
    pub fn method_of(&mut self, class: &str, name: &str) -> Result<u32> {
        let id = self.program.class(class)?;
        let class = self.program.info(id).class.clone();
        let mut methods = class.methods.iter().filter(|method| &*method.name == name);
        let method = methods.find_map(|method| self.program.method_id(id, name, &method.desc));
        self.aux(Aux::Method(method.ok_or_else(|| broken())?))
    }

    /// Writes all functions that are needed but have no code yet.
    pub fn write_functions(&mut self) -> Result<()> {
        while let Some((place, aux)) = self.open.pop() {
            let parameters = self.functions[place].0.0.len();
            let function = match &aux {
                Aux::Method(id) => {
                    let body = self.program.methods[id.0].body.take();
                    match body {
                        Some(body) => Builder::new(self, parameters).java(*id, &body),
                        None => native::write(Builder::new(self, parameters), *id),
                    }
                }
                _ => self.write_aux(&aux, parameters),
            };
            let function = function.map_err(|reason| match aux {
                Aux::Method(id) => {
                    let method = &self.program.methods[id.0];
                    let class = self.program.info(method.class).name();
                    Refusal::new(format!("{reason} (in {class}.{})", method.name))
                }
                _ => reason,
            })?;
            self.functions[place].1 = Some(function);
        }
        Ok(())
    }

    fn write_aux(&mut self, aux: &Aux, parameters: usize) -> Result<Function> {
        match aux {
            Aux::Method(_) => Err(broken()),
            Aux::Call(call) => self.write_call(call, parameters),
            Aux::Text(text) => self.write_text(text),
            Aux::Is(class) => self.write_is(*class),
            Aux::Initialize(class) => self.write_initialize(*class),
            Aux::NewArray(desc, sizes) => self.write_new_array(desc, *sizes),
            Aux::CopyArray => self.write_copy_array(),
            Aux::ArrayLength => self.write_array_length(),
            Aux::CheckElement => self.write_check_element(),
        }
    }

    /// Branches on the class number of the object in `object`, which falls out when none fits.
    /// Each case has to leave the function.
    pub fn by_class<T>(
        builder: &mut Builder<'_, 'p>,
        number: &[W<'static>],
        cases: Vec<(Vec<i32>, T)>,
        mut write: impl FnMut(&mut Builder<'_, 'p>, T) -> Result<()>,
    ) -> Result<()> {
        let all = cases.iter().flat_map(|case| &case.0);
        let (Some(low), Some(high)) = (all.clone().min().copied(), all.max().copied()) else {
            return Ok(());
        };
        let count = cases.len() as u32;
        let mut table = vec![count; (high - low + 1) as usize];
        for (index, (numbers, _)) in cases.iter().enumerate() {
            for number in numbers {
                table[(number - low) as usize] = index as u32;
            }
        }
        builder.put((0..=count).map(|_| W::Block(BlockType::Empty)));
        builder.put(number.iter().cloned());
        builder.put([W::I32Const(low), W::I32Sub, W::BrTable(table.into(), count)]);
        for (_, case) in cases {
            builder.put([W::End]);
            write(builder, case)?;
        }
        builder.put([W::End]);
        Ok(())
    }

    /// Pushes the class number of the object in `local`.
    pub const fn number_of(local: u32) -> [W<'static>; 2] {
        [
            W::LocalGet(local),
            W::StructGet {
                struct_type_index: OBJECT_TYPE,
                field_index: 0,
            },
        ]
    }

    fn write_call(&mut self, call: &Call, parameters: usize) -> Result<Function> {
        let mut methods: BTreeMap<MethodId, Vec<i32>> = BTreeMap::new();
        for (class, method) in self.program.calls.get(call).into_iter().flatten() {
            let number = self.numbers[class.0];
            methods.entry(*method).or_default().push(number);
        }
        let cases = methods.into_iter().map(|(id, numbers)| (numbers, id));
        let cases = cases.collect();
        let mut builder = Builder::new(self, parameters);
        Self::by_class(&mut builder, &Self::number_of(0), cases, |builder, id| {
            builder.put((0..parameters as u32).map(W::LocalGet));
            builder.call(Aux::Method(id))?;
            builder.put([W::Return]);
            Ok(())
        })?;
        builder.put([W::Unreachable]);
        Ok(builder.finish())
    }

    fn write_text(&mut self, text: &Arc<str>) -> Result<Function> {
        let global = if let Some(global) = self.texts.get(text) {
            *global
        } else {
            let none = ConstExpr::ref_null(HeapType::Concrete(OBJECT_TYPE));
            let global = self.global(reference(), none);
            self.texts.insert(text.clone(), global);
            global
        };
        let offset = self.data.len() as i32;
        self.data
            .extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        let length = text.encode_utf16().count() as i32;
        let string = self.program.class("java/lang/String")?;
        let array = self.program.class("[C")?;
        let number = self.number(array);
        let (class, field, _) = self.field(&Member {
            class: "java/lang/String".into(),
            name: "value".into(),
            desc: "[C".into(),
        })?;
        let mut builder = Builder::new(self, 0);
        let made = builder.local(reference());
        builder.put([W::GlobalGet(global), W::RefIsNull]);
        builder.open_if();
        builder.new_object(string, made);
        builder.put([
            W::LocalGet(made),
            W::RefCastNonNull(HeapType::Concrete(class)),
            W::I32Const(number),
            W::I32Const(0),
            W::I32Const(offset),
            W::I32Const(length),
            W::ArrayNewData {
                array_type_index: raw_type(Element::Char),
                array_data_index: 0,
            },
            W::StructNew(array_type(Element::Char)),
            W::StructSet {
                struct_type_index: class,
                field_index: field,
            },
            W::LocalGet(made),
            W::GlobalSet(global),
        ]);
        builder.close();
        builder.put([W::GlobalGet(global)]);
        Ok(builder.finish())
    }

    fn write_is(&mut self, class: ClassId) -> Result<Function> {
        let classes = self.program.created_subclasses(class);
        let numbers: Vec<i32> = classes.iter().map(|id| self.numbers[id.0]).collect();
        let mut builder = Builder::new(self, 1);
        if !numbers.is_empty() {
            builder.put([W::LocalGet(0), W::RefIsNull, W::I32Eqz]);
            builder.open_if();
            let cases = vec![(numbers, ())];
            Self::by_class(&mut builder, &Self::number_of(0), cases, |builder, ()| {
                builder.put([W::I32Const(1), W::Return]);
                Ok(())
            })?;
            builder.close();
        }
        builder.put([W::I32Const(0)]);
        Ok(builder.finish())
    }

    fn write_initialize(&mut self, class: ClassId) -> Result<Function> {
        let state = self.initializer_state(class).ok_or_else(|| broken())?;
        let info = self.program.info(class);
        let (parent, initializer) = (info.parent, info.initializer);
        let number = self.number(class);
        let mut builder = Builder::new(self, 0);
        let caught = builder.local(reference());
        builder.put([W::GlobalGet(state), W::I32Const(2), W::I32Eq]);
        builder.open_if();
        builder.put([W::I32Const(number)]);
        builder.call_helper("notInitialized")?;
        builder.close();
        builder.put([
            W::I32Const(1),
            W::GlobalSet(state),
            W::Block(BlockType::Result(reference())),
            W::TryTable(
                BlockType::Empty,
                vec![Catch::One { tag: TAG, label: 0 }].into(),
            ),
        ]);
        if let Some(parent) = parent {
            builder.initialize(parent)?;
        }
        if let Some(initializer) = initializer {
            builder.call(Aux::Method(initializer))?;
        }
        builder.put([
            W::Return,
            W::End,
            W::Unreachable,
            W::End,
            W::LocalSet(caught),
            W::I32Const(2),
            W::GlobalSet(state),
            W::LocalGet(caught),
        ]);
        builder.call_helper("initializerFailed")?;
        Ok(builder.finish())
    }

    fn write_new_array(&mut self, desc: &Arc<str>, sizes: u32) -> Result<Function> {
        let class = self.program.class(desc)?;
        let number = self.number(class);
        let element = Element::of_array(desc).ok_or_else(|| broken())?;
        let mut builder = Builder::new(self, sizes as usize);
        for size in 0..sizes {
            builder.put([W::LocalGet(size), W::I32Const(0), W::I32LtS]);
            builder.open_if();
            builder.put([W::LocalGet(size)]);
            builder.call_helper("negativeSize")?;
            builder.close();
        }
        builder.put([
            W::I32Const(number),
            W::I32Const(0),
            W::LocalGet(0),
            W::ArrayNewDefault(raw_type(element)),
            W::StructNew(array_type(element)),
        ]);
        if sizes > 1 {
            let made = builder.local(reference());
            let next = builder.local(ValType::I32);
            builder.put([
                W::LocalSet(made),
                W::Block(BlockType::Empty),
                W::Loop(BlockType::Empty),
                W::LocalGet(next),
                W::LocalGet(0),
                W::I32GeS,
                W::BrIf(1),
                W::LocalGet(made),
            ]);
            builder.content(Element::Ref);
            builder.put([W::LocalGet(next)]);
            builder.put((1..sizes).map(W::LocalGet));
            builder.call(Aux::NewArray(desc[1..].into(), sizes - 1))?;
            builder.put([
                W::ArraySet(raw_type(Element::Ref)),
                W::LocalGet(next),
                W::I32Const(1),
                W::I32Add,
                W::LocalSet(next),
                W::Br(0),
                W::End,
                W::End,
                W::LocalGet(made),
            ]);
        }
        Ok(builder.finish())
    }

    /// Runs `write` for the kind of array in local 0; it has to leave the function.
    pub fn by_element(
        builder: &mut Builder<'_, 'p>,
        mut write: impl FnMut(&mut Builder<'_, 'p>, Element) -> Result<()>,
    ) -> Result<()> {
        let program = &builder.module.program;
        let mut cases = Vec::new();
        for element in Element::ALL {
            let mut numbers = Vec::new();
            for id in (0..program.classes.len()).map(ClassId) {
                let info = program.info(id);
                if info.created && Element::of_array(info.name()) == Some(element) {
                    numbers.push(builder.module.numbers[id.0]);
                }
            }
            if !numbers.is_empty() {
                cases.push((numbers, element));
            }
        }
        Self::by_class(builder, &Self::number_of(0), cases, |builder, element| {
            write(builder, element)
        })
    }

    fn write_copy_array(&mut self) -> Result<Function> {
        let mut builder = Builder::new(self, 1);
        Self::by_element(&mut builder, |builder, element| {
            let raw = ValType::Ref(RefType {
                nullable: true,
                heap_type: HeapType::Concrete(raw_type(element)),
            });
            let (from, to) = (builder.local(raw), builder.local(raw));
            builder.put([W::LocalGet(0)]);
            builder.content(element);
            builder.put([
                W::LocalTee(from),
                W::ArrayLen,
                W::ArrayNewDefault(raw_type(element)),
                W::LocalTee(to),
                W::I32Const(0),
                W::LocalGet(from),
                W::I32Const(0),
                W::LocalGet(from),
                W::ArrayLen,
                W::ArrayCopy {
                    array_type_index_dst: raw_type(element),
                    array_type_index_src: raw_type(element),
                },
            ]);
            builder.put(Self::number_of(0));
            builder.put([
                W::I32Const(0),
                W::LocalGet(to),
                W::RefAsNonNull,
                W::StructNew(array_type(element)),
                W::Return,
            ]);
            Ok(())
        })?;
        builder.put([W::Unreachable]);
        Ok(builder.finish())
    }

    fn write_array_length(&mut self) -> Result<Function> {
        let mut builder = Builder::new(self, 1);
        Self::by_element(&mut builder, |builder, element| {
            builder.put([W::LocalGet(0)]);
            builder.content(element);
            builder.put([W::ArrayLen, W::Return]);
            Ok(())
        })?;
        builder.put([W::Unreachable]);
        Ok(builder.finish())
    }

    fn write_check_element(&mut self) -> Result<Function> {
        let mut cases = Vec::new();
        for id in (0..self.program.classes.len()).map(ClassId) {
            let info = self.program.info(id);
            let Some(element) = info.name().strip_prefix('[') else {
                continue;
            };
            let is_ref = element.starts_with(['L', '[']);
            let element: Arc<str> = class_of_desc(element).into();
            if info.created && is_ref && &*element != OBJECT {
                cases.push((vec![self.numbers[id.0]], self.program.class(&element)?));
            }
        }
        let mut builder = Builder::new(self, 2);
        builder.put([W::LocalGet(1), W::RefIsNull]);
        builder.open_if();
        builder.put([W::Return]);
        builder.close();
        Self::by_class(
            &mut builder,
            &Self::number_of(0),
            cases,
            |builder, class| {
                builder.put([W::LocalGet(1)]);
                builder.is_of(class)?;
                builder.put([W::I32Eqz]);
                builder.open_if();
                builder.put([W::LocalGet(1)]);
                builder.call_helper("wrongElement")?;
                builder.close();
                builder.put([W::Return]);
                Ok(())
            },
        )?;
        Ok(builder.finish())
    }

    /// Puts the module together. All functions need their code.
    pub fn encode(
        mut self,
        exports: &[(String, u32)],
        custom: impl FnOnce(&mut wasm_encoder::Module),
    ) -> Result<Vec<u8>> {
        let tag_type = self.type_index(&(vec![reference()], vec![]));
        let imports: Vec<(Import, u32)> = self
            .imports
            .clone()
            .into_iter()
            .map(|import| {
                let kind = (import.parameters.clone(), import.results.clone());
                (import, self.type_index(&kind))
            })
            .collect();
        let functions = std::mem::take(&mut self.functions);
        let mut function_section = FunctionSection::new();
        let mut code = CodeSection::new();
        for (kind, function) in functions {
            function_section.function(self.type_index(&kind));
            code.function(&function.ok_or_else(|| broken())?);
        }
        let mut import_section = ImportSection::new();
        for (import, kind) in &imports {
            import_section.import(&import.module, &import.name, EntityType::Function(*kind));
        }
        let mut memories = MemorySection::new();
        memories.memory(MemoryType {
            minimum: 1,
            maximum: None,
            memory64: false,
            shared: false,
            page_size_log2: None,
        });
        let mut tags = TagSection::new();
        tags.tag(TagType {
            kind: TagKind::Exception,
            func_type_idx: tag_type,
        });
        let mut globals = GlobalSection::new();
        for (kind, value) in &self.globals {
            globals.global(*kind, value);
        }
        let mut export_section = ExportSection::new();
        export_section.export("memory", ExportKind::Memory, 0);
        for (name, function) in exports {
            export_section.export(name, ExportKind::Func, *function);
        }
        let mut data = DataSection::new();
        data.passive(self.data.iter().copied());
        let mut module = wasm_encoder::Module::new();
        module
            .section(&self.type_section())
            .section(&import_section)
            .section(&function_section)
            .section(&memories)
            .section(&tags)
            .section(&globals)
            .section(&export_section)
            .section(&DataCountSection { count: 1 })
            .section(&code)
            .section(&data);
        custom(&mut module);
        Ok(module.finish())
    }

    fn type_section(&self) -> TypeSection {
        let whole = |inner| CompositeType {
            inner,
            shared: false,
            descriptor: None,
            describes: None,
        };
        let structure = |parent: Option<u32>, fields: Vec<FieldType>| SubType {
            is_final: false,
            supertype_idxs: parent.into_iter().collect(),
            composite_type: whole(CompositeInnerType::Struct(StructType {
                fields: fields.into(),
            })),
        };
        let mut group = Vec::new();
        for element in Element::ALL {
            group.push(SubType {
                is_final: true,
                supertype_idxs: Vec::new(),
                composite_type: whole(CompositeInnerType::Array(ArrayType(FieldType {
                    element_type: match element {
                        Element::Byte => StorageType::I8,
                        Element::Char | Element::Short => StorageType::I16,
                        _ => StorageType::Val(value_type(element.kind())),
                    },
                    mutable: true,
                }))),
            });
        }
        group.push(structure(None, HEADER.to_vec()));
        for element in Element::ALL {
            let mut fields = HEADER.to_vec();
            fields.push(FieldType {
                element_type: StorageType::Val(ValType::Ref(RefType {
                    nullable: false,
                    heap_type: HeapType::Concrete(raw_type(element)),
                })),
                mutable: false,
            });
            group.push(structure(Some(OBJECT_TYPE), fields));
        }
        for class in &self.structs {
            let parent = self.program.info(*class).parent;
            let parent = parent.map(|parent| self.struct_types[parent.0]);
            let mut fields = HEADER.to_vec();
            fields.extend(self.field_lists.get(class).into_iter().flatten());
            group.push(structure(parent, fields));
        }
        let mut types = TypeSection::new();
        types.ty().rec(group);
        for (parameters, results) in &self.types {
            types.ty().subtype(&SubType {
                is_final: true,
                supertype_idxs: Vec::new(),
                composite_type: whole(CompositeInnerType::Func(FuncType::new(
                    parameters.iter().copied(),
                    results.iter().copied(),
                ))),
            });
        }
        types
    }
}

/// What every object starts with: the number of its class and its identity hash.
const HEADER: [FieldType; 2] = [FieldType {
    element_type: StorageType::Val(ValType::I32),
    mutable: true,
}; 2];
