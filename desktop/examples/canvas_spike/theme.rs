//! The board's colours, read from the same `index.css` tokens the app uses.

use gpui_kit::{rgb, Hsla};

use crate::format::Color;

const CSS: &str = include_str!("../../../app/src/index.css");

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub background: Hsla,
    pub card: Hsla,
    pub border: Hsla,
    pub foreground: Hsla,
    pub muted: Hsla,
    pub muted_foreground: Hsla,
    hues: [Hsla; 6],
}

impl Palette {
    pub fn load(dark: bool) -> Palette {
        let selector = if dark { ".dark" } else { ":root" };
        let block = &CSS[CSS.find(&format!("\n{selector} {{")).expect("theme block")..];
        let block = &block[..block.find("\n}").expect("end of theme block")];
        let token = |name: &str| -> Hsla {
            let prefix = format!("--{name}: #");
            let hex = block
                .lines()
                .find_map(|line| line.trim().strip_prefix(prefix.as_str()))
                .and_then(|rest| rest.split(';').next())
                .unwrap_or_else(|| panic!("no colour --{name}"));
            let value = u32::from_str_radix(&hex[..6], 16).expect("hex colour");
            let alpha = if hex.len() == 8 { u8::from_str_radix(&hex[6..], 16).expect("hex alpha") as f32 / 255. } else { 1. };
            Hsla::from(rgb(value)).opacity(alpha)
        };
        Palette {
            dark,
            background: token("background"),
            card: token("card"),
            border: token("border"),
            foreground: token("foreground"),
            muted: token("muted"),
            muted_foreground: token("muted-foreground"),
            // Presets "1".."6" of JSON Canvas: red, orange, yellow, green, cyan, purple.
            hues: ["hue-8", "hue-4", "hue-5", "hue-6", "hue-7", "hue-2"].map(token),
        }
    }

    pub fn colour(&self, colour: &Color) -> Hsla {
        match colour {
            Color::Preset(number) => self.hues[usize::from(*number - 1)],
            Color::Hex(value) => Hsla::from(rgb(*value)),
        }
    }
}
