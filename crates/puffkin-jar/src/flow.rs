//! The blocks of a method, in the order and nesting WebAssembly needs.
//!
//! WebAssembly has no free jumps. The dominator tree tells which block may be nested in which, as
//! in Ramsey's "Beyond Relooper".

use std::{collections::BTreeSet, sync::Arc};

use crate::{
    Refusal,
    bytecode::{Body, Insn, Stack},
    class::{Loadable, Member, Result, broken},
    types::{Kind, Signature},
};

#[derive(Debug, Default)]
pub struct Block {
    pub start: usize,
    pub end: usize,
    /// Handlers of this block's exceptions, by their blocks. Empty when nothing in it throws.
    pub handlers: Vec<(usize, Option<Arc<str>>)>,
    /// What is on the stack at the start; none for code that is never reached.
    pub stack: Option<Vec<Kind>>,
    /// Blocks whose first way in is through this one, the later first.
    pub children: Vec<usize>,
    /// Whether several blocks lead here.
    pub is_merge: bool,
    pub is_loop: bool,
    /// The place in reverse postorder.
    pub order: usize,
}

pub struct Flow {
    pub blocks: Vec<Block>,
}

impl Flow {
    pub fn new(body: &Body) -> Result<Self> {
        let count = body.insns.len();
        let mut starts = BTreeSet::from([0]);
        for (at, insn) in body.insns.iter().enumerate() {
            let before = starts.len();
            starts.extend(targets(insn));
            if starts.len() != before || !targets(insn).is_empty() || !insn.falls_through() {
                starts.insert(at + 1);
            }
        }
        for handler in &body.handlers {
            starts.extend([handler.start, handler.end, handler.target]);
        }
        starts.retain(|start| *start < count);
        let starts: Vec<usize> = starts.into_iter().collect();
        let block_at = |at: usize| starts.binary_search(&at).map_err(|_| broken());
        let mut blocks = Vec::new();
        for (index, start) in starts.iter().copied().enumerate() {
            let end = starts.get(index + 1).copied().unwrap_or(count);
            let mut handlers = Vec::new();
            if body.insns[start..end].iter().any(Insn::may_throw) {
                for handler in &body.handlers {
                    if handler.start <= start && end <= handler.end {
                        handlers.push((block_at(handler.target)?, handler.class.clone()));
                        if handler.class.is_none() {
                            break;
                        }
                    }
                }
            }
            blocks.push(Block {
                start,
                end,
                handlers,
                ..Block::default()
            });
        }
        let mut flow = Self { blocks };
        flow.find_stacks(body, &block_at)?;
        flow.nest(body, &block_at)?;
        Ok(flow)
    }

    fn find_stacks(
        &mut self,
        body: &Body,
        block_at: &impl Fn(usize) -> Result<usize>,
    ) -> Result<()> {
        let mut open = vec![0];
        if let Some(first) = self.blocks.first_mut() {
            first.stack = Some(Vec::new());
        }
        while let Some(index) = open.pop() {
            let block = &self.blocks[index];
            let mut stack = block.stack.clone().ok_or_else(|| broken())?;
            for insn in &body.insns[block.start..block.end] {
                step(insn, &mut stack)?;
            }
            let mut next: Vec<(usize, Vec<Kind>)> = Vec::new();
            for handler in &block.handlers {
                next.push((handler.0, vec![Kind::Ref]));
            }
            for successor in successors(body, block, block_at)? {
                next.push((successor, stack.clone()));
            }
            for (index, stack) in next {
                match &self.blocks[index].stack {
                    Some(known) if *known == stack => {}
                    Some(_) => return Err(broken()),
                    None => {
                        self.blocks[index].stack = Some(stack);
                        open.push(index);
                    }
                }
            }
        }
        Ok(())
    }

    fn nest(&mut self, body: &Body, block_at: &impl Fn(usize) -> Result<usize>) -> Result<()> {
        let count = self.blocks.len();
        let mut after: Vec<Vec<usize>> = Vec::with_capacity(count);
        for block in &self.blocks {
            let mut next = successors(body, block, block_at)?;
            next.extend(block.handlers.iter().map(|handler| handler.0));
            after.push(next);
        }
        // Postorder, without recursion
        let mut order = Vec::with_capacity(count);
        let mut seen = vec![false; count];
        let mut open = vec![(0, 0)];
        seen[0] = true;
        while let Some((block, next)) = open.last_mut() {
            if let Some(successor) = after[*block].get(*next).copied() {
                *next += 1;
                if !seen[successor] {
                    seen[successor] = true;
                    open.push((successor, 0));
                }
            } else {
                order.push(*block);
                open.pop();
            }
        }
        order.reverse();
        let mut places = vec![0; count];
        for (place, block) in order.iter().enumerate() {
            places[*block] = place;
            self.blocks[*block].order = place;
        }
        let mut before = vec![Vec::new(); count];
        for block in &order {
            for successor in &after[*block] {
                before[*successor].push(*block);
            }
        }
        let place = |block: usize| places[block];
        let mut above: Vec<Option<usize>> = vec![None; count];
        above[0] = Some(0);
        let mut changed = true;
        while changed {
            changed = false;
            for block in order.iter().skip(1) {
                let mut found: Option<usize> = None;
                for from in before[*block].iter().copied() {
                    if above[from].is_none() {
                        continue;
                    }
                    let Some(mut other) = found else {
                        found = Some(from);
                        continue;
                    };
                    let mut from = from;
                    while from != other {
                        while place(from) > place(other) {
                            from = above[from].ok_or_else(|| broken())?;
                        }
                        while place(other) > place(from) {
                            other = above[other].ok_or_else(|| broken())?;
                        }
                    }
                    found = Some(from);
                }
                if above[*block] != found {
                    above[*block] = found;
                    changed = true;
                }
            }
        }
        for block in order.iter().rev().copied() {
            let mut forward = 0;
            for from in before[block].iter().copied() {
                if place(from) < place(block) {
                    forward += 1;
                    continue;
                }
                self.blocks[block].is_loop = true;
                // A way back is only a loop when it leads to a block above
                let mut upper = from;
                while upper != block {
                    if upper == 0 {
                        return Err(Refusal::new("jumps into the middle of a loop"));
                    }
                    upper = above[upper].ok_or_else(|| broken())?;
                }
            }
            self.blocks[block].is_merge = forward > 1;
            if block != 0 {
                let parent = above[block].ok_or_else(|| broken())?;
                self.blocks[parent].children.push(block);
            }
        }
        Ok(())
    }
}

/// The blocks that follow, in the order of the last instruction's targets.
pub fn successors(
    body: &Body,
    block: &Block,
    block_at: &impl Fn(usize) -> Result<usize>,
) -> Result<Vec<usize>> {
    let Some(last) = body.insns.get(block.end - 1) else {
        return Ok(Vec::new());
    };
    let mut next = targets(last);
    if last.falls_through() {
        next.push(block.end);
    }
    next.into_iter().map(block_at).collect()
}

fn targets(insn: &Insn) -> Vec<usize> {
    match insn {
        Insn::Branch(_, _, to) | Insn::Goto(to) => vec![*to],
        Insn::Switch(cases, default) => {
            let mut targets: Vec<usize> = cases.iter().map(|case| case.1).collect();
            targets.push(*default);
            targets
        }
        _ => Vec::new(),
    }
}

/// The places on the stack an instruction copies from, for the places it leaves.
///
/// Counted from the top, by the kinds that are there now.
pub fn shuffle(op: Stack, stack: &[Kind]) -> Result<(usize, Vec<usize>)> {
    let wide = |place: usize| {
        let index = stack.len().checked_sub(place).ok_or_else(|| broken())?;
        stack
            .get(index)
            .map(|kind| kind.is_wide())
            .ok_or_else(|| broken())
    };
    // How many values are taken away, and which of them come back, from the bottom
    let (taken, left): (usize, &[usize]) = match op {
        Stack::Pop => (1, &[]),
        Stack::Pop2 if wide(1)? => (1, &[]),
        Stack::Pop2 => (2, &[]),
        Stack::Dup => (1, &[0, 0]),
        Stack::DupX1 => (2, &[1, 0, 1]),
        Stack::DupX2 if wide(2)? => (2, &[1, 0, 1]),
        Stack::DupX2 => (3, &[2, 0, 1, 2]),
        Stack::Dup2 if wide(1)? => (1, &[0, 0]),
        Stack::Dup2 => (2, &[0, 1, 0, 1]),
        Stack::Dup2X1 if wide(1)? => (2, &[1, 0, 1]),
        Stack::Dup2X1 => (3, &[1, 2, 0, 1, 2]),
        Stack::Dup2X2 => match (wide(1)?, wide(2)?) {
            (true, true) => (2, &[1, 0, 1]),
            (true, false) => (3, &[2, 0, 1, 2]),
            (false, _) if wide(3)? => (3, &[1, 2, 0, 1, 2]),
            (false, _) => (4, &[2, 3, 0, 1, 2, 3]),
        },
        Stack::Swap => (2, &[1, 0]),
    };
    if taken > stack.len() {
        return Err(broken());
    }
    Ok((taken, left.to_vec()))
}

const fn kind_of(constant: &Loadable) -> Kind {
    match constant {
        Loadable::Int(_) => Kind::Int,
        Loadable::Long(_) => Kind::Long,
        Loadable::Float(_) => Kind::Float,
        Loadable::Double(_) => Kind::Double,
        _ => Kind::Ref,
    }
}

fn field_kind(member: &Member) -> Result<Kind> {
    Kind::of(&member.desc).ok_or_else(|| broken())
}

/// Applies an instruction to the kinds on the stack.
pub fn step(insn: &Insn, stack: &mut Vec<Kind>) -> Result<()> {
    let mut pop = |count: usize| {
        let left = stack.len().checked_sub(count).ok_or_else(|| broken())?;
        stack.truncate(left);
        Ok(())
    };
    let pushed = match insn {
        Insn::Nop | Insn::Increment(..) | Insn::Goto(_) => None,
        Insn::Null | Insn::New(_) => Some(Kind::Ref),
        Insn::Const(constant) => Some(kind_of(constant)),
        Insn::Load(kind, _) => Some(*kind),
        Insn::Store(..) | Insn::Switch(..) | Insn::Throw | Insn::Monitor | Insn::PutStatic(_) => {
            pop(1)?;
            None
        }
        Insn::ArrayLoad(element) => {
            pop(2)?;
            Some(element.kind())
        }
        Insn::ArrayStore(_) => {
            pop(3)?;
            None
        }
        Insn::ArrayLength | Insn::InstanceOf(_) | Insn::Narrow(_) => {
            pop(1)?;
            Some(Kind::Int)
        }
        Insn::Stack(op) => {
            let (taken, left) = shuffle(*op, stack)?;
            let from = stack.split_off(stack.len() - taken);
            stack.extend(left.into_iter().map(|place| from[place]));
            None
        }
        Insn::Math(op, kind) => {
            pop(if *op == crate::bytecode::Math::Neg {
                1
            } else {
                2
            })?;
            Some(*kind)
        }
        Insn::Convert(_, to) => {
            pop(1)?;
            Some(*to)
        }
        Insn::CompareLongs | Insn::CompareFloats(..) => {
            pop(2)?;
            Some(Kind::Int)
        }
        Insn::Branch(sides, ..) => {
            use crate::bytecode::Compare;
            pop(match sides {
                Compare::IntZero | Compare::RefNull => 1,
                Compare::Ints | Compare::Refs => 2,
            })?;
            None
        }
        Insn::Return(kind) => {
            pop(usize::from(kind.is_some()))?;
            None
        }
        Insn::GetField(member) => {
            pop(1)?;
            Some(field_kind(member)?)
        }
        Insn::PutField(_) => {
            pop(2)?;
            None
        }
        Insn::GetStatic(member) => Some(field_kind(member)?),
        Insn::InvokeVirtual(member) | Insn::InvokeSpecial(member) => {
            let signature = Signature::parse(&member.desc)?;
            pop(signature.parameters.len() + 1)?;
            signature.result_kind()
        }
        Insn::InvokeStatic(member) => {
            let signature = Signature::parse(&member.desc)?;
            pop(signature.parameters.len())?;
            signature.result_kind()
        }
        Insn::InvokeDynamic(site) => {
            let signature = Signature::parse(&site.desc)?;
            pop(signature.parameters.len())?;
            signature.result_kind()
        }
        Insn::NewArray(_, sizes) => {
            pop(usize::from(*sizes))?;
            Some(Kind::Ref)
        }
        Insn::CheckCast(_) => {
            pop(1)?;
            Some(Kind::Ref)
        }
    };
    stack.extend(pushed);
    Ok(())
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use super::*;
    use crate::bytecode::{Compare, Condition};

    #[test]
    fn copies_like_java() {
        use Kind::{Int, Long, Ref};
        let run = |op, stack: &[Kind]| {
            let (taken, left) = shuffle(op, stack).unwrap();
            let base = stack.len() - taken;
            left.into_iter()
                .map(|place| base + place)
                .collect::<Vec<_>>()
        };
        assert_eq!(run(Stack::DupX2, &[Ref, Int, Int]), [2, 0, 1, 2]);
        assert_eq!(run(Stack::DupX2, &[Ref, Long, Int]), [2, 1, 2]);
        assert_eq!(run(Stack::Dup2, &[Int, Ref]), [0, 1, 0, 1]);
        assert_eq!(run(Stack::Dup2X1, &[Ref, Long]), [1, 0, 1]);
        assert_eq!(run(Stack::Dup2X2, &[Long, Int, Int]), [1, 2, 0, 1, 2]);
        assert!(shuffle(Stack::Swap, &[Int]).is_err());
    }

    #[test]
    fn refuses_a_loop_with_two_ways_in() {
        let branch = |to| Insn::Branch(Compare::IntZero, Condition::Eq, to);
        let load = Insn::Load(Kind::Int, 0);
        // 0: if (..) goto 4; 2: if (..) goto 4; 4: if (..) goto 2; return
        let body = Body {
            insns: vec![
                load.clone(),
                branch(4),
                load.clone(),
                branch(4),
                load,
                branch(2),
                Insn::Return(None),
            ],
            handlers: Vec::new(),
        };
        assert!(Flow::new(&body).is_err());
    }
}
