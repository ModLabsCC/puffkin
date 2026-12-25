//! Note block rules that sculk sensors share with the block.

#[must_use]
pub fn get_note_pitch(note: u16) -> f32 {
    ((f32::from(note) - 12.0) / 12.0).exp2()
}
