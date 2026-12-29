//! Reads the tables that `puffkin-codegen` writes as bytes.
//!
//! All of it runs at compile time, so the tables are statics like any other. Literals for the same
//! data take the compiler many times longer.

/// Reads one value after another. Each read costs the compiler a few microseconds, so tables with
/// tens of thousands of rows are faster to read with [`slice::as_chunks`].
pub(crate) struct Packed {
    bytes: &'static [u8],
    position: usize,
}

impl Packed {
    pub(crate) const fn new(bytes: &'static [u8]) -> Self {
        Self { bytes, position: 0 }
    }

    const fn array<const LEN: usize>(&mut self) -> [u8; LEN] {
        let (_, rest) = self.bytes.split_at(self.position);
        let Some(array) = rest.first_chunk() else {
            panic!("The table is shorter than its description");
        };
        self.position += LEN;
        *array
    }

    pub(crate) const fn u8(&mut self) -> u8 {
        let byte = self.bytes[self.position];
        self.position += 1;
        byte
    }

    pub(crate) const fn u16(&mut self) -> u16 {
        let bytes = [self.bytes[self.position], self.bytes[self.position + 1]];
        self.position += 2;
        u16::from_le_bytes(bytes)
    }

    pub(crate) const fn i32(&mut self) -> i32 {
        i32::from_le_bytes(self.array())
    }

    pub(crate) const fn f64(&mut self) -> f64 {
        f64::from_le_bytes(self.array())
    }

    /// Bytes with their length in front of them.
    pub(crate) const fn bytes(&mut self) -> &'static [u8] {
        let len = u32::from_le_bytes(self.array()) as usize;
        let (_, rest) = self.bytes.split_at(self.position);
        let (bytes, _) = rest.split_at(len);
        self.position += len;
        bytes
    }

    pub(crate) const fn str(&mut self) -> &'static str {
        match std::str::from_utf8(self.bytes()) {
            Ok(text) => text,
            Err(_) => panic!("The table has invalid text"),
        }
    }

    pub(crate) const fn finish(self) {
        assert!(
            self.position == self.bytes.len(),
            "The table is longer than its description"
        );
    }
}
