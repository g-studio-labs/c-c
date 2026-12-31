//! Spike for command-and-control-788: can GPUI show a board of hundreds of
//! boxes and curved arrows, pan and zoom it smoothly and keep its text sharp?
//! It touches no server and no screen of the app.
//!
//!     cargo run --release --example canvas_spike -- --board 200
//!     cargo run --release --example canvas_spike -- --board 1000 --bench

mod bench;
mod diagram;
mod format;
mod geometry;
mod paint;
mod text;
mod theme;
mod view;

use std::borrow::Cow;

use gpui_kit::*;

use text::Mode;
use view::{CanvasView, Options};

pub const BOARD_200: &str = include_str!("board-200.canvas");
pub const BOARD_1000: &str = include_str!("board-1000.canvas");

pub const FONT_REGULAR: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
const FONT_MEDIUM: &[u8] = include_bytes!("../../assets/fonts/Inter-Medium.ttf");
pub const FONT_SEMIBOLD: &[u8] = include_bytes!("../../assets/fonts/Inter-SemiBold.ttf");
pub const FONT_BOLD: &[u8] = include_bytes!("../../assets/fonts/Inter-Bold.ttf");

const USAGE: &str = "canvas_spike [--board 200|1000|FILE] [--mode shape|glyphs|stepped] [--theme light|dark] \
[--zoom Z] [--center X,Y] [--size WxH] [--no-hud] [--bench] [--frames N] [--sweeps N]";

struct Log;

impl log::Log for Log {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        // usvg warns on every attribute of merman's SVG it does not know.
        metadata.level() <= log::Level::Warn && !metadata.target().starts_with("usvg")
    }
    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            eprintln!("{}: {}", record.level(), record.args());
        }
    }
    fn flush(&self) {}
}

struct Args {
    board: String,
    options: Options,
    size: (f32, f32),
}

fn args() -> Result<Args, String> {
    let mut out = Args {
        board: "200".into(),
        options: Options { mode: Mode::Stepped, dark: true, zoom: None, center: None, hud: true, bench_frames: None, sweeps: None },
        size: (1400., 900.),
    };
    let mut bench = false;
    let mut frames = 120;
    let mut given = std::env::args().skip(1);
    while let Some(flag) = given.next() {
        let mut value = || given.next().ok_or_else(|| format!("{flag} needs a value"));
        let number = |text: &str| text.parse::<f32>().map_err(|_| format!("not a number: {text}"));
        let pair = |text: String, between: char| {
            let (a, b) = text.split_once(between).ok_or_else(|| format!("expected two numbers: {text}"))?;
            Ok::<_, String>((number(a)?, number(b)?))
        };
        match flag.as_str() {
            "--board" => out.board = value()?,
            "--mode" => {
                let name = value()?;
                out.options.mode = Mode::ALL.into_iter().find(|mode| mode.name() == name).ok_or_else(|| format!("unknown mode {name}"))?;
            }
            "--theme" => out.options.dark = value()? != "light",
            "--zoom" => out.options.zoom = Some(number(&value()?)?),
            "--center" => out.options.center = Some(pair(value()?, ',')?),
            "--size" => out.size = pair(value()?, 'x')?,
            "--no-hud" => out.options.hud = false,
            "--bench" => bench = true,
            "--sweeps" => {
                bench = true;
                out.options.sweeps = Some(number(&value()?)?.max(1.) as usize);
            }
            "--frames" => frames = number(&value()?)? as usize,
            other => return Err(format!("unknown flag {other}\n{USAGE}")),
        }
    }
    out.options.bench_frames = bench.then_some(frames.max(2));
    Ok(out)
}

fn main() {
    let args = args().unwrap_or_else(|error| {
        eprintln!("{error}");
        std::process::exit(2);
    });
    let json = match args.board.as_str() {
        "200" => BOARD_200.to_string(),
        "1000" => BOARD_1000.to_string(),
        path => std::fs::read_to_string(path).unwrap_or_else(|error| {
            eprintln!("{path}: {error}");
            std::process::exit(2);
        }),
    };
    let board = format::parse(&json).unwrap_or_else(|error| {
        eprintln!("not a canvas: {error}");
        std::process::exit(2);
    });
    let _ = log::set_logger(&Log).map(|()| log::set_max_level(log::LevelFilter::Warn));
    // Same rule as the app: Zed's GPU pin is not ours (command-and-control-374).
    match std::env::var("CAC_DEVICE_ID") {
        Ok(id) => std::env::set_var("ZED_DEVICE_ID", id),
        Err(_) => std::env::remove_var("ZED_DEVICE_ID"),
    }
    let Args { options, size: (width, height), .. } = args;
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        let fonts = [FONT_REGULAR, FONT_MEDIUM, FONT_SEMIBOLD, FONT_BOLD];
        cx.text_system().add_fonts(fonts.into_iter().map(Cow::Borrowed).collect()).expect("embedded fonts");
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let window = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, gpui_kit::size(px(width), px(height)), cx))),
            titlebar: Some(TitlebarOptions { title: Some("canvas spike".into()), ..Default::default() }),
            ..Default::default()
        };
        gpui_kit::open_window(window, cx, |window, cx| cx.new(|cx| CanvasView::new(board, options, window, cx))).expect("open the window");
    });
}
