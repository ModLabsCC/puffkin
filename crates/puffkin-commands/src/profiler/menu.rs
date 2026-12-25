//! The window `/profiler health` opens for Java players.

use std::iter::once;

use puffkin_data::item::Item;
use puffkin_data::item_stack::ItemStack;
use puffkin_nbt::compound::NbtCompound;
use puffkin_nbt::tag::NbtTag;
use puffkin_protocol::IdOr;
use puffkin_protocol::java::client::dialog::DialogNBT;
use puffkin_protocol::java::client::play::{CPlayClearDialog, CPlayShowDialog};
use puffkin_util::text::{TextComponent, color::NamedColor, hover::HoverEvent};

use super::{DEFAULT_SECONDS, HEALTH_WINDOWS};
use crate::tps::tps_color;
use puffkin_core::command::context::command_source::CommandSource;
use puffkin_core::entity::player::Player;
use puffkin_core::server::Server;
use puffkin_core::server::profiler::{TickLoad, format_bytes, tick_budget_ms};

const ROW_WIDTH: i32 = 200;
const BUTTON_WIDTH: i32 = 66;
const BAR_SEGMENTS: usize = 20;
/// One more line would push the buttons out of view at 1440p with the automatic GUI scale.
const LISTED_CAUSES: usize = 3;

const fn load_color(load: TickLoad) -> NamedColor {
    match load {
        TickLoad::Fine => NamedColor::Green,
        TickLoad::Busy => NamedColor::Yellow,
        TickLoad::Overloaded => NamedColor::Red,
    }
}

fn colored(text: impl Into<String>, color: NamedColor) -> TextComponent {
    TextComponent::text(text.into()).color_named(color)
}

/// A white name with its value in `color`.
fn entry(name: &str, value: impl Into<String>, color: NamedColor) -> TextComponent {
    TextComponent::text(format!("{name} ")).add_child(colored(value, color))
}

/// Joins the parts of one line with dots.
fn line(parts: impl IntoIterator<Item = TextComponent>) -> TextComponent {
    let mut parts = parts.into_iter();
    let mut line = TextComponent::empty();
    if let Some(first) = parts.next() {
        line = line.add_child(first);
    }
    parts.fold(line, |line, part| {
        line.add_child(colored(" · ", NamedColor::Gray))
            .add_child(part)
    })
}

fn lines(lines: impl IntoIterator<Item = TextComponent>) -> TextComponent {
    let mut lines = lines.into_iter();
    let first = TextComponent::empty().add_child(lines.next().unwrap_or_else(TextComponent::empty));
    lines.fold(first, |text, line| text.add_text("\n").add_child(line))
}

fn bar(share: f64, color: NamedColor) -> TextComponent {
    let filled = (share.clamp(0.0, 1.0) * BAR_SEGMENTS as f64).round() as usize;
    colored("█".repeat(filled), color).add_child(colored(
        "█".repeat(BAR_SEGMENTS - filled),
        NamedColor::DarkGray,
    ))
}

/// `minecraft:the_nether` becomes `The Nether`.
fn world_title(name: &str) -> String {
    let path = name.split_once(':').map_or(name, |(_, path)| path);
    let mut title = String::with_capacity(path.len());
    for word in path.split('_') {
        if !title.is_empty() {
            title.push(' ');
        }
        let mut letters = word.chars();
        title.extend(letters.next().into_iter().flat_map(char::to_uppercase));
        title.push_str(letters.as_str());
    }
    title
}

fn row(icon: &'static Item, description: &TextComponent) -> NbtTag {
    let mut text = NbtCompound::new();
    text.put_compound("contents", description.0.to_nbt_compound());
    text.put_int("width", ROW_WIDTH);

    let mut row = NbtCompound::new();
    row.put("type", "minecraft:item");
    row.put("item", ItemStack::new(1, icon).write_item_stack_template());
    row.put("description", text);
    row.put("show_tooltip", false);
    row.into()
}

fn button(label: &TextComponent, tooltip: impl Into<String>, command: &str) -> NbtTag {
    let mut action = NbtCompound::new();
    action.put("type", "minecraft:run_command");
    action.put("command", command);

    let mut button = NbtCompound::new();
    button.put_compound("label", label.0.to_nbt_compound());
    button.put_string("tooltip", tooltip.into());
    button.put_int("width", BUTTON_WIDTH);
    button.put_compound("action", action);
    button.into()
}

fn tps_row(server: &Server) -> NbtTag {
    let tick_rate = server.tick_rate_manager.tickrate();
    let target = f64::from(tick_rate);
    let tps = server.profiler.tps(&server.tick_rate_manager);
    let color = tps_color(tps, target);
    let history = HEALTH_WINDOWS.map(|(name, window)| {
        let tps = server.profiler.ticks(window).tps;
        entry(name, format!("{tps:.1}"), tps_color(tps, target))
    });
    row(
        &Item::CLOCK,
        &lines([
            TextComponent::empty()
                .add_child(colored(format!("{tps:.1}"), color).bold())
                .add_text(format!(" / {tick_rate} TPS")),
            bar(tps / target, color),
            line(history),
        ]),
    )
}

fn tick_time_row(server: &Server) -> NbtTag {
    let budget = tick_budget_ms(server);
    let [(_, recent), ..] = HEALTH_WINDOWS;
    let ticks = server.profiler.ticks(recent);
    let color = load_color(TickLoad::new(ticks.mean_ms, budget));
    let time = |name, ms| {
        entry(
            name,
            format!("{ms:.1}"),
            load_color(TickLoad::new(ms, budget)),
        )
    };
    let history = HEALTH_WINDOWS.map(|(name, window)| {
        let ticks = server.profiler.ticks(window);
        TextComponent::text(format!("{name}: ")).add_child(line([
            time("mean", ticks.mean_ms),
            time("95%", ticks.p95_ms),
            time("max", ticks.max_ms),
        ]))
    });
    row(
        &Item::COMPASS,
        &lines([
            TextComponent::empty()
                .add_child(colored(format!("{:.2}", ticks.mean_ms), color).bold())
                .add_text(format!(" / {budget:.1} ms per tick")),
            bar(ticks.mean_ms / budget, color),
            line([
                time("median", ticks.median_ms),
                time("95%", ticks.p95_ms),
                time("max", ticks.max_ms),
            ]),
        ])
        .hover_event(HoverEvent::show_text(lines(history))),
    )
}

fn usage_row(server: &Server) -> NbtTag {
    let usage = server.profiler.usage();
    let number = |name, value| entry(name, value, NamedColor::Aqua);
    let cpu = number("CPU", format!("{:.2} cores", usage.cpu_cores));
    let machine = usage
        .system_cpu
        .map(|share| number("whole machine", format!("{:.0}%", share * 100.0)));
    let memory = usage
        .memory_bytes
        .map(|bytes| number("RAM", format_bytes(bytes)));
    let peak = usage
        .peak_memory_bytes
        .map(|bytes| number("peak", format_bytes(bytes)));
    row(
        &Item::REDSTONE_BLOCK,
        &lines([
            line(once(cpu).chain(machine)),
            line(memory.into_iter().chain(peak)),
        ]),
    )
}

fn slowest_tick_row(server: &Server) -> Option<NbtTag> {
    let slowest = server.profiler.slowest_ticks().into_iter().next()?;
    let color = load_color(TickLoad::new(slowest.ms, tick_budget_ms(server)));
    let title = line([
        entry("Slowest tick", format!("{:.1} ms", slowest.ms), color),
        TextComponent::text(format!("{:.0} s ago", slowest.seconds_ago)),
    ]);
    let causes = slowest.phases.iter().take(LISTED_CAUSES).map(|cause| {
        entry(
            &format!("{} {}", world_title(&cause.world), cause.phase),
            format!("{:.1} ms", cause.ms),
            NamedColor::Aqua,
        )
    });
    Some(row(&Item::HONEY_BLOCK, &lines(once(title).chain(causes))))
}

fn buttons(server: &Server) -> [NbtTag; 5] {
    let record = if server.profiler.running_capture().is_some() {
        button(
            &colored("■ ", NamedColor::Red).add_child(colored("Stop", NamedColor::White)),
            "End the profile now and save the report",
            "profiler stop",
        )
    } else {
        button(
            &colored("● ", NamedColor::Red).add_child(colored("Record", NamedColor::White)),
            format!("Record {DEFAULT_SECONDS} seconds to see which code takes the time"),
            "profiler start",
        )
    };
    [
        button(
            &colored("Refresh", NamedColor::Green),
            "Measure again",
            "profiler health",
        ),
        button(
            &TextComponent::text("Worlds"),
            "Players, entities, chunks and tick time per world",
            "profiler worlds",
        ),
        button(
            &TextComponent::text("Threads"),
            "The busiest threads",
            "profiler threads",
        ),
        button(
            &TextComponent::text("Live bar"),
            "Show or hide the numbers at the top of the screen",
            "profiler monitor",
        ),
        record,
    ]
}

pub(super) fn show(server: &Server, player: &Player) {
    let [(_, recent), ..] = HEALTH_WINDOWS;
    let load = TickLoad::new(
        server.profiler.ticks(recent).mean_ms,
        tick_budget_ms(server),
    );
    let status = match load {
        TickLoad::Fine => "Running well",
        TickLoad::Busy => "Busy",
        TickLoad::Overloaded => "Overloaded",
    };
    let title = TextComponent::empty()
        .add_child(TextComponent::text("Server health").bold())
        .add_child(colored(format!("  ● {status}"), load_color(load)));
    let mut body = vec![tps_row(server), tick_time_row(server), usage_row(server)];
    body.extend(slowest_tick_row(server));

    let mut dialog = NbtCompound::new();
    dialog.put("type", "minecraft:multi_action");
    dialog.put_compound("title", title.0.to_nbt_compound());
    dialog.put_list("body", body);
    let buttons = buttons(server);
    dialog.put_int("columns", buttons.len() as i32);
    dialog.put_list("actions", buttons.into());
    dialog.put("pause", false);
    // Closing and reopening the window on a refresh would move the cursor to the center.
    dialog.put("after_action", "none");
    player.try_send_client_packet(&CPlayShowDialog::new(IdOr::Value(DialogNBT::from_nbt(
        &dialog,
    ))));
}

/// Closes the window so that it does not cover the reply in chat.
pub(super) fn close(source: &CommandSource) {
    if let Some(player) = source.as_player() {
        player.try_send_client_packet(&CPlayClearDialog::new());
    }
}
