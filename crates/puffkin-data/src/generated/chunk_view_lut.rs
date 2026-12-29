/* This file is generated. Do not edit manually. */
const fn unpack<const COUNT: usize>(packed: &[u8]) -> [(i8, i8); COUNT] {
    let (rows, rest) = packed.as_chunks();
    assert!(rows.len() == COUNT && rest.is_empty());
    let mut offsets = [(0, 0); COUNT];
    let mut index = 0;
    while index < COUNT {
        let [x, z] = rows[index];
        offsets[index] = (x as i8, z as i8);
        index += 1;
    }
    offsets
}
static VIEW_OFFSETS: [(i8, i8); 44251usize] = unpack(include_bytes!("chunk_view_offsets.bin"));
#[doc = r" The maximum supported view distance"]
pub const MAX_VIEW_DISTANCE: u8 = 32u8;
#[doc = r" Static precomputed lookup table for relative chunk offsets by view distance (0..=32)."]
pub static CHUNK_VIEW_LUT: [&[(i8, i8)]; 33usize] = {
    const LENS: [usize; 33usize] = [
        0usize, 0usize, 49usize, 81usize, 117usize, 157usize, 213usize, 265usize, 329usize,
        401usize, 473usize, 557usize, 637usize, 733usize, 841usize, 945usize, 1057usize, 1169usize,
        1301usize, 1437usize, 1573usize, 1713usize, 1873usize, 2025usize, 2181usize, 2349usize,
        2533usize, 2725usize, 2905usize, 3089usize, 3297usize, 3501usize, 3725usize,
    ];
    let mut lists: [&[(i8, i8)]; 33usize] = [&[]; 33usize];
    let mut rest: &[(i8, i8)] = &VIEW_OFFSETS;
    let mut dist = 0;
    while dist < lists.len() {
        (lists[dist], rest) = rest.split_at(LENS[dist]);
        dist += 1;
    }
    assert!(rest.is_empty());
    lists
};
#[doc = r" The maximum supported Chebyshev / square radius (used for ticket levels and simulation distance)"]
pub const MAX_CHEBYSHEV_RADIUS: u8 = 48u8;
#[doc = r" Flat backing storage for all concentric Chebyshev offsets up to `MAX_CHEBYSHEV_RADIUS`."]
pub static CHEBYSHEV_OFFSETS: [(i8, i8); 9409usize] =
    unpack(include_bytes!("chebyshev_offsets.bin"));
#[doc = r" (start, end) index bounds in `CHEBYSHEV_OFFSETS` for each Chebyshev radius (0..=48)."]
pub static CHEBYSHEV_RING_BOUNDS: [(usize, usize); 49usize] = [
    (0usize, 1usize),
    (1usize, 9usize),
    (9usize, 25usize),
    (25usize, 49usize),
    (49usize, 81usize),
    (81usize, 121usize),
    (121usize, 169usize),
    (169usize, 225usize),
    (225usize, 289usize),
    (289usize, 361usize),
    (361usize, 441usize),
    (441usize, 529usize),
    (529usize, 625usize),
    (625usize, 729usize),
    (729usize, 841usize),
    (841usize, 961usize),
    (961usize, 1089usize),
    (1089usize, 1225usize),
    (1225usize, 1369usize),
    (1369usize, 1521usize),
    (1521usize, 1681usize),
    (1681usize, 1849usize),
    (1849usize, 2025usize),
    (2025usize, 2209usize),
    (2209usize, 2401usize),
    (2401usize, 2601usize),
    (2601usize, 2809usize),
    (2809usize, 3025usize),
    (3025usize, 3249usize),
    (3249usize, 3481usize),
    (3481usize, 3721usize),
    (3721usize, 3969usize),
    (3969usize, 4225usize),
    (4225usize, 4489usize),
    (4489usize, 4761usize),
    (4761usize, 5041usize),
    (5041usize, 5329usize),
    (5329usize, 5625usize),
    (5625usize, 5929usize),
    (5929usize, 6241usize),
    (6241usize, 6561usize),
    (6561usize, 6889usize),
    (6889usize, 7225usize),
    (7225usize, 7569usize),
    (7569usize, 7921usize),
    (7921usize, 8281usize),
    (8281usize, 8649usize),
    (8649usize, 9025usize),
    (9025usize, 9409usize),
];
#[doc = r" End index in `CHEBYSHEV_OFFSETS` for all chunks within Chebyshev radius (0..=48)."]
pub static CHEBYSHEV_SQUARE_BOUNDS: [usize; 49usize] = [
    1usize, 9usize, 25usize, 49usize, 81usize, 121usize, 169usize, 225usize, 289usize, 361usize,
    441usize, 529usize, 625usize, 729usize, 841usize, 961usize, 1089usize, 1225usize, 1369usize,
    1521usize, 1681usize, 1849usize, 2025usize, 2209usize, 2401usize, 2601usize, 2809usize,
    3025usize, 3249usize, 3481usize, 3721usize, 3969usize, 4225usize, 4489usize, 4761usize,
    5041usize, 5329usize, 5625usize, 5929usize, 6241usize, 6561usize, 6889usize, 7225usize,
    7569usize, 7921usize, 8281usize, 8649usize, 9025usize, 9409usize,
];
#[doc = r" Returns a precomputed slice of chunk offsets at exact Chebyshev radius `radius` (0..=48)."]
#[inline]
#[must_use]
pub fn get_chebyshev_ring(radius: u8) -> &'static [(i8, i8)] {
    let r = (radius as usize).min(MAX_CHEBYSHEV_RADIUS as usize);
    let (start, end) = CHEBYSHEV_RING_BOUNDS[r];
    &CHEBYSHEV_OFFSETS[start..end]
}
#[doc = r" Returns a precomputed slice of all chunk offsets within Chebyshev radius `radius` (0..=48), concentric-sorted."]
#[inline]
#[must_use]
pub fn get_chebyshev_square(radius: u8) -> &'static [(i8, i8)] {
    let r = (radius as usize).min(MAX_CHEBYSHEV_RADIUS as usize);
    let end = CHEBYSHEV_SQUARE_BOUNDS[r];
    &CHEBYSHEV_OFFSETS[..end]
}
