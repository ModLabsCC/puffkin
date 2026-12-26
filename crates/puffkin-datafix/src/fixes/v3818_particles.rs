//! Vanilla `ParticleUnflatteningFix` (data version 3818.4).

use std::fmt::Write as _;

use puffkin_nbt::{compound::NbtCompound, tag::NbtTag};

use crate::{
    DataFixType, FixContext, ensure_namespaced,
    fixes::util::{Node, namespaced_id, string_tag, walk},
};

pub fn apply(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    walk(fix_type, nbt, &mut |node| {
        if let Node::Particle(particle) = node
            && let NbtTag::String(description) = particle
        {
            *particle = NbtTag::Compound(unflatten(description));
        }
    });
}

pub fn revert(fix_type: DataFixType, nbt: &mut NbtCompound, _ctx: &FixContext<'_>) {
    walk(fix_type, nbt, &mut |node| {
        if let Node::Particle(particle) = node
            && let NbtTag::Compound(options) = particle
        {
            *particle = NbtTag::String(flatten(options).into());
        }
    });
}

fn unflatten(description: &str) -> NbtCompound {
    let (id, options) = match description.split_once(' ') {
        Some((id, options)) => (id, Some(options)),
        None => (description, None),
    };
    let id = ensure_namespaced(id);
    let mut particle = NbtCompound::new();
    particle.put_string("type", id.to_string());
    let Some(options) = options else {
        return particle;
    };
    // Options that can't be read leave only the type
    let _ = put_options(&id, options, &mut particle);
    particle
}

fn put_options(id: &str, options: &str, particle: &mut NbtCompound) -> Option<()> {
    match id {
        "minecraft:item" => {
            let item = options.split('{').next()?;
            let mut stack = NbtCompound::new();
            stack.put_string("id", item.to_string());
            stack.put_int("Count", 1);
            particle.put_compound("item", stack);
        }
        "minecraft:block"
        | "minecraft:block_marker"
        | "minecraft:falling_dust"
        | "minecraft:dust_pillar" => {
            particle.put_compound("block_state", block_state(options));
        }
        "minecraft:dust" => {
            let [red, green, blue, scale] = numbers(options)?;
            particle.put_list("color", color([red, green, blue]));
            particle.put_float("scale", scale);
        }
        "minecraft:dust_color_transition" => {
            let [red, green, blue, scale, to_red, to_green, to_blue] = numbers(options)?;
            particle.put_list("from_color", color([red, green, blue]));
            particle.put_list("to_color", color([to_red, to_green, to_blue]));
            particle.put_float("scale", scale);
        }
        "minecraft:sculk_charge" => {
            let [roll] = numbers(options)?;
            particle.put_float("roll", roll);
        }
        "minecraft:vibration" => {
            let [x, y, z, ticks] = numbers(options)?;
            let mut destination = NbtCompound::new();
            destination.put_string("type", "minecraft:block".to_string());
            let position = [x, y, z].map(|axis| axis.floor() as i32);
            destination.put("pos", NbtTag::IntArray(position.to_vec()));
            particle.put_compound("destination", destination);
            particle.put_int("arrival_in_ticks", ticks as i32);
        }
        "minecraft:shriek" => {
            let [delay] = numbers(options)?;
            particle.put_int("delay", delay as i32);
        }
        _ => {}
    }
    Some(())
}

/// The first `N` numbers of the options.
fn numbers<const N: usize>(options: &str) -> Option<[f32; N]> {
    let mut parsed = [0.0; N];
    let mut parts = options.split(' ');
    for number in &mut parsed {
        *number = parts.next()?.parse().ok()?;
    }
    Some(parsed)
}

fn color(channels: [f32; 3]) -> Vec<NbtTag> {
    channels.map(NbtTag::Float).to_vec()
}

fn block_state(description: &str) -> NbtCompound {
    let (name, properties) = match description.split_once('[') {
        Some((name, properties)) => (name, properties.split(']').next()),
        None => (description, None),
    };
    let mut state = NbtCompound::new();
    state.put_string("Name", ensure_namespaced(name).into_owned());
    let properties: NbtCompound = properties
        .into_iter()
        .flat_map(|properties| properties.split(','))
        .filter_map(|property| property.split_once('='))
        .map(|(key, value)| (key.trim().to_string(), string_tag(value.trim())))
        .collect();
    if !properties.is_empty() {
        state.put_compound("Properties", properties);
    }
    state
}

fn flatten(particle: &NbtCompound) -> String {
    let id = particle.get_string("type").unwrap_or_default();
    let mut description = ensure_namespaced(id).into_owned();
    if let Some(stack) = particle.get_compound("item") {
        let _ = write!(description, " {}", namespaced_id(stack));
    }
    if let Some(state) = particle.get_compound("block_state") {
        let name = state.get_string("Name").unwrap_or("minecraft:air");
        let _ = write!(description, " {name}");
        if let Some(properties) = state.get_compound("Properties") {
            let properties: Vec<_> = properties
                .child_tags
                .iter()
                .filter_map(|(key, value)| Some(format!("{key}={}", value.extract_string()?)))
                .collect();
            let _ = write!(description, "[{}]", properties.join(","));
        }
    }
    let scale = particle.get_numeric_float("scale").unwrap_or(1.0);
    if let Some(channels) = particle.get("color").and_then(channels)
        && particle.has("scale")
    {
        let _ = write!(description, "{channels} {scale:?}");
    }
    if let Some(from) = particle.get("from_color").and_then(channels)
        && let Some(to) = particle.get("to_color").and_then(channels)
    {
        let _ = write!(description, "{from} {scale:?}{to}");
    }
    if let Some(roll) = particle.get_numeric_float("roll") {
        let _ = write!(description, " {roll:?}");
    }
    if let Some(delay) = particle.get_numeric_int("delay") {
        let _ = write!(description, " {delay}");
    }
    if let Some(ticks) = particle.get_numeric_int("arrival_in_ticks")
        && let Some([x, y, z]) = particle
            .get_compound("destination")
            .and_then(|destination| destination.get_int_array("pos"))
    {
        let _ = write!(description, " {x} {y} {z} {ticks}");
    }
    description
}

/// The channels of a colour, each after a space. It is a list or, since 1.21.2, a number.
fn channels(color: &NbtTag) -> Option<String> {
    let channels: Vec<f32> = match color {
        NbtTag::List(channels) => channels
            .iter()
            .filter_map(NbtTag::as_numeric_float)
            .collect(),
        color => {
            let [_, channels @ ..] = color.as_numeric_int()?.to_be_bytes();
            channels
                .iter()
                .map(|channel| f32::from(*channel) / f32::from(u8::MAX))
                .collect()
        }
    };
    let mut description = String::new();
    for channel in channels {
        let _ = write!(description, " {channel:?}");
    }
    Some(description)
}
