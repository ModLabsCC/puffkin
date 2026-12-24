//! Turns one method into a WebAssembly function.
//!
//! Java's locals and the places on its stack become WebAssembly locals, one for each kind of
//! value that is ever in them. Wasmtime keeps them in registers where it can.

use std::collections::HashMap;

use wasm_encoder::{
    BlockType, Catch, Function, HeapType, Instruction as W, RefType, StorageType, ValType,
};

use crate::{
    Refusal,
    bytecode::{Body, Compare, Condition, Insn, Math},
    class::{Loadable, Member, Result, broken},
    constants,
    flow::{Flow, shuffle, step},
    module::{Aux, Module, OBJECT_TYPE, TAG, array_type, raw_type, reference, value_type},
    program::{ClassId, MethodId, is_array_copy},
    types::{Element, Kind, Signature},
};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Slot {
    Local(u16, Kind),
    Stack(usize, Kind),
    /// An array's content while it is used.
    Raw(Element),
    Caught,
}

/// A place code can jump to, by how deep the blocks around it are.
#[derive(Clone, Copy)]
struct Label {
    block: usize,
    is_loop: bool,
    depth: u32,
}

pub struct Builder<'m, 'p> {
    pub module: &'m mut Module<'p>,
    pub code: Vec<W<'static>>,
    slots: HashMap<Slot, u32>,
    locals: Vec<ValType>,
    parameters: u32,
    depth: u32,
    labels: Vec<Label>,
}

struct Java<'a> {
    class: ClassId,
    body: &'a Body,
    flow: Flow,
    /// Whether local 0 is `this` everywhere.
    has_this: bool,
}

impl<'m, 'p> Builder<'m, 'p> {
    pub fn new(module: &'m mut Module<'p>, parameters: usize) -> Self {
        Self {
            module,
            code: Vec::new(),
            slots: HashMap::new(),
            locals: Vec::new(),
            parameters: parameters as u32,
            depth: 0,
            labels: Vec::new(),
        }
    }

    pub fn finish(self) -> Function {
        let mut function = Function::new_with_locals_types(self.locals);
        for insn in &self.code {
            function.instruction(insn);
        }
        function.instruction(&W::End);
        function
    }

    pub fn put(&mut self, insns: impl IntoIterator<Item = W<'static>>) {
        self.code.extend(insns);
    }

    /// Another local of the function.
    pub fn local(&mut self, kind: ValType) -> u32 {
        self.locals.push(kind);
        self.parameters + self.locals.len() as u32 - 1
    }

    fn slot(&mut self, slot: Slot) -> u32 {
        if let Some(local) = self.slots.get(&slot) {
            return *local;
        }
        let local = self.local(match slot {
            Slot::Local(_, kind) | Slot::Stack(_, kind) => value_type(kind),
            Slot::Raw(element) => ValType::Ref(RefType {
                nullable: true,
                heap_type: HeapType::Concrete(raw_type(element)),
            }),
            Slot::Caught => reference(),
        });
        self.slots.insert(slot, local);
        local
    }

    pub fn call(&mut self, aux: Aux) -> Result<()> {
        let function = self.module.aux(aux)?;
        self.put([W::Call(function)]);
        Ok(())
    }

    pub fn call_helper(&mut self, name: &str) -> Result<()> {
        let function = self.module.helper(name)?;
        self.put([W::Call(function)]);
        Ok(())
    }

    /// Opens a block that runs when the int on the stack is not 0.
    pub fn open_if(&mut self) {
        self.put([W::If(BlockType::Empty)]);
        self.depth += 1;
    }

    pub fn close(&mut self) {
        self.put([W::End]);
        self.depth -= 1;
    }

    pub fn check_object(&mut self, local: u32) -> Result<()> {
        self.put([W::LocalGet(local), W::RefIsNull]);
        self.open_if();
        self.call_helper("noObject")?;
        self.close();
        Ok(())
    }

    /// Runs the initializer of `class` when nothing did yet.
    pub fn initialize(&mut self, class: ClassId) -> Result<()> {
        if let Some(state) = self.module.initializer_state(class) {
            self.put([W::GlobalGet(state), W::I32Const(1), W::I32Ne]);
            self.open_if();
            self.call(Aux::Initialize(class))?;
            self.close();
        }
        Ok(())
    }

    /// Pushes whether the object on the stack is of class `of`; null is not.
    pub fn is_of(&mut self, of: ClassId) -> Result<()> {
        match self.module.struct_test(of) {
            Some(test) => self.put([W::RefTestNonNull(HeapType::Concrete(test))]),
            None => self.call(Aux::Is(of))?,
        }
        Ok(())
    }

    pub fn java(mut self, id: MethodId, body: &Body) -> Result<Function> {
        let method = &self.module.program.methods[id.0];
        let (class, is_static) = (method.class, method.is_static);
        let mut kinds = method.signature.kinds();
        if !is_static {
            kinds.insert(0, Kind::Ref);
        }
        let mut place = 0;
        for (index, kind) in kinds.into_iter().enumerate() {
            self.slots.insert(Slot::Local(place, kind), index as u32);
            place += 1 + u16::from(kind.is_wide());
        }
        let is_this_set = body
            .insns
            .iter()
            .any(|insn| matches!(insn, Insn::Store(Kind::Ref, 0)));
        let java = Java {
            class,
            body,
            flow: Flow::new(body)?,
            has_this: !is_static && !is_this_set,
        };
        self.tree(&java, 0)?;
        self.put([W::Unreachable]);
        Ok(self.finish())
    }

    /// Writes a block and all blocks that are only reached through it.
    fn tree(&mut self, java: &Java<'_>, block: usize) -> Result<()> {
        let is_loop = java.flow.blocks[block].is_loop;
        if is_loop {
            self.put([W::Loop(BlockType::Empty)]);
            self.depth += 1;
            self.labels.push(Label {
                block,
                is_loop: true,
                depth: self.depth,
            });
        }
        let children = &java.flow.blocks[block].children;
        let merges: Vec<usize> = children
            .iter()
            .copied()
            .filter(|child| java.flow.blocks[*child].is_merge)
            .collect();
        for merge in &merges {
            self.put([W::Block(BlockType::Empty)]);
            self.depth += 1;
            self.labels.push(Label {
                block: *merge,
                is_loop: false,
                depth: self.depth,
            });
        }
        self.block(java, block)?;
        for merge in merges.iter().rev() {
            self.labels.pop();
            self.close();
            self.tree(java, *merge)?;
        }
        if is_loop {
            self.labels.pop();
            self.close();
            self.put([W::Unreachable]);
        }
        Ok(())
    }

    fn jump(&mut self, java: &Java<'_>, from: usize, to: usize) -> Result<()> {
        let is_back = java.flow.blocks[to].order <= java.flow.blocks[from].order;
        if !is_back && !java.flow.blocks[to].is_merge {
            return self.tree(java, to);
        }
        let mut labels = self.labels.iter().rev();
        let label = labels
            .find(|label| label.block == to && label.is_loop == is_back)
            .ok_or_else(|| broken())?;
        self.code.push(W::Br(self.depth - label.depth));
        Ok(())
    }

    fn block(&mut self, java: &Java<'_>, index: usize) -> Result<()> {
        let block = &java.flow.blocks[index];
        let mut stack = block.stack.clone().ok_or_else(|| broken())?;
        let insns = &java.body.insns[block.start..block.end];
        let last = insns.last().ok_or_else(|| broken())?;
        let ends = matches!(
            last,
            Insn::Branch(..) | Insn::Goto(_) | Insn::Switch(..) | Insn::Return(_)
        );
        let (straight, last) = insns.split_at(insns.len() - usize::from(ends));
        let guarded = !block.handlers.is_empty();
        if guarded {
            self.put([
                W::Block(BlockType::Empty),
                W::Block(BlockType::Result(reference())),
                W::TryTable(
                    BlockType::Empty,
                    vec![Catch::One { tag: TAG, label: 0 }].into(),
                ),
            ]);
            self.depth += 3;
        }
        let mut known = Known::default();
        for insn in straight {
            self.insn(java, insn, &stack, &mut known)?;
            step(insn, &mut stack)?;
        }
        if guarded {
            self.close();
            self.put([W::Br(1)]);
            self.close();
            let caught = self.slot(Slot::Caught);
            self.put([W::LocalSet(caught)]);
            let first = self.slot(Slot::Stack(0, Kind::Ref));
            let mut is_all = false;
            for (handler, class) in &block.handlers {
                let class = class
                    .as_ref()
                    .filter(|class| &***class != "java/lang/Throwable");
                if let Some(class) = class {
                    let class = self.module.program.class(class)?;
                    self.put([W::LocalGet(caught)]);
                    self.is_of(class)?;
                    self.open_if();
                }
                self.put([W::LocalGet(caught), W::LocalSet(first)]);
                self.jump(java, index, *handler)?;
                if class.is_some() {
                    self.close();
                } else {
                    is_all = true;
                    break;
                }
            }
            if !is_all {
                self.put([W::LocalGet(caught), W::Throw(TAG)]);
            }
            self.close();
        }
        match last.first() {
            Some(insn) => self.ending(java, index, insn, &stack),
            None if straight.last().is_some_and(Insn::falls_through) => {
                self.jump(java, index, next_block(java, index)?)
            }
            None => {
                self.put([W::Unreachable]);
                Ok(())
            }
        }
    }

    fn ending(&mut self, java: &Java<'_>, at: usize, insn: &Insn, stack: &[Kind]) -> Result<()> {
        let block_of = |insn: usize| {
            let mut blocks = java.flow.blocks.iter();
            blocks.position(|b| b.start == insn).ok_or_else(|| broken())
        };
        let mut from = stack.len();
        let mut pop = |builder: &mut Self| {
            from = from.checked_sub(1).ok_or_else(|| broken())?;
            Ok::<_, Refusal>(builder.slot(Slot::Stack(from, stack[from])))
        };
        match insn {
            Insn::Return(kind) => {
                if kind.is_some() {
                    let value = pop(self)?;
                    self.put([W::LocalGet(value)]);
                }
                self.put([W::Return]);
            }
            Insn::Goto(to) => self.jump(java, at, block_of(*to)?)?,
            Insn::Branch(sides, condition, to) => {
                let right = pop(self)?;
                match sides {
                    Compare::IntZero => {
                        self.put([W::LocalGet(right), W::I32Const(0), compare_ints(*condition)]);
                    }
                    Compare::Ints => {
                        let left = pop(self)?;
                        self.put([
                            W::LocalGet(left),
                            W::LocalGet(right),
                            compare_ints(*condition),
                        ]);
                    }
                    Compare::RefNull | Compare::Refs => {
                        if *sides == Compare::RefNull {
                            self.put([W::LocalGet(right), W::RefIsNull]);
                        } else {
                            let left = pop(self)?;
                            self.put([W::LocalGet(left), W::LocalGet(right), W::RefEq]);
                        }
                        if *condition == Condition::Ne {
                            self.put([W::I32Eqz]);
                        }
                    }
                }
                self.open_if();
                self.jump(java, at, block_of(*to)?)?;
                self.close();
                self.jump(java, at, next_block(java, at)?)?;
            }
            Insn::Switch(cases, default) => {
                let value = pop(self)?;
                self.switch(java, at, value, cases, *default, &block_of)?;
            }
            _ => return Err(broken()),
        }
        Ok(())
    }

    fn switch(
        &mut self,
        java: &Java<'_>,
        at: usize,
        value: u32,
        cases: &[(i32, usize)],
        default: usize,
        block_of: &impl Fn(usize) -> Result<usize>,
    ) -> Result<()> {
        // Every target gets a block of its own, whose end leads to it
        let mut targets: Vec<usize> = cases.iter().map(|case| case.1).collect();
        targets.push(default);
        targets.sort_unstable();
        targets.dedup();
        let label = |target: usize| targets.binary_search(&target).unwrap_or_default() as u32;
        for _ in &targets {
            self.put([W::Block(BlockType::Empty)]);
        }
        let low = cases.iter().map(|case| case.0).min().unwrap_or(0);
        let high = cases.iter().map(|case| case.0).max().unwrap_or(0);
        let span = i64::from(high) - i64::from(low) + 1;
        if span <= 16 + 4 * cases.len() as i64 {
            let mut table = vec![label(default); span as usize];
            for (value, target) in cases {
                table[(i64::from(*value) - i64::from(low)) as usize] = label(*target);
            }
            self.put([
                W::LocalGet(value),
                W::I32Const(low),
                W::I32Sub,
                W::BrTable(table.into(), label(default)),
            ]);
        } else {
            for (case, target) in cases {
                self.put([
                    W::LocalGet(value),
                    W::I32Const(*case),
                    W::I32Eq,
                    W::BrIf(label(*target)),
                ]);
            }
            self.put([W::Br(label(default))]);
        }
        self.depth += targets.len() as u32;
        for target in &targets {
            self.close();
            self.jump(java, at, block_of(*target)?)?;
        }
        Ok(())
    }

    /// Writes an instruction that stays in its block.
    #[expect(
        clippy::too_many_lines,
        reason = "one arm for each kind of instruction"
    )]
    fn insn(
        &mut self,
        java: &Java<'_>,
        insn: &Insn,
        stack: &[Kind],
        known: &mut Known,
    ) -> Result<()> {
        let top = stack.len();
        let operand = |builder: &mut Self, from_top: usize| {
            let index = top.checked_sub(from_top).ok_or_else(|| broken())?;
            let kind = *stack.get(index).ok_or_else(|| broken())?;
            Ok::<_, Refusal>(builder.slot(Slot::Stack(index, kind)))
        };
        known.forget_from(top);
        match insn {
            Insn::Nop => {}
            Insn::Null => {
                let to = self.slot(Slot::Stack(top, Kind::Ref));
                self.put([W::RefNull(HeapType::Concrete(OBJECT_TYPE)), W::LocalSet(to)]);
            }
            Insn::Const(constant) => {
                let kind = match constant {
                    Loadable::Int(value) => {
                        self.put([W::I32Const(*value)]);
                        Kind::Int
                    }
                    Loadable::Long(value) => {
                        self.put([W::I64Const(*value)]);
                        Kind::Long
                    }
                    Loadable::Float(value) => {
                        self.put([W::F32Const((*value).into())]);
                        Kind::Float
                    }
                    Loadable::Double(value) => {
                        self.put([W::F64Const((*value).into())]);
                        Kind::Double
                    }
                    Loadable::Text(text) => {
                        known.objects.push(top);
                        self.call(Aux::Text(text.clone()))?;
                        Kind::Ref
                    }
                    Loadable::Class(name) => {
                        known.objects.push(top);
                        let class = self.module.program.class(name)?;
                        let number = self.module.number(class);
                        self.put([W::I32Const(number)]);
                        self.call_helper("classOf")?;
                        Kind::Ref
                    }
                    _ => return Err(broken()),
                };
                let to = self.slot(Slot::Stack(top, kind));
                self.put([W::LocalSet(to)]);
            }
            Insn::Load(kind, index) => {
                if java.has_this && (*kind, *index) == (Kind::Ref, 0) {
                    known.objects.push(top);
                }
                let from = self.slot(Slot::Local(*index, *kind));
                let to = self.slot(Slot::Stack(top, *kind));
                self.put([W::LocalGet(from), W::LocalSet(to)]);
            }
            Insn::Store(kind, index) => {
                let from = operand(self, 1)?;
                let to = self.slot(Slot::Local(*index, *kind));
                self.put([W::LocalGet(from), W::LocalSet(to)]);
            }
            Insn::Increment(index, by) => {
                let local = self.slot(Slot::Local(*index, Kind::Int));
                self.put([
                    W::LocalGet(local),
                    W::I32Const(*by),
                    W::I32Add,
                    W::LocalSet(local),
                ]);
            }
            Insn::Stack(op) => {
                let (taken, left) = shuffle(*op, stack)?;
                let base = top - taken;
                for place in &left {
                    let from = self.slot(Slot::Stack(base + place, stack[base + place]));
                    self.put([W::LocalGet(from)]);
                }
                let objects: Vec<usize> = left
                    .iter()
                    .enumerate()
                    .filter(|(_, from)| known.objects.contains(&(base + **from)))
                    .map(|(to, _)| base + to)
                    .collect();
                known.forget_from(base);
                known.objects.extend(objects);
                for (to, from) in left.iter().enumerate().rev() {
                    let to = self.slot(Slot::Stack(base + to, stack[base + from]));
                    self.put([W::LocalSet(to)]);
                }
            }
            Insn::Math(op, kind) => self.math(*op, *kind, top)?,
            Insn::Convert(from, to) => {
                let value = operand(self, 1)?;
                let to_slot = self.slot(Slot::Stack(top - 1, *to));
                self.put([
                    W::LocalGet(value),
                    convert(*from, *to)?,
                    W::LocalSet(to_slot),
                ]);
            }
            Insn::Narrow(element) => {
                let value = operand(self, 1)?;
                self.put([W::LocalGet(value)]);
                self.narrow(*element);
                self.put([W::LocalSet(value)]);
            }
            Insn::CompareLongs => {
                let (left, right) = (operand(self, 2)?, operand(self, 1)?);
                let to = self.slot(Slot::Stack(top - 2, Kind::Int));
                let sides = [W::LocalGet(left), W::LocalGet(right)];
                self.put(sides.clone());
                self.put([W::I64GtS]);
                self.put(sides);
                self.put([W::I64LtS, W::I32Sub, W::LocalSet(to)]);
            }
            Insn::CompareFloats(kind, nan_is_greater) => {
                let (left, right) = (operand(self, 2)?, operand(self, 1)?);
                let to = self.slot(Slot::Stack(top - 2, Kind::Int));
                let (eq, lt, gt) = if *kind == Kind::Float {
                    (W::F32Eq, W::F32Lt, W::F32Gt)
                } else {
                    (W::F64Eq, W::F64Lt, W::F64Gt)
                };
                let sides = [W::LocalGet(left), W::LocalGet(right)];
                if *nan_is_greater {
                    // 1 - equal - 2 * less
                    self.put([W::I32Const(1)]);
                    self.put(sides.clone());
                    self.put([eq, W::I32Sub]);
                    self.put(sides);
                    self.put([lt, W::I32Const(1), W::I32Shl, W::I32Sub]);
                } else {
                    // equal + 2 * greater - 1
                    self.put(sides.clone());
                    self.put([eq]);
                    self.put(sides);
                    self.put([gt, W::I32Const(1), W::I32Shl, W::I32Add]);
                    self.put([W::I32Const(1), W::I32Sub]);
                }
                self.put([W::LocalSet(to)]);
            }
            Insn::Throw => {
                let value = operand(self, 1)?;
                self.check_object(value)?;
                self.put([W::LocalGet(value), W::Throw(TAG)]);
            }
            Insn::Monitor => {
                // There is one thread
                let value = operand(self, 1)?;
                self.check_object(value)?;
            }
            Insn::ArrayLength => {
                let array = operand(self, 1)?;
                self.check_object(array)?;
                let to = self.slot(Slot::Stack(top - 1, Kind::Int));
                self.put([W::LocalGet(array)]);
                self.call(Aux::ArrayLength)?;
                self.put([W::LocalSet(to)]);
            }
            Insn::ArrayLoad(element) => {
                let (array, index) = (operand(self, 2)?, operand(self, 1)?);
                let raw = self.raw(*element, array, index)?;
                known.forget_from(top - 2);
                let to = self.slot(Slot::Stack(top - 2, element.kind()));
                self.put([W::LocalGet(raw), W::LocalGet(index)]);
                self.array_get(*element);
                self.put([W::LocalSet(to)]);
            }
            Insn::ArrayStore(element) => {
                let array = operand(self, 3)?;
                let (index, value) = (operand(self, 2)?, operand(self, 1)?);
                let raw = self.raw(*element, array, index)?;
                if *element == Element::Ref {
                    self.put([W::LocalGet(array), W::LocalGet(value)]);
                    self.call(Aux::CheckElement)?;
                }
                self.put([
                    W::LocalGet(raw),
                    W::LocalGet(index),
                    W::LocalGet(value),
                    W::ArraySet(raw_type(*element)),
                ]);
            }
            Insn::GetField(member) => {
                let object = operand(self, 1)?;
                if !known.objects.contains(&(top - 1)) {
                    self.check_object(object)?;
                }
                let kind = Kind::of(&member.desc).ok_or_else(|| broken())?;
                let to = self.slot(Slot::Stack(top - 1, kind));
                self.put([W::LocalGet(object)]);
                self.get_field(member)?;
                known.forget_from(top - 1);
                self.put([W::LocalSet(to)]);
            }
            Insn::PutField(member) => {
                let (object, value) = (operand(self, 2)?, operand(self, 1)?);
                if !known.objects.contains(&(top - 2)) {
                    self.check_object(object)?;
                }
                self.put([W::LocalGet(object)]);
                let (class, field, _) = self.module.field(member)?;
                self.put([
                    W::RefCastNonNull(HeapType::Concrete(class)),
                    W::LocalGet(value),
                    W::StructSet {
                        struct_type_index: class,
                        field_index: field,
                    },
                ]);
            }
            Insn::GetStatic(member) => {
                let kind = Kind::of(&member.desc).ok_or_else(|| broken())?;
                self.initialize_for(java, member)?;
                let to = self.slot(Slot::Stack(top, kind));
                match self.module.constant_text(member)? {
                    Some(text) => self.call(Aux::Text(text))?,
                    None if self.enum_constant(member)? => {}
                    None => {
                        let global = self.module.static_field(member)?;
                        self.put([W::GlobalGet(global)]);
                    }
                }
                self.put([W::LocalSet(to)]);
            }
            Insn::PutStatic(member) => {
                self.initialize_for(java, member)?;
                let value = operand(self, 1)?;
                let global = self.module.static_field(member)?;
                self.put([W::LocalGet(value), W::GlobalSet(global)]);
            }
            Insn::New(name) => {
                let class = self.module.program.class(name)?;
                if !self.module.program.is_subclass(java.class, class) {
                    self.initialize(class)?;
                }
                let to = self.slot(Slot::Stack(top, Kind::Ref));
                self.new_object(class, to);
                known.objects.push(top);
            }
            Insn::NewArray(desc, sizes) => {
                let sizes = usize::from(*sizes);
                let base = top.checked_sub(sizes).ok_or_else(|| broken())?;
                for place in base..top {
                    let size = self.slot(Slot::Stack(place, Kind::Int));
                    self.put([W::LocalGet(size)]);
                }
                self.call(Aux::NewArray(desc.clone(), sizes as u32))?;
                let to = self.slot(Slot::Stack(base, Kind::Ref));
                self.put([W::LocalSet(to)]);
                known.forget_from(base);
                known.objects.push(base);
            }
            Insn::InstanceOf(name) => {
                let class = self.module.program.class(name)?;
                let value = operand(self, 1)?;
                let to = self.slot(Slot::Stack(top - 1, Kind::Int));
                self.put([W::LocalGet(value)]);
                self.is_of(class)?;
                self.put([W::LocalSet(to)]);
                known.forget_from(top - 1);
            }
            Insn::CheckCast(name) => {
                let class = self.module.program.class(name)?;
                let value = operand(self, 1)?;
                if self.module.is_everything(class) {
                    return Ok(());
                }
                self.put([W::LocalGet(value), W::RefIsNull, W::I32Eqz]);
                self.open_if();
                self.put([W::LocalGet(value)]);
                self.is_of(class)?;
                self.put([W::I32Eqz]);
                self.open_if();
                let number = self.module.number(class);
                self.put([W::LocalGet(value), W::I32Const(number)]);
                self.call_helper("notA")?;
                self.close();
                self.close();
            }
            Insn::InvokeStatic(member)
            | Insn::InvokeSpecial(member)
            | Insn::InvokeVirtual(member) => {
                self.invoke(java, insn, member, stack, known)?;
            }
            Insn::InvokeDynamic(_)
            | Insn::Branch(..)
            | Insn::Goto(_)
            | Insn::Switch(..)
            | Insn::Return(_) => return Err(broken()),
        }
        Ok(())
    }

    /// Pushes a constant of an enum that only has them in an array.
    fn enum_constant(&mut self, member: &Member) -> Result<bool> {
        let id = self.module.program.field(member)?;
        let info = self.module.program.info(id);
        let places = info.constants.as_ref();
        let Some(&place) = places.and_then(|places| places.get(&member.name)) else {
            return Ok(false);
        };
        let values = self
            .module
            .static_field(&constants::values(&info.name().clone()))?;
        self.put([W::GlobalGet(values)]);
        self.content(Element::Ref);
        self.put([W::I32Const(place)]);
        self.array_get(Element::Ref);
        Ok(true)
    }

    fn initialize_for(&mut self, java: &Java<'_>, member: &Member) -> Result<()> {
        let class = self.module.program.field(member)?;
        if self.module.program.is_subclass(java.class, class) {
            return Ok(());
        }
        self.initialize(class)
    }

    fn invoke(
        &mut self,
        java: &Java<'_>,
        insn: &Insn,
        member: &Member,
        stack: &[Kind],
        known: &mut Known,
    ) -> Result<()> {
        let signature = Signature::parse(&member.desc)?;
        let has_object = !matches!(insn, Insn::InvokeStatic(_));
        let taken = signature.parameters.len() + usize::from(has_object);
        let base = stack.len().checked_sub(taken).ok_or_else(|| broken())?;
        if has_object && !known.objects.contains(&base) {
            let object = self.slot(Slot::Stack(base, Kind::Ref));
            self.check_object(object)?;
        }
        let target = match insn {
            Insn::InvokeStatic(_) => {
                let class = self.module.program.resolve(member)?;
                if !self.module.program.is_subclass(java.class, class) {
                    self.initialize(class)?;
                }
                Aux::Method(self.method(class, member)?)
            }
            Insn::InvokeSpecial(_) => {
                let class = self.module.program.resolve_special(java.class, member)?;
                Aux::Method(self.method(class, member)?)
            }
            _ if is_array_copy(member) => Aux::CopyArray,
            _ => {
                let declared = self.module.program.resolve(member)?;
                let info = self.module.program.info(declared);
                let method = info.class.method(&member.name, &member.desc);
                if method.is_some_and(super::class::Method::is_private) {
                    Aux::Method(self.method(declared, member)?)
                } else {
                    let class = self.module.program.class(&member.class)?;
                    Aux::Call((class, member.name.clone(), member.desc.clone()))
                }
            }
        };
        for (place, kind) in stack.iter().enumerate().skip(base) {
            let value = self.slot(Slot::Stack(place, *kind));
            self.put([W::LocalGet(value)]);
        }
        self.call(target)?;
        known.forget_from(base);
        if let Some(kind) = signature.result_kind() {
            let to = self.slot(Slot::Stack(base, kind));
            self.put([W::LocalSet(to)]);
        }
        Ok(())
    }

    fn method(&self, class: ClassId, member: &Member) -> Result<MethodId> {
        let program = &self.module.program;
        program
            .method_id(class, &member.name, &member.desc)
            .ok_or_else(|| broken())
    }

    /// Leaves a new object of `class` in the local `to`.
    pub fn new_object(&mut self, class: ClassId, to: u32) {
        let number = self.module.number(class);
        self.put([
            W::StructNewDefault(self.module.struct_type(class)),
            W::LocalTee(to),
            W::I32Const(number),
            W::StructSet {
                struct_type_index: OBJECT_TYPE,
                field_index: 0,
            },
        ]);
    }

    /// Reads a field of the object on the stack.
    pub fn get_field(&mut self, member: &Member) -> Result<()> {
        let (class, field, storage) = self.module.field(member)?;
        self.put([
            W::RefCastNonNull(HeapType::Concrete(class)),
            match (storage, member.desc.as_bytes().first()) {
                (StorageType::Val(_), _) => W::StructGet {
                    struct_type_index: class,
                    field_index: field,
                },
                (_, Some(b'B' | b'S')) => W::StructGetS {
                    struct_type_index: class,
                    field_index: field,
                },
                _ => W::StructGetU {
                    struct_type_index: class,
                    field_index: field,
                },
            },
        ]);
        Ok(())
    }

    pub fn array_get(&mut self, element: Element) {
        let raw = raw_type(element);
        self.put([match element {
            Element::Byte | Element::Short => W::ArrayGetS(raw),
            Element::Char => W::ArrayGetU(raw),
            _ => W::ArrayGet(raw),
        }]);
    }

    /// Takes the content of the array object on the stack.
    pub fn content(&mut self, element: Element) {
        let array = array_type(element);
        self.put([
            W::RefCastNonNull(HeapType::Concrete(array)),
            W::StructGet {
                struct_type_index: array,
                field_index: 2,
            },
        ]);
    }

    /// Checks an access to an array and returns the local with its content.
    fn raw(&mut self, element: Element, array: u32, index: u32) -> Result<u32> {
        self.check_object(array)?;
        let raw = self.slot(Slot::Raw(element));
        self.put([W::LocalGet(array)]);
        self.content(element);
        self.put([W::LocalSet(raw), W::LocalGet(index), W::LocalGet(raw)]);
        self.put([W::ArrayLen, W::I32GeU]);
        self.open_if();
        self.put([W::LocalGet(index), W::LocalGet(raw), W::ArrayLen]);
        self.call_helper("outOfBounds")?;
        self.close();
        Ok(raw)
    }

    fn narrow(&mut self, element: Element) {
        match element {
            Element::Byte => self.put([W::I32Extend8S]),
            Element::Short => self.put([W::I32Extend16S]),
            _ => self.put([W::I32Const(0xFFFF), W::I32And]),
        }
    }

    fn math(&mut self, op: Math, kind: Kind, top: usize) -> Result<()> {
        if op == Math::Neg {
            let value = self.slot(Slot::Stack(top - 1, kind));
            match kind {
                Kind::Int => self.put([W::I32Const(0), W::LocalGet(value), W::I32Sub]),
                Kind::Long => self.put([W::I64Const(0), W::LocalGet(value), W::I64Sub]),
                Kind::Float => self.put([W::LocalGet(value), W::F32Neg]),
                _ => self.put([W::LocalGet(value), W::F64Neg]),
            }
            self.put([W::LocalSet(value)]);
            return Ok(());
        }
        let base = top.checked_sub(2).ok_or_else(|| broken())?;
        let left = self.slot(Slot::Stack(base, kind));
        let is_shift = matches!(op, Math::Shl | Math::Shr | Math::Ushr);
        let right_kind = if is_shift { Kind::Int } else { kind };
        let right = self.slot(Slot::Stack(base + 1, right_kind));
        let is_whole = matches!(kind, Kind::Int | Kind::Long);
        if is_whole && matches!(op, Math::Div | Math::Rem) {
            self.put([W::LocalGet(right)]);
            self.put([if kind == Kind::Int {
                W::I32Eqz
            } else {
                W::I64Eqz
            }]);
            self.open_if();
            self.call_helper("divideByZero")?;
            self.close();
        }
        if is_whole && op == Math::Div {
            // The lowest number by -1 stays as it is, where WebAssembly would trap
            let (result, minus_one, eq, zero, sub, div) = if kind == Kind::Int {
                let one = W::I32Const(-1);
                (
                    ValType::I32,
                    one,
                    W::I32Eq,
                    W::I32Const(0),
                    W::I32Sub,
                    W::I32DivS,
                )
            } else {
                let one = W::I64Const(-1);
                (
                    ValType::I64,
                    one,
                    W::I64Eq,
                    W::I64Const(0),
                    W::I64Sub,
                    W::I64DivS,
                )
            };
            self.put([
                W::LocalGet(right),
                minus_one,
                eq,
                W::If(BlockType::Result(result)),
                zero,
                W::LocalGet(left),
                sub,
                W::Else,
                W::LocalGet(left),
                W::LocalGet(right),
                div,
                W::End,
                W::LocalSet(left),
            ]);
            return Ok(());
        }
        if !is_whole && op == Math::Rem {
            let is_float = kind == Kind::Float;
            for value in [left, right] {
                self.put([W::LocalGet(value)]);
                if is_float {
                    self.put([W::F64PromoteF32]);
                }
            }
            self.call_helper("remainder")?;
            if is_float {
                self.put([W::F32DemoteF64]);
            }
            self.put([W::LocalSet(left)]);
            return Ok(());
        }
        self.put([W::LocalGet(left), W::LocalGet(right)]);
        if is_shift && kind == Kind::Long {
            self.put([W::I64ExtendI32U]);
        }
        self.put([calculate(op, kind)?, W::LocalSet(left)]);
        Ok(())
    }
}

/// What a block knows about the stack beyond the kinds.
#[derive(Default)]
struct Known {
    /// Places that hold an object, never null.
    objects: Vec<usize>,
}

impl Known {
    fn forget_from(&mut self, place: usize) {
        self.objects.retain(|known| *known < place);
    }
}

fn next_block(java: &Java<'_>, index: usize) -> Result<usize> {
    let end = java.flow.blocks[index].end;
    let mut blocks = java.flow.blocks.iter();
    blocks.position(|b| b.start == end).ok_or_else(|| broken())
}

const fn compare_ints(condition: Condition) -> W<'static> {
    match condition {
        Condition::Eq => W::I32Eq,
        Condition::Ne => W::I32Ne,
        Condition::Lt => W::I32LtS,
        Condition::Ge => W::I32GeS,
        Condition::Gt => W::I32GtS,
        Condition::Le => W::I32LeS,
    }
}

fn convert(from: Kind, to: Kind) -> Result<W<'static>> {
    Ok(match (from, to) {
        (Kind::Int, Kind::Long) => W::I64ExtendI32S,
        (Kind::Int, Kind::Float) => W::F32ConvertI32S,
        (Kind::Int, Kind::Double) => W::F64ConvertI32S,
        (Kind::Long, Kind::Int) => W::I32WrapI64,
        (Kind::Long, Kind::Float) => W::F32ConvertI64S,
        (Kind::Long, Kind::Double) => W::F64ConvertI64S,
        (Kind::Float, Kind::Int) => W::I32TruncSatF32S,
        (Kind::Float, Kind::Long) => W::I64TruncSatF32S,
        (Kind::Float, Kind::Double) => W::F64PromoteF32,
        (Kind::Double, Kind::Int) => W::I32TruncSatF64S,
        (Kind::Double, Kind::Long) => W::I64TruncSatF64S,
        (Kind::Double, Kind::Float) => W::F32DemoteF64,
        _ => return Err(broken()),
    })
}

fn calculate(op: Math, kind: Kind) -> Result<W<'static>> {
    Ok(match (kind, op) {
        (Kind::Int, Math::Add) => W::I32Add,
        (Kind::Int, Math::Sub) => W::I32Sub,
        (Kind::Int, Math::Mul) => W::I32Mul,
        (Kind::Int, Math::Rem) => W::I32RemS,
        (Kind::Int, Math::Shl) => W::I32Shl,
        (Kind::Int, Math::Shr) => W::I32ShrS,
        (Kind::Int, Math::Ushr) => W::I32ShrU,
        (Kind::Int, Math::And) => W::I32And,
        (Kind::Int, Math::Or) => W::I32Or,
        (Kind::Int, Math::Xor) => W::I32Xor,
        (Kind::Long, Math::Add) => W::I64Add,
        (Kind::Long, Math::Sub) => W::I64Sub,
        (Kind::Long, Math::Mul) => W::I64Mul,
        (Kind::Long, Math::Rem) => W::I64RemS,
        (Kind::Long, Math::Shl) => W::I64Shl,
        (Kind::Long, Math::Shr) => W::I64ShrS,
        (Kind::Long, Math::Ushr) => W::I64ShrU,
        (Kind::Long, Math::And) => W::I64And,
        (Kind::Long, Math::Or) => W::I64Or,
        (Kind::Long, Math::Xor) => W::I64Xor,
        (Kind::Float, Math::Add) => W::F32Add,
        (Kind::Float, Math::Sub) => W::F32Sub,
        (Kind::Float, Math::Mul) => W::F32Mul,
        (Kind::Float, Math::Div) => W::F32Div,
        (Kind::Double, Math::Add) => W::F64Add,
        (Kind::Double, Math::Sub) => W::F64Sub,
        (Kind::Double, Math::Mul) => W::F64Mul,
        (Kind::Double, Math::Div) => W::F64Div,
        _ => return Err(broken()),
    })
}
