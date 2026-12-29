use std::env;

use colored::control::SHOULD_COLORIZE;
use puffkin_core::build_info::{RUSTC_VERSION, commit};
use puffkin_data::packet::CURRENT_MC_VERSION;
use puffkin_world::{CURRENT_BEDROCK_MC_PROTOCOL, CURRENT_BEDROCK_MC_VERSION};
use tracing::info;

/// Puff, the owl, with one letter per pixel: `w`hite, `g`rey, `b`lue and `p`ink. The gaps in the
/// eyes and the mouth keep the face visible without colours.
const PUFF: [&[u8; 14]; 14] = [
    b"..ww......ww..",
    b".wwww.ww.wwww.",
    b".wwwwwggwwwww.",
    b".wwwwwggwwwww.",
    b"wwwwwwwwwwwwww",
    b"w...wwwwww...w",
    b"w.w.wwwwww.w.w",
    b"wbbbwwwwwwbbbw",
    b"wppwww..wwwppw",
    b"wppwwwppwwwppw",
    b".wwwwwwwwwwww.",
    b".wgwwgwwgwwgw.",
    b"..wwwwwwwwww..",
    b"...ww....ww...",
];

const RESET: &str = "\x1b[0m";
const DIM: &str = "\x1b[2m";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Palette {
    Plain,
    /// One parameter per code, because log viewers such as Coolify leave parts of longer codes
    /// in the text when they remove colours.
    Basic,
    TrueColor,
}

impl Palette {
    fn detect(color: bool) -> Self {
        if !color || !SHOULD_COLORIZE.should_colorize() {
            Self::Plain
        } else if env::var("COLORTERM").is_ok_and(|v| v == "truecolor" || v == "24bit")
            || env::var_os("WT_SESSION").is_some()
        {
            Self::TrueColor
        } else {
            Self::Basic
        }
    }

    fn color(self, pixel: u8, background: bool) -> String {
        let (basic, rgb) = match pixel {
            b'w' => (97, "244;246;253"),
            b'g' => (37, "169;176;203"),
            b'b' => (94, "104;152;245"),
            b'p' => (95, "255;178;196"),
            _ => (33, "255;122;51"),
        };
        let layer = if background { 10 } else { 0 };
        match self {
            Self::Plain => String::new(),
            Self::Basic => format!("\x1b[{}m", basic + layer),
            Self::TrueColor => format!("\x1b[{};2;{rgb}m", 38 + layer),
        }
    }

    const fn code(self, code: &'static str) -> &'static str {
        match self {
            Self::Plain => "",
            Self::Basic | Self::TrueColor => code,
        }
    }
}

/// Draws two pixel rows as one line of half blocks.
fn puff_line(top: &[u8; 14], bottom: &[u8; 14], palette: Palette) -> String {
    let mut line = String::new();
    for (&top, &bottom) in top.iter().zip(bottom) {
        let (block, front, back) = match (top, bottom) {
            (b'.', b'.') => {
                line.push(' ');
                continue;
            }
            (b'.', _) => ('▄', bottom, None),
            (_, b'.') => ('▀', top, None),
            _ if top == bottom => ('█', top, None),
            _ => ('▀', top, Some(bottom)),
        };
        if let Some(back) = back {
            line.push_str(&palette.color(back, true));
        }
        line.push_str(&palette.color(front, false));
        line.push(block);
        line.push_str(palette.code(RESET));
    }
    line
}

fn lines(palette: Palette) -> Vec<String> {
    let detail = |label: &str, value: String| {
        let (dim, reset) = (palette.code(DIM), palette.code(RESET));
        format!("{dim}{label:<8}{reset} {value}")
    };
    let details = [
        String::new(),
        format!(
            "{}Puffkin{} {}",
            palette.color(b'r', false),
            palette.code(RESET),
            env!("CARGO_PKG_VERSION")
        ),
        detail(
            "Java",
            format!(
                "{CURRENT_MC_VERSION} (protocol {})",
                CURRENT_MC_VERSION.protocol_version()
            ),
        ),
        detail(
            "Bedrock",
            format!("{CURRENT_BEDROCK_MC_VERSION} (protocol {CURRENT_BEDROCK_MC_PROTOCOL})"),
        ),
        detail(
            "Commit",
            format!("{} from {}", commit().hash, commit().time),
        ),
        detail(
            "Build",
            format!(
                "{} for {} {}, rustc {}",
                if cfg!(debug_assertions) {
                    "debug"
                } else {
                    "release"
                },
                env::consts::OS,
                env::consts::ARCH,
                RUSTC_VERSION.split(' ').next().unwrap_or(RUSTC_VERSION),
            ),
        ),
        String::new(),
    ];
    PUFF.as_chunks()
        .0
        .iter()
        .zip(details)
        .map(|([top, bottom], detail)| {
            let line = format!("  {}   {detail}", puff_line(top, bottom, palette));
            line.trim_end().to_string()
        })
        .collect()
}

/// Logs Puff next to the version and build details, one record per line so that log prefixes
/// stay aligned.
pub fn log(color: bool) {
    for line in lines(Palette::detect(color)) {
        info!("{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mirrors Coolify's `removeAnsiColors`, `/\e[[][A-Za-z0-9];?[0-9]*m?/`.
    fn remove_ansi_colors(line: &str) -> String {
        let mut parts = line.split("\x1b[");
        let mut result = parts.next().unwrap().to_string();
        for part in parts {
            let rest = &part[1..];
            let rest = rest.strip_prefix(';').unwrap_or(rest);
            let rest = rest.trim_start_matches(|c: char| c.is_ascii_digit());
            result.push_str(rest.strip_prefix('m').unwrap_or(rest));
        }
        result
    }

    #[test]
    fn basic_colors_leave_no_residue_in_log_viewers() {
        let stripped: Vec<_> = lines(Palette::Basic)
            .iter()
            .map(|line| remove_ansi_colors(line).trim_end().to_string())
            .collect();
        assert_eq!(stripped, lines(Palette::Plain));
    }
}
