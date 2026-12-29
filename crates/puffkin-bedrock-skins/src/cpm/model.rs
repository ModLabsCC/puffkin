//! The file format of CPM, `com.tom.cpm.shared.io` and `com.tom.cpm.shared.parts`.

use puffkin_util::math::vector3::Vector3;

pub type Vec3 = Vector3<f32>;

const MAX_CUBES: usize = 256;
const MAX_TEXTURE_SIDE: u32 = 1024;
const MAX_FILE_BYTES: usize = 512_000;

/// Both players and the parts of a model have these numbers.
const FIRST_CUBE_ID: usize = 10;
const HEADER: u8 = 0x53;
/// `Short.MAX_VALUE / Vec3f.MAX_POS`
const FLOAT_STEPS: f32 = (i16::MAX / 48) as f32;

// `ModelPartType`
const END: u8 = 0;
const RENDER_EFFECT: u8 = 8;
const TEXTURE: u8 = 17;
const ANIMATED_TEXTURE: u8 = 18;
const CUBES: u8 = 21;
const ROOT_INFO: u8 = 22;

/// `RenderEffects.PER_FACE_UV`
const PER_FACE_UV: u8 = 5;
/// `TextureSheetType.SKIN`
const SKIN_SHEET: u8 = 0;

// Flags of `Cube.saveDefinitionCubeV2`
const HAS_MESH: u8 = 1;
const HAS_TEXTURE: u8 = 1 << 1;
const INFLATED: u8 = 1 << 5;

/// `None` unless `condition` holds, to give up on a model with `?`.
pub fn require(condition: bool) -> Option<()> {
    condition.then_some(())
}

/// The parts of a player that a model can be attached to, `PlayerModelParts`.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Part {
    Head,
    Body,
    LeftArm,
    RightArm,
    LeftLeg,
    RightLeg,
}

/// `PlayerModelParts.CUSTOM_PART`, for bones that aren't attached to the player.
pub const CUSTOM_PART: u32 = 6;

impl Part {
    /// The part that a bone stands for.
    pub fn of_bone(name: &str) -> Option<Self> {
        Some(match letters(name).as_str() {
            "head" => Self::Head,
            "body" | "torso" => Self::Body,
            "leftarm" => Self::LeftArm,
            "rightarm" => Self::RightArm,
            "leftleg" => Self::LeftLeg,
            "rightleg" => Self::RightLeg,
            _ => return None,
        })
    }

    pub const fn pivot(self) -> Vec3 {
        match self {
            Self::Head | Self::Body => Vec3::new(0.0, 0.0, 0.0),
            Self::LeftArm => Vec3::new(5.0, 2.0, 0.0),
            Self::RightArm => Vec3::new(-5.0, 2.0, 0.0),
            Self::LeftLeg => Vec3::new(1.9, 12.0, 0.0),
            Self::RightLeg => Vec3::new(-1.9, 12.0, 0.0),
        }
    }
}

/// The letters of a name in lower case, as names differ in `leftArm` and `left_arm`.
pub fn letters(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphabetic)
        .map(|letter| letter.to_ascii_lowercase())
        .collect()
}

/// Capes are not part of a model, because the player's cape is shown anyway.
pub fn is_cape_bone(name: &str) -> bool {
    let name = letters(name);
    name.starts_with("cape") || name.starts_with("personacape")
}

/// Bedrock measures the height from the feet upwards, Java from the neck downwards.
pub fn from_bedrock(point: Vec3) -> Vec3 {
    Vec3::new(point.x, 24.0 - point.y, point.z)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    North,
    South,
    East,
    West,
}

/// The texture of one side of a cube, `PerFaceUV.Face`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Face {
    pub start: (i32, i32),
    pub end: (i32, i32),
    pub quarter_turns: u8,
}

impl Face {
    pub const fn new(start: (i32, i32), end: (i32, i32)) -> Self {
        Self {
            start,
            end,
            quarter_turns: 0,
        }
    }

    /// The point of the texture at a corner.
    pub const fn corner(self, index: usize) -> (i32, i32) {
        let index = (index + self.quarter_turns as usize + 3) % 4;
        (
            if index < 2 { self.start.0 } else { self.end.0 },
            if index == 0 || index == 3 {
                self.start.1
            } else {
                self.end.1
            },
        )
    }
}

/// By [`Direction`].
pub type Faces = [Option<Face>; 6];

pub fn single_face(direction: Direction, face: Face) -> Faces {
    let mut faces = Faces::default();
    faces[direction as usize] = Some(face);
    faces
}

/// A box, or without a size only a bone that other cubes are attached to.
#[derive(Clone, Default)]
pub struct Cube {
    /// A [`Part`], [`CUSTOM_PART`] or the ID of another cube.
    pub parent: u32,
    pub position: Vec3,
    /// In degrees.
    pub rotation: Vec3,
    pub size: Vec3,
    pub offset: Vec3,
    pub inflate: f32,
    pub faces: Option<Faces>,
}

/// An image with four bytes per pixel.
#[derive(Clone)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Image {
    pub fn transparent(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            rgba: vec![0; (width * height * 4) as usize],
        }
    }

    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        require(width > 0 && height > 0 && rgba.len() == (width * height * 4) as usize)?;
        Some(Self {
            width,
            height,
            rgba,
        })
    }

    const fn index(&self, x: u32, y: u32) -> usize {
        ((y * self.width + x) * 4) as usize
    }

    pub fn row(&self, x: u32, y: u32, width: u32) -> &[u8] {
        let start = self.index(x, y);
        &self.rgba[start..start + (width * 4) as usize]
    }

    /// Replaces a part of the image with `size` pixels of another one.
    pub fn draw(&mut self, at: (u32, u32), from: &Self, start: (u32, u32), size: (u32, u32)) {
        for y in 0..size.1 {
            let to = self.index(at.0, at.1 + y);
            self.rgba[to..to + (size.0 * 4) as usize].copy_from_slice(from.row(
                start.0,
                start.1 + y,
                size.0,
            ));
        }
    }

    fn png(&self) -> Option<Vec<u8>> {
        let mut data = Vec::new();
        let mut encoder = png::Encoder::new(&mut data, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(&self.rgba).ok()?;
        writer.finish().ok()?;
        Some(data)
    }
}

/// Frames in the texture that are shown one after another at the same place.
#[derive(Clone)]
pub struct TextureAnimation {
    pub at: (u32, u32),
    pub size: (u32, u32),
    pub first_frame: (u32, u32),
    pub frames: u32,
    /// In milliseconds.
    pub frame_time: u32,
    /// Whether the frames are next to each other and not below each other.
    pub horizontal: bool,
}

#[derive(Clone)]
pub struct Model {
    pub texture: Image,
    pub cubes: Vec<Cube>,
    pub animations: Vec<TextureAnimation>,
}

impl Model {
    pub const fn new(texture: Image) -> Self {
        Self {
            texture,
            cubes: Vec::new(),
            animations: Vec::new(),
        }
    }

    /// Adds a cube and returns its ID.
    pub fn add(&mut self, cube: Cube) -> Option<u32> {
        require(self.cubes.len() < MAX_CUBES)?;
        if let Some(faces) = &cube.faces {
            require(faces.iter().any(Option::is_some))?;
            let inside = |(u, v): (i32, i32)| {
                (0..=self.texture.width as i32).contains(&u)
                    && (0..=self.texture.height as i32).contains(&v)
            };
            require((faces.iter().flatten()).all(|face| inside(face.start) && inside(face.end)))?;
        }
        self.cubes.push(cube);
        Some((self.cubes.len() - 1 + FIRST_CUBE_ID) as u32)
    }

    /// Writes the file that CPM reads, or `None` if it became too large.
    pub fn encode(&self) -> Option<Vec<u8>> {
        let sides = 1..=MAX_TEXTURE_SIDE;
        require(sides.contains(&self.texture.width) && sides.contains(&self.texture.height))?;
        require(!self.cubes.is_empty())?;

        let mut file = Writer(vec![HEADER]);
        file.block(CUBES, |block| {
            block.var_int(self.cubes.len() as u32);
            for cube in &self.cubes {
                block.cube(cube);
            }
        });
        let mut roots = Vec::new();
        for cube in &self.cubes {
            if cube.parent < CUSTOM_PART && !roots.contains(&cube.parent) {
                roots.push(cube.parent);
                file.block(ROOT_INFO, |block| {
                    // Hides the player's own part.
                    block.0.extend([1, cube.parent as u8]);
                });
            }
        }
        for (index, cube) in self.cubes.iter().enumerate() {
            if let Some(faces) = &cube.faces {
                file.block(RENDER_EFFECT, |block| {
                    block.0.push(PER_FACE_UV);
                    block.var_int((index + FIRST_CUBE_ID) as u32);
                    block.faces(faces);
                });
            }
        }
        let png = self.texture.png()?;
        file.block(TEXTURE, |block| {
            block.0.push(SKIN_SHEET);
            block.short(self.texture.width as u16);
            block.short(self.texture.height as u16);
            block.var_int(png.len() as u32);
            block.0.extend(png);
        });
        for animation in &self.animations {
            file.block(ANIMATED_TEXTURE, |block| {
                block.0.push(SKIN_SHEET);
                for (x, y) in [animation.at, animation.size, animation.first_frame] {
                    block.var_int(x);
                    block.var_int(y);
                }
                block.var_int(animation.frames);
                block.var_int(animation.frame_time);
                block.0.push(u8::from(animation.horizontal));
            });
        }
        file.block(END, |_| ());
        let checksum =
            (file.0[1..].iter()).fold(0u16, |sum, byte| sum.wrapping_add((*byte).into()));
        file.short(checksum);
        require(file.0.len() <= MAX_FILE_BYTES)?;
        Some(file.0)
    }
}

/// `IOHelper`
struct Writer(Vec<u8>);

impl Writer {
    fn block(&mut self, kind: u8, write: impl FnOnce(&mut Self)) {
        let mut block = Self(Vec::new());
        write(&mut block);
        self.0.push(kind);
        self.var_int(block.0.len() as u32);
        self.0.extend(block.0);
    }

    fn short(&mut self, value: u16) {
        self.0.extend(value.to_be_bytes());
    }

    fn var_int(&mut self, mut value: u32) {
        while value > 0x7f {
            self.0.push(value as u8 | 0x80);
            value >>= 7;
        }
        self.0.push(value as u8);
    }

    /// `writeVarFloat`: the sign is the second bit of the first byte.
    fn float(&mut self, value: f32) {
        let value = (value * FLOAT_STEPS) as i32;
        let mut byte = (value.unsigned_abs() & 0x3f) as u8 | u8::from(value < 0) << 6;
        let mut rest = value.unsigned_abs() >> 6;
        while rest != 0 {
            self.0.push(byte | 0x80);
            byte = (rest & 0x7f) as u8;
            rest >>= 7;
        }
        self.0.push(byte);
    }

    fn vector(&mut self, vector: Vec3) {
        for value in [vector.x, vector.y, vector.z] {
            self.float(value);
        }
    }

    fn angle(&mut self, degrees: f32) {
        let degrees = if (0.0..=360.0).contains(&degrees) {
            degrees
        } else {
            degrees.rem_euclid(360.0)
        };
        self.short((degrees / 360.0 * f32::from(u16::MAX)) as u16);
    }

    fn cube(&mut self, cube: &Cube) {
        let has_mesh = [cube.size.x, cube.size.y, cube.size.z]
            .iter()
            .any(|side| side.abs() >= 0.001);
        let inflated = has_mesh && cube.inflate.abs() > 0.0001;
        let mut flags = 0;
        if has_mesh {
            // Cubes without a texture would need a color.
            flags |= HAS_MESH | HAS_TEXTURE;
        }
        if inflated {
            flags |= INFLATED;
        }
        self.0.push(flags);
        self.var_int(cube.parent);
        self.vector(cube.position);
        for angle in [cube.rotation.x, cube.rotation.y, cube.rotation.z] {
            self.angle(angle);
        }
        if has_mesh {
            self.vector(cube.size);
            self.vector(cube.offset);
            // The start in the texture, which the faces replace.
            self.0.extend([0, 0]);
        }
        if inflated {
            self.short((cube.inflate * FLOAT_STEPS) as i16 as u16);
        }
    }

    fn faces(&mut self, faces: &Faces) {
        let present =
            (faces.iter().rev()).fold(0, |bits, face| bits << 1 | u8::from(face.is_some()));
        self.0.push(present);
        for face in faces.iter().flatten() {
            for (u, v) in [face.start, face.end] {
                self.var_int(u as u32);
                self.var_int(v as u32);
            }
            self.0.push(face.quarter_turns);
        }
    }
}
