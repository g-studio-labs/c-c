//! The mermaid card, drawn by `cac-diagram` as a PNG and redrawn at the scale
//! it is seen at, up to the 4096 px cap of the crate.

use std::sync::Arc;
use std::time::Instant;

use cac_diagram::{Painter, Theme, MAX_SIDE};
use gpui_kit::{Image, ImageFormat, RenderImage, SvgRenderer};

#[derive(Clone)]
pub struct Picture {
    pub image: Arc<RenderImage>,
    /// Size at scale 1.
    pub natural: (f32, f32),
    pub pixels: (u32, u32),
    pub scale: f32,
    pub dark: bool,
    pub millis: f32,
}

impl Picture {
    pub fn capped(&self) -> bool {
        self.pixels.0.max(self.pixels.1) >= MAX_SIDE
    }
}

/// The body of the first ```mermaid fence, if the card is one.
pub fn source_of(card: &str) -> Option<&str> {
    card.trim().strip_prefix("```mermaid")?.strip_suffix("```")
}

pub fn painter() -> Painter {
    let faces: [&[u8]; 3] = [crate::FONT_REGULAR, crate::FONT_SEMIBOLD, crate::FONT_BOLD];
    Painter::new(faces.iter().map(|face| face.to_vec()).collect()).expect("diagram fonts")
}

/// Scales go in half-octave steps so a gesture does not redraw on every frame.
pub fn bucket(scale: f32) -> f32 {
    ((scale.log2() * 2.).ceil() / 2.).exp2().clamp(0.25, 32.)
}

pub fn render(painter: &Painter, source: &str, dark: bool, scale: f32, svg: SvgRenderer) -> Result<Picture, String> {
    let started = Instant::now();
    let theme = if dark { Theme::Dark } else { Theme::Light };
    let drawn = painter.render(source, theme, scale).map_err(|error| error.to_string())?;
    let pixels = (drawn.pixel_width, drawn.pixel_height);
    let longest = pixels.0.max(pixels.1);
    // Below the cap `width()` is the natural size. A capped picture is
    // smaller than asked, so its natural size comes from a second, small draw.
    let natural = if longest < MAX_SIDE {
        (drawn.width(), drawn.height())
    } else {
        let small = painter.render(source, theme, 0.5).map_err(|error| error.to_string())?;
        (small.width(), small.height())
    };
    let image = Image::from_bytes(ImageFormat::Png, drawn.png).to_image_data(svg).map_err(|error| error.to_string())?;
    Ok(Picture { image, natural, pixels, scale, dark, millis: started.elapsed().as_secs_f32() * 1000. })
}
