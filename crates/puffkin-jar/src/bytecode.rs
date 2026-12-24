//! Java's instructions, with what they refer to.

use std::{collections::BTreeMap, sync::Arc};

use crate::{
    Refusal,
    class::{Class, Code, Dynamic, Loadable, Member, Reader, Result, broken},
    types::{Element, Kind, desc_of_class},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stack {
    Pop,
    Pop2,
    Dup,
    DupX1,
    DupX2,
    Dup2,
    Dup2X1,
    Dup2X2,
    Swap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Math {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Neg,
    Shl,
    Shr,
    Ushr,
    And,
    Or,
    Xor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Condition {
    Eq,
    Ne,
    Lt,
    Ge,
    Gt,
    Le,
}

/// The two sides of a conditional branch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compare {
    IntZero,
    Ints,
    RefNull,
    Refs,
}

#[derive(Clone, Debug)]
pub enum Insn {
    Nop,
    Null,
    Const(Loadable),
    Load(Kind, u16),
    Store(Kind, u16),
    Increment(u16, i32),
    ArrayLoad(Element),
    ArrayStore(Element),
    ArrayLength,
    Stack(Stack),
    Math(Math, Kind),
    Convert(Kind, Kind),
    /// Cuts an int to the size of an array's element.
    Narrow(Element),
    CompareLongs,
    /// Whether a comparison with NaN gives 1 instead of -1.
    CompareFloats(Kind, bool),
    Branch(Compare, Condition, usize),
    Goto(usize),
    Switch(Vec<(i32, usize)>, usize),
    Return(Option<Kind>),
    Throw,
    GetField(Member),
    PutField(Member),
    GetStatic(Member),
    PutStatic(Member),
    /// Of a class or an interface.
    InvokeVirtual(Member),
    InvokeSpecial(Member),
    InvokeStatic(Member),
    InvokeDynamic(Box<Dynamic>),
    New(Arc<str>),
    /// An array of this type with the given number of sizes on the stack.
    NewArray(Arc<str>, u8),
    CheckCast(Arc<str>),
    InstanceOf(Arc<str>),
    Monitor,
}

impl Insn {
    /// Whether the instruction may throw. Code that cannot needs no handler.
    pub const fn may_throw(&self) -> bool {
        !matches!(
            self,
            Self::Nop
                | Self::Null
                | Self::Load(..)
                | Self::Store(..)
                | Self::Increment(..)
                | Self::Stack(_)
                | Self::Convert(..)
                | Self::Narrow(_)
                | Self::CompareLongs
                | Self::CompareFloats(..)
                | Self::Branch(..)
                | Self::Goto(_)
                | Self::Switch(..)
                | Self::Return(_)
                | Self::InstanceOf(_)
        )
    }

    /// Whether the next instruction is reached.
    pub const fn falls_through(&self) -> bool {
        !matches!(
            self,
            Self::Goto(_) | Self::Switch(..) | Self::Return(_) | Self::Throw
        )
    }
}

/// Instructions `start..end` whose exceptions `target` handles.
#[derive(Clone, Debug)]
pub struct Handler {
    pub start: usize,
    pub end: usize,
    pub target: usize,
    pub class: Option<Arc<str>>,
}

/// A method's instructions, with targets as places in the list.
#[derive(Clone, Debug, Default)]
pub struct Body {
    pub insns: Vec<Insn>,
    pub handlers: Vec<Handler>,
}

const KINDS: [Kind; 5] = [Kind::Int, Kind::Long, Kind::Float, Kind::Double, Kind::Ref];
const ELEMENTS: [Element; 8] = [
    Element::Int,
    Element::Long,
    Element::Float,
    Element::Double,
    Element::Ref,
    Element::Byte,
    Element::Char,
    Element::Short,
];
const CONDITIONS: [Condition; 6] = [
    Condition::Eq,
    Condition::Ne,
    Condition::Lt,
    Condition::Ge,
    Condition::Gt,
    Condition::Le,
];

struct Decoder<'a> {
    class: &'a Class,
    reader: Reader<'a>,
    size: usize,
}

impl Decoder<'_> {
    const fn position(&self) -> usize {
        self.size - self.reader.0.len()
    }

    fn i8(&mut self) -> Result<i32> {
        Ok(i32::from(self.reader.u8()?.cast_signed()))
    }

    fn i16(&mut self) -> Result<i32> {
        Ok(i32::from(self.reader.u16()?.cast_signed()))
    }

    fn i32(&mut self) -> Result<i32> {
        Ok(self.reader.u32()?.cast_signed())
    }

    fn local(&mut self, wide: bool) -> Result<u16> {
        if wide {
            self.reader.u16()
        } else {
            self.reader.u8().map(u16::from)
        }
    }

    fn member(&mut self) -> Result<Member> {
        self.class.pool.member(self.reader.u16()?)
    }

    fn class(&mut self) -> Result<Arc<str>> {
        self.class.pool.class(self.reader.u16()?)
    }

    fn switch(&mut self, start: usize, table: bool) -> Result<Insn> {
        let padding = (4 - self.position() % 4) % 4;
        self.reader.take(padding)?;
        let default = target(start, self.i32()?)?;
        let mut cases = Vec::new();
        if table {
            let (low, high) = (self.i32()?, self.i32()?);
            for value in low..=high {
                cases.push((value, target(start, self.i32()?)?));
            }
        } else {
            for _ in 0..self.i32()? {
                cases.push((self.i32()?, target(start, self.i32()?)?));
            }
        }
        Ok(Insn::Switch(cases, default))
    }

    /// The instruction at `start`, its targets as byte offsets.
    #[expect(
        clippy::too_many_lines,
        reason = "one arm for each group of instructions"
    )]
    fn next(&mut self, start: usize) -> Result<Insn> {
        use {Condition as C, Insn as I, Kind as K};
        let mut op = self.reader.u8()?;
        let wide = op == 196;
        if wide {
            op = self.reader.u8()?;
        }
        let int = |value| I::Const(Loadable::Int(value));
        let math = |math, op: u8| I::Math(math, KINDS[usize::from(op % 4)]);
        Ok(match op {
            0 => I::Nop,
            1 => I::Null,
            2..=8 => int(i32::from(op) - 3),
            9 | 10 => I::Const(Loadable::Long(i64::from(op) - 9)),
            11..=13 => I::Const(Loadable::Float(f32::from(op) - 11.0)),
            14 | 15 => I::Const(Loadable::Double(f64::from(op) - 14.0)),
            16 => int(self.i8()?),
            17 => int(self.i16()?),
            18 => {
                let index = u16::from(self.reader.u8()?);
                I::Const(self.class.pool.loadable(index)?)
            }
            19 | 20 => I::Const(self.class.pool.loadable(self.reader.u16()?)?),
            21..=25 => I::Load(KINDS[usize::from(op - 21)], self.local(wide)?),
            26..=45 => I::Load(KINDS[usize::from((op - 26) / 4)], u16::from((op - 26) % 4)),
            46..=53 => I::ArrayLoad(ELEMENTS[usize::from(op - 46)]),
            54..=58 => I::Store(KINDS[usize::from(op - 54)], self.local(wide)?),
            59..=78 => I::Store(KINDS[usize::from((op - 59) / 4)], u16::from((op - 59) % 4)),
            79..=86 => I::ArrayStore(ELEMENTS[usize::from(op - 79)]),
            87 => I::Stack(Stack::Pop),
            88 => I::Stack(Stack::Pop2),
            89 => I::Stack(Stack::Dup),
            90 => I::Stack(Stack::DupX1),
            91 => I::Stack(Stack::DupX2),
            92 => I::Stack(Stack::Dup2),
            93 => I::Stack(Stack::Dup2X1),
            94 => I::Stack(Stack::Dup2X2),
            95 => I::Stack(Stack::Swap),
            96..=99 => math(Math::Add, op),
            100..=103 => math(Math::Sub, op),
            104..=107 => math(Math::Mul, op),
            108..=111 => math(Math::Div, op),
            112..=115 => math(Math::Rem, op),
            116..=119 => math(Math::Neg, op),
            120..=131 => {
                const BITS: [Math; 6] = [
                    Math::Shl,
                    Math::Shr,
                    Math::Ushr,
                    Math::And,
                    Math::Or,
                    Math::Xor,
                ];
                let place = usize::from(op - 120);
                I::Math(BITS[place / 2], KINDS[place % 2])
            }
            132 => {
                let local = self.local(wide)?;
                let by = if wide { self.i16()? } else { self.i8()? };
                I::Increment(local, by)
            }
            133..=144 => {
                let (from, to) = (usize::from((op - 133) / 3), usize::from((op - 133) % 3));
                I::Convert(KINDS[from], KINDS[to + usize::from(to >= from)])
            }
            145 => I::Narrow(Element::Byte),
            146 => I::Narrow(Element::Char),
            147 => I::Narrow(Element::Short),
            148 => I::CompareLongs,
            149 | 150 => I::CompareFloats(K::Float, op == 150),
            151 | 152 => I::CompareFloats(K::Double, op == 152),
            153..=158 => {
                let to = target(start, self.i16()?)?;
                I::Branch(Compare::IntZero, CONDITIONS[usize::from(op - 153)], to)
            }
            159..=164 => {
                let to = target(start, self.i16()?)?;
                I::Branch(Compare::Ints, CONDITIONS[usize::from(op - 159)], to)
            }
            165 | 166 | 198 | 199 => {
                let sides = if op < 198 {
                    Compare::Refs
                } else {
                    Compare::RefNull
                };
                let condition = if op == 165 || op == 198 { C::Eq } else { C::Ne };
                I::Branch(sides, condition, target(start, self.i16()?)?)
            }
            167 => I::Goto(target(start, self.i16()?)?),
            200 => I::Goto(target(start, self.i32()?)?),
            170 => self.switch(start, true)?,
            171 => self.switch(start, false)?,
            172..=176 => I::Return(Some(KINDS[usize::from(op - 172)])),
            177 => I::Return(None),
            178 => I::GetStatic(self.member()?),
            179 => I::PutStatic(self.member()?),
            180 => I::GetField(self.member()?),
            181 => I::PutField(self.member()?),
            182 => I::InvokeVirtual(self.member()?),
            183 => I::InvokeSpecial(self.member()?),
            184 => I::InvokeStatic(self.member()?),
            185 => {
                let member = self.member()?;
                self.reader.take(2)?;
                I::InvokeVirtual(member)
            }
            186 => {
                let site = self.class.dynamic(self.reader.u16()?)?;
                self.reader.take(2)?;
                I::InvokeDynamic(Box::new(site))
            }
            187 => I::New(self.class()?),
            188 => {
                const TYPES: [&str; 8] = ["[Z", "[C", "[F", "[D", "[B", "[S", "[I", "[J"];
                let code = usize::from(self.reader.u8()?);
                let desc = code.checked_sub(4).and_then(|code| TYPES.get(code));
                I::NewArray((*desc.ok_or_else(|| broken())?).into(), 1)
            }
            189 => I::NewArray(format!("[{}", desc_of_class(&self.class()?)).into(), 1),
            190 => I::ArrayLength,
            191 => I::Throw,
            192 => I::CheckCast(self.class()?),
            193 => I::InstanceOf(self.class()?),
            194 | 195 => I::Monitor,
            197 => I::NewArray(self.class()?, self.reader.u8()?),
            _ => return Err(Refusal::new("an instruction of very old Java versions")),
        })
    }
}

fn target(start: usize, by: i32) -> Result<usize> {
    start
        .checked_add_signed(by as isize)
        .ok_or_else(|| broken())
}

impl Body {
    pub fn decode(class: &Class, code: &Code) -> Result<Self> {
        let (bytes, handlers) = match code {
            Code::Bytes(bytes, handlers) => (bytes, handlers),
            Code::Ready(body) => return Ok(body.clone()),
        };
        let mut decoder = Decoder {
            class,
            reader: Reader(bytes),
            size: bytes.len(),
        };
        let mut insns = Vec::new();
        let mut places = BTreeMap::new();
        while !decoder.reader.0.is_empty() {
            let start = decoder.position();
            places.insert(start, insns.len());
            insns.push(decoder.next(start)?);
        }
        places.insert(bytes.len(), insns.len());
        let place = |offset: usize| places.get(&offset).copied().ok_or_else(|| broken());
        for insn in &mut insns {
            match insn {
                Insn::Branch(_, _, to) | Insn::Goto(to) => *to = place(*to)?,
                Insn::Switch(cases, default) => {
                    *default = place(*default)?;
                    for (_, to) in cases {
                        *to = place(*to)?;
                    }
                }
                _ => {}
            }
        }
        let handlers = handlers.iter().map(|handler| {
            Ok(Handler {
                start: place(handler.start.into())?,
                end: place(handler.end.into())?,
                target: place(handler.target.into())?,
                class: handler.class.clone(),
            })
        });
        Ok(Self {
            handlers: handlers.collect::<Result<_>>()?,
            insns,
        })
    }
}
