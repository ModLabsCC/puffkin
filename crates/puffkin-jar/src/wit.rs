//! Knows the plugin interface and how its types look in Java.
//!
//! The library reaches the interface through classes in the package `wit`, whose native methods
//! are its functions. [`Interface::sources`] writes those classes, so they always fit.
//!
//! Numbers, enums and handles are ints, 64 bit numbers are longs. An option is null (or handle 0)
//! when it is empty, and so is a result that failed without a value for the reason. Records are
//! classes with their fields, variants have a field for each case and a `tag`.

use std::{
    collections::{BTreeMap, HashMap},
    fmt::Write as _,
    sync::Arc,
};

use wit_parser::{
    Function, FunctionKind, Handle, InterfaceId, LiftLowerAbi, Mangling, ManglingAndAbi, Param,
    Resolve, ResourceIntrinsic, SizeAlign, Type, TypeDefKind, TypeId, TypeOwner, WasmExport,
    WasmExportKind, WasmImport, WorldId, WorldItem, WorldKey,
};

use crate::{
    Refusal,
    bytecode::Insn,
    class::{Class, Field, Loadable, Method, NATIVE, PUBLIC, Result, STATIC},
    dynamic::method,
    program::OBJECT,
    types::Kind,
};

/// What a type is, without the names it goes by.
#[derive(Clone, Debug)]
pub enum Shape {
    Bool,
    Number(Number),
    Text,
    Handle {
        resource: TypeId,
        is_owned: bool,
    },
    /// Records and tuples.
    Fields(Vec<(Arc<str>, Type)>),
    Sum(Sum),
    List(Type),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Number {
    pub bytes: u32,
    pub is_signed: bool,
    pub kind: Kind,
}

/// Something that is one of several cases.
#[derive(Clone, Debug)]
pub struct Sum {
    pub cases: Vec<(Arc<str>, Option<Type>)>,
    pub tag_bytes: u32,
    pub form: Form,
}

/// How a [`Sum`] looks in Java.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// Whether it succeeded.
    Success,
    /// The value of the one case with a value, and null or 0 for the other.
    Present(usize),
    /// A class with a tag.
    Class,
}

/// The class of the methods the server calls.
pub const ENTRY: &str = "puffkin/Entry";
/// The start of the names of all classes that stand for the interface.
pub const PACKAGE: &str = "wit/";
/// Of the classes for types without a name.
const UNNAMED: &str = "wit/of/";

/// A function a native method stands for.
pub enum Native<'a> {
    Function(&'a Function),
    /// The number of an enum's case, or the bit of a flag.
    Constant(i32),
}

pub struct Export<'a> {
    pub interface: Option<&'a WorldKey>,
    pub function: &'a Function,
    /// The name of its method in [`ENTRY`].
    pub method: String,
}

pub struct Interface {
    pub resolve: Resolve,
    pub world: WorldId,
    sizes: SizeAlign,
    /// Everything named, by the class that stands for it.
    classes: HashMap<String, Named>,
    /// The types without a name, by the class made for them.
    tuples: HashMap<String, TypeId>,
}

#[derive(Clone, Copy)]
enum Named {
    Type(TypeId),
    /// The functions of an interface that belong to no resource.
    Functions(InterfaceId),
}

/// The part of WASI that the library uses.
const CLOCKS: &str = "package wasi:clocks@0.3.0;
interface monotonic-clock { type mark = u64; now: func() -> mark; }
interface system-clock { record instant { seconds: s64, nanoseconds: u32 } now: func() -> instant; }";

fn failed(error: &impl std::fmt::Display) -> Refusal {
    Refusal::new(format!("the plugin interface cannot be used: {error}"))
}

fn unfit(what: &str) -> Refusal {
    Refusal::new(format!(
        "{what} of the plugin interface has no form in Java yet"
    ))
}

impl Interface {
    /// The interface of this version of the server.
    pub fn current() -> Result<Self> {
        Self::new(include_str!(concat!(env!("OUT_DIR"), "/interface.wit")))
    }

    fn new(wit: &str) -> Result<Self> {
        let mut resolve = Resolve {
            all_features: true,
            ..Resolve::default()
        };
        let mut push = |name, text: &str| {
            let package = resolve.push_source(name, text);
            package.map_err(|error| failed(&format!("{error:#}")))
        };
        push("clocks.wit", CLOCKS)?;
        let plugin = push("plugin.wit", wit)?;
        let plugin = resolve.packages[plugin].name.clone();
        let include = plugin.interface_id("plugin");
        let world = format!(
            "package puffkin:jar; world converted {{ include {include}; \
             import wasi:clocks/system-clock@0.3.0; import wasi:clocks/monotonic-clock@0.3.0; }}"
        );
        let package = resolve.push_source("converted.wit", &world);
        let package = package.map_err(|error| failed(&format!("{error:#}")))?;
        let world = resolve.select_world(&[package], Some("converted"));
        let world = world.map_err(|error| failed(&error))?;
        let mut sizes = SizeAlign::default();
        sizes
            .fill(&resolve, world)
            .map_err(|error| failed(&error))?;
        let mut classes = HashMap::new();
        for (id, interface) in &resolve.interfaces {
            if let Some(name) = &interface.name {
                classes.insert(format!("{PACKAGE}{}", pascal(name)), Named::Functions(id));
                for (type_name, id) in &interface.types {
                    // A name for another interface's type is no type of its own
                    if !matches!(resolve.types[*id].kind, TypeDefKind::Type(Type::Id(_))) {
                        let class = format!("{PACKAGE}{}/{}", camel(name), pascal(type_name));
                        classes.insert(class, Named::Type(*id));
                    }
                }
            }
        }
        let mut interface = Self {
            resolve,
            world,
            sizes,
            classes,
            tuples: HashMap::new(),
        };
        let types = interface.resolve.types.iter();
        let tuples = types.filter_map(|(id, _)| {
            let class = interface.class(&Type::Id(id)).ok()?;
            class.starts_with(UNNAMED).then_some((class, id))
        });
        interface.tuples = tuples.collect();
        Ok(interface)
    }

    /// The type behind the names a type goes by.
    fn origin(&self, ty: &Type) -> Type {
        let mut ty = *ty;
        while let Type::Id(id) = ty {
            match self.resolve.types[id].kind {
                TypeDefKind::Type(other) => ty = other,
                _ => break,
            }
        }
        ty
    }

    pub fn shape(&self, ty: &Type) -> Result<Shape> {
        let number = |bytes, is_signed, kind| {
            Shape::Number(Number {
                bytes,
                is_signed,
                kind,
            })
        };
        let id = match self.origin(ty) {
            Type::Bool => return Ok(Shape::Bool),
            Type::U8 => return Ok(number(1, false, Kind::Int)),
            Type::S8 => return Ok(number(1, true, Kind::Int)),
            Type::U16 => return Ok(number(2, false, Kind::Int)),
            Type::S16 => return Ok(number(2, true, Kind::Int)),
            Type::U32 | Type::S32 | Type::Char => return Ok(number(4, true, Kind::Int)),
            Type::U64 | Type::S64 => return Ok(number(8, true, Kind::Long)),
            Type::F32 => return Ok(number(4, true, Kind::Float)),
            Type::F64 => return Ok(number(8, true, Kind::Double)),
            Type::String => return Ok(Shape::Text),
            Type::ErrorContext => return Err(unfit("an error context")),
            Type::Id(id) => id,
        };
        let sum = |cases, tag: usize, form| {
            Shape::Sum(Sum {
                cases,
                tag_bytes: tag as u32,
                form,
            })
        };
        let bytes = |tag| match tag {
            wit_parser::Int::U8 => 1,
            wit_parser::Int::U16 => 2,
            _ => 4,
        };
        Ok(match &self.resolve.types[id].kind {
            TypeDefKind::Enum(names) => number(bytes(names.tag()) as u32, false, Kind::Int),
            TypeDefKind::Flags(flags) if flags.flags.len() <= 32 => {
                number(self.size(ty), false, Kind::Int)
            }
            TypeDefKind::Handle(handle) => match handle {
                Handle::Own(resource) => Shape::Handle {
                    resource: self.resource(*resource),
                    is_owned: true,
                },
                Handle::Borrow(resource) => Shape::Handle {
                    resource: self.resource(*resource),
                    is_owned: false,
                },
            },
            TypeDefKind::Record(record) => Shape::Fields(
                record
                    .fields
                    .iter()
                    .map(|field| (camel(&field.name).into(), field.ty))
                    .collect(),
            ),
            TypeDefKind::Tuple(tuple) => Shape::Fields(
                tuple
                    .types
                    .iter()
                    .enumerate()
                    .map(|(index, ty)| (format!("_{index}").into(), *ty))
                    .collect(),
            ),
            TypeDefKind::List(element) => Shape::List(*element),
            TypeDefKind::Variant(variant) => sum(
                variant
                    .cases
                    .iter()
                    .map(|case| {
                        // The class has a field of this name already
                        let is_tag = case.name == "tag";
                        let name = if is_tag {
                            "tag_".to_owned()
                        } else {
                            camel(&case.name)
                        };
                        (name.into(), case.ty)
                    })
                    .collect(),
                bytes(variant.tag()),
                Form::Class,
            ),
            TypeDefKind::Option(value) => {
                if !self.has_absence(value)? {
                    return Err(unfit("an option in an option"));
                }
                let cases = vec![("none".into(), None), ("some".into(), Some(*value))];
                sum(cases, 1, Form::Present(1))
            }
            TypeDefKind::Result(result) => {
                let form = match (&result.ok, &result.err) {
                    (None, None) => Form::Success,
                    (Some(value), None) if self.has_absence(value)? => Form::Present(0),
                    (None, Some(value)) if self.has_absence(value)? => Form::Present(1),
                    _ => Form::Class,
                };
                let cases = vec![("ok".into(), result.ok), ("err".into(), result.err)];
                sum(cases, 1, form)
            }
            other => return Err(unfit(other.as_str())),
        })
    }

    /// Whether Java has a value to spare that means there is none.
    fn has_absence(&self, ty: &Type) -> Result<bool> {
        Ok(!matches!(
            self.shape(ty)?,
            Shape::Sum(Sum {
                form: Form::Success | Form::Present(_),
                ..
            })
        ))
    }

    fn resource(&self, id: TypeId) -> TypeId {
        match self.origin(&Type::Id(id)) {
            Type::Id(id) => id,
            _ => id,
        }
    }

    pub fn size(&self, ty: &Type) -> u32 {
        self.sizes.size(ty).size_wasm32() as u32
    }

    pub fn align(&self, ty: &Type) -> u32 {
        self.sizes.align(ty).align_wasm32() as u32
    }

    /// Where each field of a record starts.
    pub fn offsets<'a>(&self, types: impl IntoIterator<Item = &'a Type>) -> Vec<u32> {
        let offsets = self.sizes.field_offsets(types).into_iter();
        offsets.map(|(at, _)| at.size_wasm32() as u32).collect()
    }

    /// The size and alignment of values that follow each other.
    pub fn record<'a>(&self, types: impl IntoIterator<Item = &'a Type>) -> (u32, u32) {
        let info = self.sizes.record(types);
        (
            info.size.size_wasm32() as u32,
            info.align.align_wasm32() as u32,
        )
    }

    /// Where the value of a case starts, after the tag.
    pub fn payload_offset(&self, sum: &Sum) -> u32 {
        let types = sum.cases.iter().filter_map(|(_, ty)| ty.as_ref());
        let align = types.map(|ty| self.align(ty)).max().unwrap_or(1);
        sum.tag_bytes.next_multiple_of(align)
    }

    /// The class that stands for a type with fields.
    pub fn class(&self, ty: &Type) -> Result<String> {
        let Type::Id(id) = self.origin(ty) else {
            return Err(unfit("a type"));
        };
        let def = &self.resolve.types[id];
        if let (Some(name), TypeOwner::Interface(owner)) = (&def.name, def.owner) {
            let owner = self.resolve.interfaces[owner].name.as_deref().unwrap_or("");
            return Ok(format!("{PACKAGE}{}/{}", camel(owner), pascal(name)));
        }
        let parts = match &def.kind {
            TypeDefKind::Tuple(tuple) => tuple.types.iter().copied().map(Some).collect(),
            TypeDefKind::Result(result) => vec![result.ok, result.err],
            _ => return Err(unfit("a type without a name")),
        };
        let mut name = format!("{PACKAGE}of/");
        for part in parts {
            name.push_str(&match part {
                None => "None".to_owned(),
                Some(part) => self.short_name(&part)?,
            });
        }
        Ok(name)
    }

    fn short_name(&self, ty: &Type) -> Result<String> {
        let desc = self.desc(ty)?;
        let element = desc.trim_start_matches('[');
        let name = match element {
            "Z" => "Boolean",
            "B" => "Byte",
            "I" => "Int",
            "J" => "Long",
            "F" => "Float",
            "D" => "Double",
            _ => element
                .trim_end_matches(';')
                .rsplit('/')
                .next()
                .unwrap_or(""),
        };
        // Next to the same number that is always there
        let is_boxed = element.starts_with("Ljava/lang/") && name != "String";
        let prefix = if is_boxed { "Maybe" } else { "" };
        Ok(format!(
            "{prefix}{name}{}",
            "s".repeat(desc.len() - element.len())
        ))
    }

    /// The descriptor of a type in Java.
    pub fn desc(&self, ty: &Type) -> Result<String> {
        Ok(match self.shape(ty)? {
            Shape::Bool => "Z".to_owned(),
            Shape::Number(number) => match number.kind {
                Kind::Long => "J",
                Kind::Float => "F",
                Kind::Double => "D",
                _ => "I",
            }
            .to_owned(),
            Shape::Text => "Ljava/lang/String;".to_owned(),
            Shape::Handle { .. } => "I".to_owned(),
            Shape::Fields(_) => format!("L{};", self.class(ty)?),
            Shape::List(element) if self.is_bytes(&element)? => "[B".to_owned(),
            Shape::List(element) => format!("[{}", self.desc(&element)?),
            Shape::Sum(sum) => match sum.form {
                Form::Success => "Z".to_owned(),
                Form::Present(case) => match self.boxed(&sum, case)? {
                    Some((class, _)) => format!("L{class};"),
                    None => self.desc(&sum.value(case)?)?,
                },
                Form::Class => format!("L{};", self.class(ty)?),
            },
        })
    }

    pub fn is_bytes(&self, ty: &Type) -> Result<bool> {
        Ok(
            matches!(self.shape(ty)?, Shape::Number(number) if number.bytes == 1)
                && matches!(self.origin(ty), Type::U8 | Type::S8),
        )
    }

    /// The class that holds a number which may be absent, and the number's descriptor.
    pub fn boxed(&self, sum: &Sum, case: usize) -> Result<Option<(&'static str, &'static str)>> {
        let value = sum.value(case)?;
        Ok(match self.shape(&value)? {
            Shape::Bool => Some(("java/lang/Boolean", "Z")),
            Shape::Number(number) => Some(match number.kind {
                Kind::Long => ("java/lang/Long", "J"),
                Kind::Float => ("java/lang/Float", "F"),
                Kind::Double => ("java/lang/Double", "D"),
                _ => ("java/lang/Integer", "I"),
            }),
            _ => None,
        })
    }

    /// The descriptor of a function's method.
    pub fn signature(&self, function: &Function) -> Result<String> {
        let mut desc = "(".to_owned();
        for parameter in &function.params {
            desc.push_str(&self.desc(&parameter.ty)?);
        }
        desc.push(')');
        match &function.result {
            Some(result) => desc.push_str(&self.desc(result)?),
            None => desc.push('V'),
        }
        Ok(desc)
    }

    /// The functions behind a class's native methods, by their name.
    fn natives(&self, class: &str) -> Option<BTreeMap<String, Native<'_>>> {
        let types = &self.resolve.types;
        let constants = |names: Vec<&String>, of: fn(usize) -> i32| {
            let names = names.into_iter().enumerate();
            names
                .map(|(index, name)| (camel(name), Native::Constant(of(index))))
                .collect()
        };
        let id = match self.classes.get(class)? {
            Named::Functions(id) => {
                let functions = self.resolve.interfaces[*id].functions.values();
                let functions = functions.filter(|function| {
                    matches!(
                        function.kind,
                        FunctionKind::Freestanding | FunctionKind::AsyncFreestanding
                    )
                });
                return Some(
                    functions
                        .map(|function| (camel(&function.name), Native::Function(function)))
                        .collect(),
                );
            }
            Named::Type(id) => *id,
        };
        Some(match &types[id].kind {
            TypeDefKind::Enum(names) => constants(
                names.cases.iter().map(|case| &case.name).collect(),
                |index| index as i32,
            ),
            TypeDefKind::Flags(flags) if flags.flags.len() <= 32 => constants(
                flags.flags.iter().map(|flag| &flag.name).collect(),
                |index| 1 << index,
            ),
            TypeDefKind::Resource => {
                let TypeOwner::Interface(owner) = types[id].owner else {
                    return None;
                };
                let functions = self.resolve.interfaces[owner].functions.values();
                functions
                    .filter(|function| function.kind.resource() == Some(id))
                    .map(|function| (camel(function.item_name()), Native::Function(function)))
                    .collect()
            }
            _ => BTreeMap::new(),
        })
    }

    /// The function a native method stands for.
    pub fn native(&self, class: &str, name: &str, desc: &str) -> Result<Native<'_>> {
        let unknown = || {
            let class = class.replace('/', ".");
            Refusal::new(format!("{class}.{name}{desc} of the plugin interface"))
        };
        let mut natives = self.natives(class).ok_or_else(unknown)?;
        let native = natives.remove(name).ok_or_else(unknown)?;
        let fits = match &native {
            Native::Constant(_) => desc == "()I",
            Native::Function(function) => self.signature(function)? == desc,
        };
        fits.then_some(native).ok_or_else(unknown)
    }

    /// The key of the interface that has a function or resource.
    const fn key(owner: TypeOwner) -> Option<WorldKey> {
        match owner {
            TypeOwner::Interface(id) => Some(WorldKey::Interface(id)),
            _ => None,
        }
    }

    /// The module and name under which a function is imported.
    pub fn import_name(&self, class: &str, function: &Function) -> (String, String) {
        let key = match self.classes.get(class) {
            Some(Named::Functions(id)) => Some(WorldKey::Interface(*id)),
            Some(Named::Type(id)) => Self::key(self.resolve.types[*id].owner),
            None => None,
        };
        self.resolve.wasm_import_name(
            ManglingAndAbi::Legacy(LiftLowerAbi::Sync),
            WasmImport::Func {
                interface: key.as_ref(),
                func: function,
            },
        )
    }

    pub fn drop_name(&self, resource: TypeId) -> (String, String) {
        let key = Self::key(self.resolve.types[resource].owner);
        self.resolve.wasm_import_name(
            ManglingAndAbi::Legacy(LiftLowerAbi::Sync),
            WasmImport::ResourceIntrinsic {
                interface: key.as_ref(),
                resource,
                intrinsic: ResourceIntrinsic::ImportedDrop,
            },
        )
    }

    /// The functions the server can call.
    pub fn exports(&self) -> Vec<Export<'_>> {
        let mut found = Vec::new();
        for (key, item) in &self.resolve.worlds[self.world].exports {
            match item {
                WorldItem::Function(function) => found.push(Export {
                    interface: None,
                    function,
                    method: camel(&function.name),
                }),
                WorldItem::Interface { id, .. } => {
                    for function in self.resolve.interfaces[*id].functions.values() {
                        found.push(Export {
                            interface: Some(key),
                            function,
                            method: camel(&function.name),
                        });
                    }
                }
                WorldItem::Type { .. } => {}
            }
        }
        found
    }

    /// The name a function is exported under. Those that may wait can be called again meanwhile.
    pub fn export_name(&self, export: &Export<'_>) -> String {
        let abi = if export.function.kind.is_async() {
            LiftLowerAbi::AsyncStackful
        } else {
            LiftLowerAbi::Sync
        };
        self.resolve.wasm_export_name(
            ManglingAndAbi::Legacy(abi),
            WasmExport::Func {
                interface: export.interface,
                func: export.function,
                kind: WasmExportKind::Normal,
            },
        )
    }

    /// The function that takes the result of an export that may wait.
    pub fn return_name(&self, export: &Export<'_>) -> (String, String) {
        let (module, name, _) = export.function.task_return_import(
            &self.resolve,
            self.world,
            export.interface,
            Mangling::Legacy,
        );
        (module, name)
    }

    /// What a class that stands for something of the interface has.
    fn stand_in(&self, class: &str) -> Option<StandIn<'_>> {
        let mut made = StandIn::default();
        for (name, native) in self.natives(class).into_iter().flatten() {
            let (desc, parameters) = match native {
                Native::Constant(_) => ("()I".to_owned(), &[][..]),
                Native::Function(function) => match self.signature(function) {
                    Ok(desc) => (desc, &function.params[..]),
                    Err(_) => continue,
                },
            };
            made.natives.push((name, desc, parameters));
        }
        let id = match self.classes.get(class) {
            Some(Named::Type(id)) => id,
            Some(Named::Functions(_)) => return Some(made),
            None => self.tuples.get(class)?,
        };
        let fields = match self.shape(&Type::Id(*id)) {
            Ok(Shape::Fields(fields)) => fields,
            Ok(Shape::Sum(sum)) if sum.form == Form::Class => {
                made.fields.push(("tag".into(), "I".to_owned(), None));
                let names = sum.cases.iter().map(|(name, _)| name.to_uppercase().into());
                let constants = names.zip(0..);
                made.fields
                    .extend(constants.map(|(name, value)| (name, "I".to_owned(), Some(value))));
                let cases = sum.cases.into_iter();
                cases.filter_map(|(name, ty)| Some((name, ty?))).collect()
            }
            _ => Vec::new(),
        };
        let fields = fields.into_iter();
        made.fields
            .extend(fields.filter_map(|(name, ty)| Some((name, self.desc(&ty).ok()?, None))));
        Some(made)
    }

    /// The class that stands for something of the interface, as if javac had made it.
    pub fn made(&self, class: &str) -> Option<Class> {
        let stand_in = self.stand_in(class)?;
        let mut made = Class::made(class.into(), OBJECT.into(), Vec::new());
        made.fields = stand_in
            .fields
            .into_iter()
            .map(|(name, desc, constant)| Field {
                access: if constant.is_some() {
                    PUBLIC | STATIC
                } else {
                    PUBLIC
                },
                name,
                desc: desc.into(),
                constant: constant.map(Loadable::Int),
            })
            .collect();
        made.methods = stand_in
            .natives
            .into_iter()
            .map(|(name, desc, _)| Method {
                access: PUBLIC | STATIC | NATIVE,
                name: name.into(),
                desc: desc.into(),
                code: None,
                event_handler: None,
            })
            .collect();
        made.methods
            .push(method(PUBLIC, "<init>", "()V", vec![Insn::Return(None)]));
        Some(made)
    }

    /// The Java sources to compile the library against.
    pub fn sources(&self) -> BTreeMap<String, String> {
        let classes = self.classes.keys().chain(self.tuples.keys());
        let stand_ins = classes.filter_map(|class| Some((class, self.stand_in(class)?)));
        stand_ins
            .map(|(class, stand_in)| (format!("{class}.java"), self.source(class, &stand_in)))
            .collect()
    }

    fn source(&self, class: &str, stand_in: &StandIn<'_>) -> String {
        let (package, name) = class.rsplit_once('/').unwrap_or(("", class));
        let package = package.replace('/', ".");
        let mut source = format!("package {package};\n\npublic final class {name} {{\n");
        for (name, desc, constant) in &stand_in.fields {
            let ty = java_type(desc);
            let _ = match constant {
                Some(value) => writeln!(source, "    public static final {ty} {name} = {value};"),
                None => writeln!(source, "    public {ty} {name};"),
            };
        }
        for (name, desc, parameters) in &stand_in.natives {
            let Ok(signature) = crate::types::Signature::parse(desc) else {
                continue;
            };
            let types = signature.parameters.iter().zip(*parameters);
            let parameters: Vec<String> = types
                .map(|(desc, parameter)| {
                    let is_taken = matches!(
                        self.shape(&parameter.ty),
                        Ok(Shape::Handle { is_owned: true, .. })
                    );
                    let name = if is_taken {
                        // The caller must not use this handle again
                        camel(&format!("taken-{}", parameter.name))
                    } else {
                        camel(&parameter.name)
                    };
                    format!("{} {name}", java_type(desc))
                })
                .collect();
            let result = signature
                .result
                .as_deref()
                .map_or("void".to_owned(), java_type);
            let parameters = parameters.join(", ");
            let _ = writeln!(
                source,
                "    public static native {result} {name}({parameters});"
            );
        }
        source.push_str("}\n");
        source
    }
}

/// The fields with the values of constants, and the native methods, of a class.
#[derive(Default)]
struct StandIn<'a> {
    fields: Vec<(Arc<str>, String, Option<i32>)>,
    natives: Vec<(String, String, &'a [Param])>,
}

impl Sum {
    pub fn value(&self, case: usize) -> Result<Type> {
        let value = self.cases.get(case).and_then(|(_, ty)| *ty);
        value.ok_or_else(|| unfit("a case without a value"))
    }
}

fn java_type(desc: &str) -> String {
    let element = desc.trim_start_matches('[');
    let name = match element {
        "Z" => "boolean",
        "B" => "byte",
        "I" => "int",
        "J" => "long",
        "F" => "float",
        "D" => "double",
        _ => element.trim_start_matches('L').trim_end_matches(';'),
    };
    format!(
        "{}{}",
        name.replace('/', "."),
        "[]".repeat(desc.len() - element.len())
    )
}

/// Words no Java name can be.
const RESERVED: [&str; 53] = [
    "abstract",
    "assert",
    "boolean",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extends",
    "false",
    "final",
    "finally",
    "float",
    "for",
    "goto",
    "if",
    "implements",
    "import",
    "instanceof",
    "int",
    "interface",
    "long",
    "native",
    "new",
    "null",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "short",
    "static",
    "strictfp",
    "super",
    "switch",
    "synchronized",
    "this",
    "throw",
    "throws",
    "transient",
    "true",
    "try",
    "void",
    "volatile",
    "while",
];

/// The methods every object has, which no static method can be named after.
const OF_OBJECTS: [&str; 5] = ["getClass", "notify", "notifyAll", "toString", "hashCode"];

fn pascal(name: &str) -> String {
    let words = name.split('-').map(|word| {
        let mut letters = word.chars();
        let first = letters.next().map(|letter| letter.to_ascii_uppercase());
        first.into_iter().chain(letters).collect::<String>()
    });
    words.collect()
}

fn camel(name: &str) -> String {
    let name = pascal(name);
    let mut letters = name.chars();
    let first = letters.next().map(|letter| letter.to_ascii_lowercase());
    let mut name: String = first.into_iter().chain(letters).collect();
    if RESERVED.contains(&&*name) || OF_OBJECTS.contains(&&*name) {
        name.push('_');
    }
    name
}
