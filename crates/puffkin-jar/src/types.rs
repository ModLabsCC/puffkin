//! Java type descriptors.

use std::sync::Arc;

use crate::class::{Result, broken};

/// How a value is kept: Java's int stands for every smaller number too.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    Int,
    Long,
    Float,
    Double,
    Ref,
}

impl Kind {
    /// Longs and doubles take two places among Java's locals.
    pub const fn is_wide(self) -> bool {
        matches!(self, Self::Long | Self::Double)
    }

    pub const fn of(desc: &str) -> Option<Self> {
        Some(match desc.as_bytes() {
            [b'I' | b'Z' | b'B' | b'C' | b'S', ..] => Self::Int,
            [b'J', ..] => Self::Long,
            [b'F', ..] => Self::Float,
            [b'D', ..] => Self::Double,
            [b'L' | b'[', ..] => Self::Ref,
            _ => return None,
        })
    }
}

/// What an array holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Element {
    /// Booleans as well.
    Byte,
    Char,
    Short,
    Int,
    Long,
    Float,
    Double,
    Ref,
}

impl Element {
    pub const ALL: [Self; 8] = [
        Self::Byte,
        Self::Char,
        Self::Short,
        Self::Int,
        Self::Long,
        Self::Float,
        Self::Double,
        Self::Ref,
    ];

    pub const fn kind(self) -> Kind {
        match self {
            Self::Byte | Self::Char | Self::Short | Self::Int => Kind::Int,
            Self::Long => Kind::Long,
            Self::Float => Kind::Float,
            Self::Double => Kind::Double,
            Self::Ref => Kind::Ref,
        }
    }

    /// The element of the array type `desc`.
    pub const fn of_array(desc: &str) -> Option<Self> {
        Some(match desc.as_bytes() {
            [b'[', b'B' | b'Z', ..] => Self::Byte,
            [b'[', b'C', ..] => Self::Char,
            [b'[', b'S', ..] => Self::Short,
            [b'[', b'I', ..] => Self::Int,
            [b'[', b'J', ..] => Self::Long,
            [b'[', b'F', ..] => Self::Float,
            [b'[', b'D', ..] => Self::Double,
            [b'[', b'L' | b'[', ..] => Self::Ref,
            _ => return None,
        })
    }
}

/// A method's parameters and result.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Signature {
    pub parameters: Vec<Arc<str>>,
    /// None for `void`.
    pub result: Option<Arc<str>>,
}

impl Signature {
    pub fn parse(desc: &str) -> Result<Self> {
        let mut rest = desc.strip_prefix('(').ok_or_else(|| broken())?;
        let mut parameters = Vec::new();
        while !rest.starts_with(')') {
            let size = size_of_first(rest).ok_or_else(|| broken())?;
            let (first, others) = rest.split_at_checked(size).ok_or_else(|| broken())?;
            parameters.push(first.into());
            rest = others;
        }
        let result = &rest[1..];
        Ok(Self {
            parameters,
            result: (result != "V").then(|| result.into()),
        })
    }

    pub fn kinds(&self) -> Vec<Kind> {
        self.parameters.iter().filter_map(|p| Kind::of(p)).collect()
    }

    pub fn result_kind(&self) -> Option<Kind> {
        self.result.as_deref().and_then(Kind::of)
    }
}

fn size_of_first(desc: &str) -> Option<usize> {
    let dimensions = desc.bytes().take_while(|byte| *byte == b'[').count();
    let element = &desc[dimensions..];
    let size = match element.as_bytes().first()? {
        b'L' => element.find(';')? + 1,
        b'B' | b'C' | b'D' | b'F' | b'I' | b'J' | b'S' | b'Z' => 1,
        _ => return None,
    };
    Some(dimensions + size)
}

/// The type a class constant names: an array's descriptor as is, a class's name as a type.
pub fn desc_of_class(name: &str) -> Arc<str> {
    if name.starts_with('[') {
        name.into()
    } else {
        format!("L{name};").into()
    }
}

/// The class constant's name of a type, the reverse of [`desc_of_class`].
pub fn class_of_desc(desc: &str) -> &str {
    desc.strip_prefix('L')
        .and_then(|desc| desc.strip_suffix(';'))
        .unwrap_or(desc)
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use super::*;

    #[test]
    fn splits_parameters() {
        let signature = Signature::parse("(I[[JLjava/lang/String;[Lx;Z)[D").unwrap();
        let parameters: Vec<&str> = signature.parameters.iter().map(AsRef::as_ref).collect();
        assert_eq!(parameters, ["I", "[[J", "Ljava/lang/String;", "[Lx;", "Z"]);
        assert_eq!(signature.result_kind(), Some(Kind::Ref));
        assert!(Signature::parse("(I").is_err());
        assert!(Signature::parse("(Lx)V").is_err());
    }
}
