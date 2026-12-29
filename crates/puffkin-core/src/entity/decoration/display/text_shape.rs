//! Text displays on Bedrock, which has none but can draw text as a shape in the world.
//!
//! How Bedrock places that text was measured by Geyser (MIT), in its `TextDisplayEntity`.

use std::{f64::consts::PI, str::FromStr, sync::Arc};

use puffkin_protocol::{
    bedrock::client::{PrimitiveShape, PrimitiveShapePayload, PrimitiveShapeType, TextShape},
    codec::{var_int::VarInt, var_long::VarLong, var_ulong::VarULong},
};
use puffkin_util::{
    math::{quaternion::Quaternion, transformation::Transformation, vector3::Vector3},
    text::{
        TextComponent, TextComponentBase, TextContent,
        color::{ARGBColor, Color, NamedColor, RGBColor},
    },
    translation::Locale,
};

use super::{BILLBOARD_FIXED, BILLBOARD_HORIZONTAL, Place, TextDisplayEntity};

/// Ten pixels, the lines with the gap between them.
const JAVA_LINE_HEIGHT: f64 = 0.25;
const BEDROCK_LINE_HEIGHT: f64 = 0.266_071_429;
/// Java turns and scales text around the bottom of its background, Bedrock around a point this
/// far below the top.
const ANCHOR_DEPTH: f64 = JAVA_LINE_HEIGHT * 0.1;
/// Bedrock moves the text up by this for every line after the first, whatever its scale and
/// rotation.
const EXTRA_LINE_OFFSET: f64 = 0.125;
/// Below this the text counts as hidden, so that rounding errors don't show it.
const MIN_SCALE: f64 = 1.0e-4;
/// What `view_range` counts in, from vanilla `Display.shouldRenderAtSqrDistance`.
pub(super) const VIEW_RANGE_BLOCKS: f32 = 64.0;

/// What the client fades between when a text display changes.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    transformation: Transformation,
    background: i32,
    opacity: i32,
}

impl Look {
    fn lerp(self, to: Self, progress: f32) -> Self {
        Self {
            transformation: self.transformation.slerp(to.transformation, progress),
            background: lerp_color(progress, self.background, to.background),
            opacity: lerp_int(progress, self.opacity, to.opacity),
        }
    }
}

/// Vanilla `Mth.lerpInt`.
fn lerp_int(alpha: f32, from: i32, to: i32) -> i32 {
    from + (alpha * (to - from) as f32).floor() as i32
}

/// Vanilla `ARGB.srgbLerp`.
fn lerp_color(alpha: f32, from: i32, to: i32) -> i32 {
    i32::from_be_bytes(std::array::from_fn(|i| {
        lerp_int(
            alpha,
            from.to_be_bytes()[i].into(),
            to.to_be_bytes()[i].into(),
        ) as u8
    }))
}

/// What changes at once.
#[derive(Clone, Debug, PartialEq)]
struct Content {
    text: TextComponent,
    line_width: i32,
    see_through: bool,
    default_background: bool,
    billboard: u8,
    brightness: i32,
}

impl Content {
    fn of(display: &TextDisplayEntity) -> Self {
        Self {
            text: display.get_text(),
            line_width: display.get_line_width(),
            see_through: display.get_see_through(),
            default_background: display.get_use_default_background(),
            billboard: display.display.get_billboard(),
            brightness: display.display.get_brightness(),
        }
    }
}

/// What players see in a tick.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Frame {
    content: Arc<Content>,
    look: Look,
    yaw: f32,
    pitch: f32,
    view_range: f32,
    dimension: i32,
    /// The actor that the text moves with, and where the display is relative to its feet.
    carrier: (i32, Vector3<f64>),
}

/// Vanilla's client side of a text display, because Bedrock cannot fade between two shapes.
pub(super) struct Animation {
    tick: i32,
    start: i32,
    duration: i32,
    /// `DisplayEntity::interpolation_starts` at `start`.
    starts: u32,
    previous: Look,
    current: Look,
    content: Arc<Content>,
}

impl Animation {
    pub fn new(display: &TextDisplayEntity) -> Self {
        let look = display.look();
        Self {
            tick: 0,
            start: i32::MIN,
            duration: 0,
            starts: display.display.interpolation_starts(),
            previous: look,
            current: look,
            content: Arc::new(Content::of(display)),
        }
    }

    /// Vanilla `Display.tick`.
    pub fn tick(&mut self, display: &TextDisplayEntity) {
        self.tick += 1;
        let shown = self.look();
        let starts = display.display.interpolation_starts();
        if self.starts != starts {
            self.starts = starts;
            self.start = self
                .tick
                .saturating_add(display.display.get_interpolation_start_delta_ticks());
        }
        self.duration = display.display.get_interpolation_duration();

        let look = display.look();
        let content = Content::of(display);
        if look != self.current || content != *self.content {
            self.previous = if self.duration == 0 { look } else { shown };
            self.current = look;
            self.content = Arc::new(content);
        }
    }

    /// Vanilla `Display.calculateInterpolationProgress`.
    fn look(&self) -> Look {
        if self.duration <= 0 {
            return self.current;
        }
        let progress = self.tick.saturating_sub(self.start) as f32 / self.duration as f32;
        if progress >= 1.0 {
            self.current
        } else {
            self.previous.lerp(self.current, progress.max(0.0))
        }
    }

    pub fn frame(
        &self,
        place: Place,
        view_range: f32,
        dimension: i32,
        carrier: (i32, Vector3<f64>),
    ) -> Frame {
        Frame {
            content: self.content.clone(),
            look: self.look(),
            yaw: place.yaw,
            pitch: place.pitch,
            view_range,
            dimension,
            carrier,
        }
    }
}

impl TextDisplayEntity {
    fn look(&self) -> Look {
        Look {
            transformation: self.display.transformation(),
            background: self.get_background_color(),
            opacity: self.get_text_opacity().into(),
        }
    }
}

impl Frame {
    pub fn with_text(&self, text: TextComponent) -> Self {
        let mut frame = self.clone();
        Arc::make_mut(&mut frame.content).text = text;
        frame
    }

    /// The shape for a player with this language, which goes away for a text without letters.
    pub fn shape(&self, id: i32, language: &str) -> PrimitiveShape {
        let locale = Locale::from_str(language).unwrap_or(Locale::EnUs);
        let content = &*self.content;
        let color = single_color(&content.text.0);
        let text = if color.is_some() {
            without_colors(&content.text.0).to_bedrock_legacy(locale)
        } else {
            content.text.0.to_bedrock_legacy(locale)
        };
        let lines = wrap(&text, content.line_width);
        let network_id = id as u64;
        if lines.iter().all(String::is_empty) {
            return PrimitiveShape::removal(network_id);
        }

        let follows_entity = matches!(content.billboard, BILLBOARD_FIXED | BILLBOARD_HORIZONTAL);
        let pitch = if content.billboard == BILLBOARD_FIXED {
            self.pitch
        } else {
            0.0
        };
        let orientation = Quaternion::from_rotation(pitch, self.yaw);
        let pose = Pose::new(&self.look.transformation, orientation, lines.len());
        let translation = self.look.transformation.translation.to_f64();
        let translation = if follows_entity {
            orientation.transform(translation)
        } else {
            translation
        };
        let (carrier, seat) = self.carrier;
        let color = color.unwrap_or_else(|| NamedColor::White.to_rgb());
        PrimitiveShape {
            network_id: VarULong(network_id),
            shape_type: Some(PrimitiveShapeType::Text),
            location: Some((pose.anchor + translation + seat).to_f32_lossy()),
            scale: Some(pose.scale as f32),
            rotation: Some(pose.rotation.to_f32_lossy()),
            total_time_left: None,
            maximum_render_distance: Some((self.view_range * VIEW_RANGE_BLOCKS).max(0.0)),
            color: Some(
                ARGBColor::new(self.look.opacity as u8, color.red, color.green, color.blue)
                    .to_argb_int(),
            ),
            dimension: Some(VarInt(self.dimension)),
            attached_to: Some(VarLong(carrier.into())),
            payload: PrimitiveShapePayload::Text(TextShape {
                text: lines.join("\n"),
                // Bedrock turns text to the camera on both axes or not at all
                use_rotation: follows_entity,
                background_color: Some(if content.default_background {
                    TextDisplayEntity::INITIAL_BACKGROUND
                } else {
                    self.look.background
                }),
                line_gap_height: 0.0,
                depth_test: !content.see_through,
                show_backface: false,
                show_text_backface: false,
            }),
        }
    }
}

/// How Bedrock has to draw a text so that it covers the same area as on Java.
#[derive(Debug)]
struct Pose {
    /// Relative to where the display's translation moves it.
    anchor: Vector3<f64>,
    /// Pitch, yaw and roll in degrees. Bedrock rolls last.
    rotation: Vector3<f64>,
    scale: f64,
}

impl Pose {
    fn new(transformation: &Transformation, orientation: Quaternion, lines: usize) -> Self {
        let transformation = transformation.with_unit_rotations();
        // Bedrock's text faces the other way
        let turn = |x: f64, y: f64| {
            orientation.transform(transformation.transform_direction(Vector3::new(-x, y, 0.0)))
        };
        let (right, up) = (turn(1.0, 0.0), turn(0.0, 1.0));
        let (width, height) = (right.length(), up.length());

        let extra_lines = lines.saturating_sub(1) as f64;
        let mut anchor = up * (JAVA_LINE_HEIGHT * lines as f64 - ANCHOR_DEPTH);
        anchor.y -= EXTRA_LINE_OFFSET * extra_lines;
        // Also for NaN
        if !(width >= MIN_SCALE && height >= MIN_SCALE) {
            return Self {
                anchor: Vector3::default(),
                rotation: Vector3::default(),
                scale: 0.0,
            };
        }

        let (right, up) = (right * (1.0 / width), up * (1.0 / height));
        let front = right.cross(&up);
        Self {
            anchor,
            rotation: Vector3::new(
                up.z.atan2(front.z),
                (-right.z).atan2(right.x.hypot(right.y)),
                right.y.atan2(right.x),
            ) * (180.0 / PI),
            // Bedrock has one scale for both
            scale: f64::midpoint(width, height) * (JAVA_LINE_HEIGHT / BEDROCK_LINE_HEIGHT),
        }
    }
}

/// The color that all of the text has, if there is only one. The shape can have any color, but the
/// codes in its text only the named ones.
fn single_color(text: &TextComponentBase) -> Option<RGBColor> {
    fn visit(text: &TextComponentBase, inherited: RGBColor, found: &mut Option<RGBColor>) -> bool {
        let color = match text.style.color {
            Some(Color::Rgb(color)) => color,
            Some(Color::Named(color)) => color.to_rgb(),
            Some(Color::Reset) => NamedColor::White.to_rgb(),
            None => inherited,
        };
        let (is_visible, arguments) = match &*text.content {
            TextContent::Text { text } if text.contains('§') => return false,
            TextContent::Text { text } => (!text.is_empty(), &[][..]),
            TextContent::Translate { with, .. } => (true, &with[..]),
            _ => (true, &[][..]),
        };
        if is_visible && *found.get_or_insert(color) != color {
            return false;
        }
        arguments
            .iter()
            .chain(&text.extra)
            .all(|child| visit(child, color, found))
    }

    let white = NamedColor::White.to_rgb();
    let mut found = None;
    visit(text, white, &mut found).then(|| found.unwrap_or(white))
}

fn without_colors(text: &TextComponentBase) -> TextComponentBase {
    let mut text = text.clone();
    text.style.color = None;
    if let TextContent::Translate { with, .. } = &mut *text.content {
        for argument in with {
            *argument = without_colors(argument);
        }
    }
    for child in &mut text.extra {
        *child = without_colors(child);
    }
    text
}

/// Vanilla `StringSplitter.splitLines`, for a text with formatting codes. Every line starts with
/// the codes that are active there.
fn wrap(text: &str, max_width: i32) -> Vec<String> {
    let mut styles = vec![String::new()];
    let mut letters = Vec::new();
    let mut chars = text.chars();
    while let Some(letter) = chars.next() {
        if letter != '§' {
            letters.push((letter, styles.len() - 1));
            continue;
        }
        match chars.next() {
            Some('r' | 'R') => styles.push(String::new()),
            Some(code) => styles.push(format!("{}§{code}", styles[styles.len() - 1])),
            None => {}
        }
    }

    let max_width = max_width.max(1);
    let mut lines = Vec::new();
    let mut start = 0;
    loop {
        let mut width = 0;
        let mut last_space = None;
        let end = letters[start..]
            .iter()
            .zip(start..)
            .find_map(|(&(letter, style), index)| {
                match letter {
                    '\n' => return Some(index),
                    ' ' => last_space = Some(index),
                    _ => {}
                }
                width += letter_width(letter) + i32::from(styles[style].contains("§l"));
                (index > start && width > max_width).then(|| last_space.unwrap_or(index))
            });
        lines.push(with_codes(
            &letters[start..end.unwrap_or(letters.len())],
            &styles,
        ));
        let Some(end) = end else { return lines };
        let separator = letters[end].0;
        start = end + usize::from(matches!(separator, '\n' | ' '));
        if start == letters.len() && separator != '\n' {
            return lines;
        }
    }
}

fn with_codes(letters: &[(char, usize)], styles: &[String]) -> String {
    let mut line = String::new();
    let mut active = "";
    for &(letter, style) in letters {
        let codes = styles[style].as_str();
        if let Some(added) = codes.strip_prefix(active) {
            line.push_str(added);
        } else {
            line.push_str("§r");
            line.push_str(codes);
        }
        active = codes;
        line.push(letter);
    }
    line
}

/// The pixels that a letter and the gap after it take in Java's font, so that a text breaks at the
/// same words as there.
const fn letter_width(letter: char) -> i32 {
    match letter {
        '!' | '\'' | ',' | '.' | ':' | ';' | 'i' | '|' | '¡' | '¦' | '·' | 'ı' => 2,
        '`' | 'l' | '´' | 'ì' | 'í' | '‘' | '’' | '•' => 3,
        ' ' | '"' | '(' | ')' | '*' | 'I' | '[' | ']' | 't' | '{' | '}' | '¨' | '¹' | 'Ì' | 'Í'
        | 'Î' | 'Ï' | 'î' | 'ï' | 'І' | 'Ї' | 'ї' => 4,
        '<' | '>' | 'f' | 'k' | 'ª' | '°' | '²' | '³' | 'º' | 'ł' | 'г' | 'к' | '“' | '”' | '„' => {
            5
        }
        '@' | '~' | '«' | '¶' | '»' | 'Ð' | 'Ł' | 'Д' | 'Ц' | 'Ъ' | 'д' | 'щ' | 'ъ' | 'ы' | '–' => {
            7
        }
        '¤' | '©' | '®' | '¼' | '½' | '¾' | 'Ж' | 'Ф' | 'Ш' | 'Ы' | 'Ю' | 'ю' | '…' | '←' | '→'
        | '★' | '☆' => 8,
        'Æ' | 'æ' | 'Œ' | 'œ' | '№' => 10,
        // Also the scripts of East Asia and emoji, which are twice as wide as other letters
        'Щ'
        | '—'
        | '█'
        | '▒'
        | '░'
        | '\u{1100}'..='\u{115F}'
        | '\u{2E80}'..='\u{A4CF}'
        | '\u{AC00}'..='\u{D7A3}'
        | '\u{F900}'..='\u{FAFF}'
        | '\u{FE30}'..='\u{FE6F}'
        | '\u{FF00}'..='\u{FF60}'
        | '\u{1F300}'..='\u{1FAFF}'
        | '\u{20000}'..='\u{3FFFF}' => 9,
        _ => 6,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The corners of the area that a text with this width in blocks covers on Java, from vanilla
    /// `TextDisplayRenderer.submitInner`.
    fn java_corners(
        transformation: &Transformation,
        orientation: Quaternion,
        (width, lines): (f64, usize),
    ) -> [Vector3<f64>; 4] {
        let height = lines as f64 * 0.25;
        [(-0.5, 0.0), (0.5, 0.0), (-0.5, 1.0), (0.5, 1.0)].map(|(x, y)| {
            let corner = Vector3::new(x * width, y * height, 0.0);
            orientation.transform(transformation.transform_direction(corner))
        })
    }

    /// The same corners as Bedrock draws them: the first line hangs 10 % of its height above the
    /// anchor, and its left is on the other side.
    fn bedrock_corners(pose: &Pose, (width, lines): (f64, usize)) -> [Vector3<f64>; 4] {
        let line = 0.266_071_429;
        let width = width / 0.25 * line;
        let top = line * 0.1;
        let bottom = top - lines as f64 * line;
        let extra_lines = Vector3::new(0.0, 0.125 * (lines as f64 - 1.0), 0.0);
        [(0.5, bottom), (-0.5, bottom), (0.5, top), (-0.5, top)].map(|(x, y)| {
            let (x, y) = (x * width * pose.scale, y * pose.scale);
            let [pitch, yaw, roll] =
                [pose.rotation.x, pose.rotation.y, pose.rotation.z].map(f64::to_radians);
            let (y, z) = (y * pitch.cos(), y * pitch.sin());
            let (x, z) = (x * yaw.cos() + z * yaw.sin(), z * yaw.cos() - x * yaw.sin());
            let (x, y) = (
                x * roll.cos() - y * roll.sin(),
                x * roll.sin() + y * roll.cos(),
            );
            pose.anchor + extra_lines + Vector3::new(x, y, z)
        })
    }

    #[test]
    fn text_covers_the_same_area_as_on_java() {
        let mut turns = Vec::new();
        for x in 0..8 {
            for y in 0..8 {
                let turn = |steps: i32, axis| {
                    Quaternion::from_axis_angle(steps as f32 * 45.0f32.to_radians(), axis)
                };
                let (x, y) = (
                    turn(x, Vector3::new(1.0, 0.0, 0.0)),
                    turn(y, Vector3::new(0.0, 1.0, 0.0)),
                );
                turns.extend([x * y, y * x]);
            }
        }
        for (index, &left_rotation) in turns.iter().enumerate() {
            for lines in [1, 3] {
                let transformation = Transformation {
                    translation: Vector3::new(5.0, 6.0, 7.0),
                    left_rotation,
                    scale: Vector3::new(2.0, 2.0, 2.0),
                    right_rotation: turns[(index * 7) % turns.len()],
                };
                let orientation = Quaternion::from_rotation(20.0, index as f32 * 10.0);
                let area = (3.0, lines);
                let pose = Pose::new(&transformation, orientation, lines);
                let expected = java_corners(&transformation, orientation, area);
                for (corner, expected) in bedrock_corners(&pose, area).into_iter().zip(expected) {
                    let error = (corner - expected).length();
                    assert!(error < 0.001, "{error} off for {transformation:?}");
                }
            }
        }
    }

    #[test]
    fn a_scale_of_zero_hides_the_text() {
        for scale in [
            Vector3::new(0.0, 1.0, 1.0),
            Vector3::new(f32::NAN, 1.0, 1.0),
        ] {
            let transformation = Transformation {
                scale,
                ..Transformation::IDENTITY
            };
            let pose = Pose::new(&transformation, Quaternion::IDENTITY, 1);
            assert_eq!(pose.scale, 0.0);
            assert_eq!(pose.rotation, Vector3::default());
        }
    }

    #[test]
    fn text_breaks_where_java_does() {
        // `Font.split` gives these lines: 6 pixels for most letters, 4 for a space and 3 for an l
        assert_eq!(wrap("aaa bbb ccc", 40), ["aaa bbb", "ccc"]);
        assert_eq!(wrap("aaa bbb ccc", 39), ["aaa", "bbb", "ccc"]);
        assert_eq!(wrap("aaaaaaa b", 18), ["aaa", "aaa", "a b"]);
        assert_eq!(wrap("aaa ", 18), ["aaa"]);
        assert_eq!(wrap("a\n\nb\n", 200), ["a", "", "b", ""]);
        assert_eq!(wrap("lll", 0), ["l", "l", "l"]);
        assert_eq!(wrap("漢字", 17), ["漢", "字"]);
    }

    #[test]
    fn every_line_has_its_codes() {
        // Bold letters are a pixel wider
        assert_eq!(wrap("§c§laa bb§r cc", 14), ["§c§laa", "§c§lbb", "cc"]);
        assert_eq!(wrap("§ca§r§9b\nc", 200), ["§ca§r§9b", "§9c"]);
    }

    #[test]
    fn only_a_text_of_one_color_has_the_exact_one() {
        let teal = RGBColor::new(1, 128, 129);
        let text = TextComponent::text("")
            .add_child(TextComponent::text("a").color_rgb(teal))
            .add_child(TextComponent::text("b").color_rgb(teal));
        assert_eq!(single_color(&text.0), Some(teal));
        let text = text.add_child(TextComponent::text("c"));
        assert_eq!(single_color(&text.0), None);
        let codes = TextComponent::text("§ca");
        assert_eq!(single_color(&codes.0), None);
    }
}
