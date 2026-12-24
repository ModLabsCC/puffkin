//! Reads Java class files.

use std::sync::Arc;

use crate::{Refusal, bytecode::Body};

pub type Result<T> = std::result::Result<T, Refusal>;

pub const STATIC: u16 = 0x0008;
pub const INTERFACE: u16 = 0x0200;
pub const ABSTRACT: u16 = 0x0400;
pub const NATIVE: u16 = 0x0100;
pub const PUBLIC: u16 = 0x0001;
pub const PRIVATE: u16 = 0x0002;
const PROTECTED: u16 = 0x0004;
pub const SYNTHETIC: u16 = 0x1000;

#[derive(Clone, Debug)]
enum Constant {
    Text(Arc<str>),
    Int(i32),
    Float(f32),
    Long(i64),
    Double(f64),
    /// A class, string or method type: the index of its text.
    Named(u8, u16),
    /// A field, method, name with type or dynamic call site.
    Pair(u8, u16, u16),
    Handle(u8, u16),
    /// The second half of a long or double, and entry zero.
    Unusable,
}

const CLASS: u8 = 7;
const STRING: u8 = 8;
const NAME_AND_TYPE: u8 = 12;
const METHOD_TYPE: u8 = 16;
const INVOKE_DYNAMIC: u8 = 18;

/// A field or method that code refers to.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Member {
    pub class: Arc<str>,
    pub name: Arc<str>,
    pub desc: Arc<str>,
}

impl std::fmt::Display for Member {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}{}", self.class, self.name, self.desc)
    }
}

/// What a method handle constant does with its member.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandleKind {
    Field,
    Virtual,
    Static,
    Special,
    New,
}

#[derive(Clone, Debug)]
pub enum Loadable {
    Int(i32),
    Float(f32),
    Long(i64),
    Double(f64),
    Text(Arc<str>),
    Class(Arc<str>),
    MethodType(Arc<str>),
    Handle(HandleKind, Member),
}

/// A call site whose target a bootstrap method decides.
#[derive(Clone, Debug)]
pub struct Dynamic {
    pub bootstrap: Member,
    pub arguments: Vec<Loadable>,
    pub name: Arc<str>,
    pub desc: Arc<str>,
}

#[derive(Debug, Default)]
pub struct Pool(Vec<Constant>);

impl Pool {
    fn at(&self, index: u16) -> Result<&Constant> {
        self.0.get(usize::from(index)).ok_or_else(|| broken())
    }

    pub fn text(&self, index: u16) -> Result<Arc<str>> {
        match self.at(index)? {
            Constant::Text(text) => Ok(text.clone()),
            _ => Err(broken()),
        }
    }

    pub fn class(&self, index: u16) -> Result<Arc<str>> {
        match self.at(index)? {
            Constant::Named(CLASS, name) => self.text(*name),
            _ => Err(broken()),
        }
    }

    fn name_and_type(&self, index: u16) -> Result<(Arc<str>, Arc<str>)> {
        match self.at(index)? {
            Constant::Pair(NAME_AND_TYPE, name, desc) => Ok((self.text(*name)?, self.text(*desc)?)),
            _ => Err(broken()),
        }
    }

    pub fn member(&self, index: u16) -> Result<Member> {
        match self.at(index)? {
            Constant::Pair(9..=11, class, member) => {
                let (name, desc) = self.name_and_type(*member)?;
                Ok(Member {
                    class: self.class(*class)?,
                    name,
                    desc,
                })
            }
            _ => Err(broken()),
        }
    }

    pub fn loadable(&self, index: u16) -> Result<Loadable> {
        Ok(match self.at(index)? {
            Constant::Int(value) => Loadable::Int(*value),
            Constant::Float(value) => Loadable::Float(*value),
            Constant::Long(value) => Loadable::Long(*value),
            Constant::Double(value) => Loadable::Double(*value),
            Constant::Named(CLASS, name) => Loadable::Class(self.text(*name)?),
            Constant::Named(STRING, text) => Loadable::Text(self.text(*text)?),
            Constant::Named(METHOD_TYPE, desc) => Loadable::MethodType(self.text(*desc)?),
            Constant::Handle(kind, member) => {
                let kind = match kind {
                    1..=4 => HandleKind::Field,
                    5 | 9 => HandleKind::Virtual,
                    6 => HandleKind::Static,
                    7 => HandleKind::Special,
                    8 => HandleKind::New,
                    _ => return Err(broken()),
                };
                Loadable::Handle(kind, self.member(*member)?)
            }
            _ => return Err(Refusal::new("a constant that is made at runtime")),
        })
    }
}

#[derive(Debug)]
pub struct Handler {
    pub start: u16,
    pub end: u16,
    pub target: u16,
    /// The exception's class, none for `finally`.
    pub class: Option<Arc<str>>,
}

#[derive(Debug)]
pub enum Code {
    Bytes(Vec<u8>, Vec<Handler>),
    /// Of a method the converter made.
    Ready(Body),
}

/// `@EventHandler` with its settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventHandler {
    pub priority: Arc<str>,
    pub ignore_cancelled: bool,
}

#[derive(Debug)]
pub struct Method {
    pub access: u16,
    pub name: Arc<str>,
    pub desc: Arc<str>,
    pub code: Option<Code>,
    pub event_handler: Option<EventHandler>,
}

impl Method {
    pub const fn is_static(&self) -> bool {
        self.access & STATIC != 0
    }

    pub const fn is_private(&self) -> bool {
        self.access & PRIVATE != 0
    }

    pub const fn is_public(&self) -> bool {
        self.access & PUBLIC != 0
    }

    pub const fn is_abstract(&self) -> bool {
        self.access & ABSTRACT != 0
    }

    /// Whether only classes of the same package see it.
    pub const fn is_of_package(&self) -> bool {
        self.access & (PUBLIC | PRIVATE | PROTECTED) == 0
    }
}

#[derive(Debug)]
pub struct Field {
    pub access: u16,
    pub name: Arc<str>,
    pub desc: Arc<str>,
    /// The value of a `static final` constant.
    pub constant: Option<Loadable>,
}

#[derive(Debug)]
pub struct Class {
    pub access: u16,
    pub name: Arc<str>,
    pub super_name: Arc<str>,
    pub interfaces: Vec<Arc<str>>,
    pub fields: Vec<Field>,
    pub methods: Vec<Method>,
    pub pool: Pool,
    bootstraps: Vec<(Loadable, Vec<u16>)>,
}

impl Class {
    /// A class the converter makes, or an array type.
    pub fn made(name: Arc<str>, super_name: Arc<str>, interfaces: Vec<Arc<str>>) -> Self {
        Self {
            access: PUBLIC | SYNTHETIC,
            name,
            super_name,
            interfaces,
            fields: Vec::new(),
            methods: Vec::new(),
            pool: Pool::default(),
            bootstraps: Vec::new(),
        }
    }

    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut r = Reader(bytes);
        if r.u32()? != 0xCAFE_BABE {
            return Err(broken());
        }
        r.take(4)?;
        let pool = read_pool(&mut r)?;
        let access = r.u16()?;
        let name = pool.class(r.u16()?)?;
        let super_name = match r.u16()? {
            // Only java.lang.Object has none
            0 => "".into(),
            index => pool.class(index)?,
        };
        let interfaces = r.list(|r| pool.class(r.u16()?))?;
        let fields = r.list(|r| read_field(r, &pool))?;
        let methods = r.list(|r| read_method(r, &pool))?;
        let mut bootstraps = Vec::new();
        r.attributes(&pool, |name, mut r| {
            if name == "BootstrapMethods" {
                bootstraps = r.list(|r| Ok((pool.loadable(r.u16()?)?, r.list(Reader::u16)?)))?;
            }
            Ok(())
        })?;
        Ok(Self {
            access,
            name,
            super_name,
            interfaces,
            fields,
            methods,
            pool,
            bootstraps,
        })
    }

    pub const fn is_interface(&self) -> bool {
        self.access & INTERFACE != 0
    }

    pub fn method(&self, name: &str, desc: &str) -> Option<&Method> {
        let mut methods = self.methods.iter();
        methods.find(|m| &*m.name == name && &*m.desc == desc)
    }

    pub fn dynamic(&self, index: u16) -> Result<Dynamic> {
        let Constant::Pair(INVOKE_DYNAMIC, bootstrap, member) = self.pool.at(index)? else {
            return Err(broken());
        };
        let (name, desc) = self.pool.name_and_type(*member)?;
        let (handle, arguments) = self
            .bootstraps
            .get(usize::from(*bootstrap))
            .ok_or_else(|| broken())?;
        let Loadable::Handle(HandleKind::Static, bootstrap) = handle else {
            return Err(Refusal::new("an unusual bootstrap method"));
        };
        let arguments = arguments.iter().map(|index| self.pool.loadable(*index));
        Ok(Dynamic {
            bootstrap: bootstrap.clone(),
            arguments: arguments.collect::<Result<_>>()?,
            name,
            desc,
        })
    }
}

#[track_caller]
pub fn broken() -> Refusal {
    Refusal::new(format!(
        "a broken class file at {}",
        std::panic::Location::caller()
    ))
}

pub struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    pub fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count).ok_or_else(|| broken())?;
        self.0 = rest;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        self.take(N)?.try_into().map_err(|_| broken())
    }

    pub fn u8(&mut self) -> Result<u8> {
        self.array().map(|[byte]| byte)
    }

    pub fn u16(&mut self) -> Result<u16> {
        self.array().map(u16::from_be_bytes)
    }

    pub fn u32(&mut self) -> Result<u32> {
        self.array().map(u32::from_be_bytes)
    }

    fn u64(&mut self) -> Result<u64> {
        self.array().map(u64::from_be_bytes)
    }

    fn list<T>(&mut self, mut read: impl FnMut(&mut Self) -> Result<T>) -> Result<Vec<T>> {
        let count = self.u16()?;
        (0..count).map(|_| read(self)).collect()
    }

    fn attributes(
        &mut self,
        pool: &Pool,
        mut each: impl FnMut(&str, Self) -> Result<()>,
    ) -> Result<()> {
        for _ in 0..self.u16()? {
            let name = pool.text(self.u16()?)?;
            let size = self.u32()? as usize;
            each(&name, Reader(self.take(size)?))?;
        }
        Ok(())
    }
}

fn read_pool(r: &mut Reader<'_>) -> Result<Pool> {
    let count = usize::from(r.u16()?);
    let mut pool = vec![Constant::Unusable];
    while pool.len() < count {
        let tag = r.u8()?;
        let constant = match tag {
            1 => {
                let size = usize::from(r.u16()?);
                Constant::Text(modified_utf8(r.take(size)?)?)
            }
            3 => Constant::Int(r.u32()?.cast_signed()),
            4 => Constant::Float(f32::from_bits(r.u32()?)),
            5 => Constant::Long(r.u64()?.cast_signed()),
            6 => Constant::Double(f64::from_bits(r.u64()?)),
            CLASS | STRING | METHOD_TYPE | 19 | 20 => Constant::Named(tag, r.u16()?),
            9..=NAME_AND_TYPE | 17 | INVOKE_DYNAMIC => Constant::Pair(tag, r.u16()?, r.u16()?),
            15 => Constant::Handle(r.u8()?, r.u16()?),
            _ => return Err(broken()),
        };
        pool.push(constant);
        if matches!(tag, 5 | 6) {
            pool.push(Constant::Unusable);
        }
    }
    Ok(Pool(pool))
}

/// Decodes the class file's UTF-8, which has zero in two bytes and surrogates one by one.
fn modified_utf8(bytes: &[u8]) -> Result<Arc<str>> {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return Ok(text.into());
    }
    let mut units = Vec::with_capacity(bytes.len());
    let mut rest = bytes.iter().map(|byte| u16::from(*byte));
    while let Some(first) = rest.next() {
        let mut more = || rest.next().map(|byte| byte & 0x3F).ok_or_else(|| broken());
        units.push(match first {
            0x00..=0x7F => first,
            0xC0..=0xDF => (first & 0x1F) << 6 | more()?,
            0xE0..=0xEF => (first & 0x0F) << 12 | more()? << 6 | more()?,
            _ => return Err(broken()),
        });
    }
    let text = String::from_utf16(&units);
    Ok(text
        .map_err(|_| Refusal::new("a text with half a character"))?
        .into())
}

fn read_field(r: &mut Reader<'_>, pool: &Pool) -> Result<Field> {
    let (access, name, desc) = (r.u16()?, pool.text(r.u16()?)?, pool.text(r.u16()?)?);
    let mut constant = None;
    r.attributes(pool, |name, mut r| {
        if name == "ConstantValue" {
            constant = Some(pool.loadable(r.u16()?)?);
        }
        Ok(())
    })?;
    Ok(Field {
        access,
        name,
        desc,
        constant: constant.filter(|_| access & STATIC != 0),
    })
}

fn read_method(r: &mut Reader<'_>, pool: &Pool) -> Result<Method> {
    let (access, name, desc) = (r.u16()?, pool.text(r.u16()?)?, pool.text(r.u16()?)?);
    let mut code = None;
    let mut event_handler = None;
    r.attributes(pool, |name, mut r| {
        match name {
            "Code" => {
                r.take(4)?;
                let size = r.u32()? as usize;
                let bytes = r.take(size)?.to_vec();
                let handlers = r.list(|r| {
                    Ok(Handler {
                        start: r.u16()?,
                        end: r.u16()?,
                        target: r.u16()?,
                        class: match r.u16()? {
                            0 => None,
                            index => Some(pool.class(index)?),
                        },
                    })
                })?;
                code = Some(Code::Bytes(bytes, handlers));
            }
            "RuntimeVisibleAnnotations" => {
                r.list(|r| read_annotation(r, pool, &mut event_handler))?;
            }
            _ => {}
        }
        Ok(())
    })?;
    Ok(Method {
        access,
        name,
        desc,
        code,
        event_handler,
    })
}

fn read_annotation(
    r: &mut Reader<'_>,
    pool: &Pool,
    event_handler: &mut Option<EventHandler>,
) -> Result<()> {
    let class = pool.text(r.u16()?)?;
    let mut found = EventHandler {
        priority: "NORMAL".into(),
        ignore_cancelled: false,
    };
    r.list(|r| {
        let name = pool.text(r.u16()?)?;
        match (&*name, read_element(r, pool)?) {
            ("priority", Element::Enum(value)) => found.priority = value,
            ("ignoreCancelled", Element::Int(value)) => found.ignore_cancelled = value != 0,
            _ => {}
        }
        Ok(())
    })?;
    if &*class == "Lorg/bukkit/event/EventHandler;" {
        *event_handler = Some(found);
    }
    Ok(())
}

enum Element {
    Int(i32),
    Enum(Arc<str>),
    Other,
}

fn read_element(r: &mut Reader<'_>, pool: &Pool) -> Result<Element> {
    Ok(match r.u8()? {
        b'e' => {
            r.u16()?;
            Element::Enum(pool.text(r.u16()?)?)
        }
        b'@' => {
            read_annotation(r, pool, &mut None)?;
            Element::Other
        }
        b'[' => {
            r.list(|r| read_element(r, pool))?;
            Element::Other
        }
        b's' | b'c' => {
            r.u16()?;
            Element::Other
        }
        _ => match pool.at(r.u16()?)? {
            Constant::Int(value) => Element::Int(*value),
            _ => Element::Other,
        },
    })
}
