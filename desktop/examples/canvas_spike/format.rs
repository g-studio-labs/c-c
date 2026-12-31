//! Minimal JSON Canvas 1.0 reader (https://jsoncanvas.org/spec/1.0/): `text` and
//! `group` nodes and edges. `file` and `link` nodes are skipped and counted.

use std::collections::HashMap;

use serde_json::Value;

use crate::geometry::{Rect, Side};

#[derive(Debug, Clone, PartialEq)]
pub enum Color {
    /// "1".."6": the spec leaves their values to the app.
    Preset(u8),
    Hex(u32),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Text(String),
    Group(String),
}

#[derive(Debug, Clone)]
pub struct Node {
    pub id: String,
    pub rect: Rect,
    pub color: Option<Color>,
    pub kind: Kind,
}

#[derive(Debug, Clone)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
    pub from_side: Side,
    pub to_side: Side,
    pub from_arrow: bool,
    pub to_arrow: bool,
    pub color: Option<Color>,
    pub label: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Board {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub skipped_nodes: usize,
    pub skipped_edges: usize,
}

pub fn parse(json: &str) -> Result<Board, String> {
    let root: Value = serde_json::from_str(json).map_err(|error| error.to_string())?;
    if !root.is_object() {
        return Err("a canvas is a JSON object".into());
    }
    let mut board = Board::default();
    let mut index = HashMap::new();
    for raw in root["nodes"].as_array().into_iter().flatten() {
        let Some(node) = node(raw) else {
            board.skipped_nodes += 1;
            continue;
        };
        index.insert(node.id.clone(), board.nodes.len());
        board.nodes.push(node);
    }
    for raw in root["edges"].as_array().into_iter().flatten() {
        let ends = (|| Some((*index.get(raw["fromNode"].as_str()?)?, *index.get(raw["toNode"].as_str()?)?)))();
        let Some((from, to)) = ends else {
            board.skipped_edges += 1;
            continue;
        };
        let (auto_from, auto_to) = Side::facing(&board.nodes[from].rect, &board.nodes[to].rect);
        board.edges.push(Edge {
            from,
            to,
            from_side: raw["fromSide"].as_str().and_then(Side::parse).unwrap_or(auto_from),
            to_side: raw["toSide"].as_str().and_then(Side::parse).unwrap_or(auto_to),
            from_arrow: raw["fromEnd"].as_str() == Some("arrow"),
            to_arrow: raw["toEnd"].as_str() != Some("none"),
            color: color(&raw["color"]),
            label: raw["label"].as_str().map(str::to_string),
        });
    }
    Ok(board)
}

fn node(raw: &Value) -> Option<Node> {
    let number = |key: &str| raw[key].as_f64().map(|value| value as f32).filter(|value| value.is_finite());
    let kind = match raw["type"].as_str()? {
        "text" => Kind::Text(raw["text"].as_str()?.to_string()),
        "group" => Kind::Group(raw["label"].as_str().unwrap_or_default().to_string()),
        _ => return None,
    };
    let rect = Rect { x: number("x")?, y: number("y")?, w: number("width")?, h: number("height")? };
    if rect.w <= 0. || rect.h <= 0. {
        return None;
    }
    Some(Node { id: raw["id"].as_str()?.to_string(), rect, color: color(&raw["color"]), kind })
}

fn color(raw: &Value) -> Option<Color> {
    let text = raw.as_str()?;
    if let Some(hex) = text.strip_prefix('#') {
        return (hex.len() == 6).then(|| u32::from_str_radix(hex, 16).ok()).flatten().map(Color::Hex);
    }
    text.parse().ok().filter(|preset| (1..=6).contains(preset)).map(Color::Preset)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r##"{
        "nodes": [
            {"id":"g","type":"group","x":-10,"y":-10,"width":900,"height":400,"label":"Sección"},
            {"id":"a","type":"text","x":0,"y":0,"width":200,"height":100,"text":"# Uno\nrevisión","color":"4"},
            {"id":"b","type":"text","x":600,"y":0,"width":200,"height":100,"text":"Dos","color":"#0F766E"},
            {"id":"f","type":"file","x":0,"y":0,"width":10,"height":10,"file":"x.md"}
        ],
        "edges": [
            {"id":"1","fromNode":"a","toNode":"b"},
            {"id":"2","fromNode":"b","toNode":"a","fromSide":"top","toSide":"top","fromEnd":"arrow","toEnd":"none","label":"vuelve"},
            {"id":"3","fromNode":"a","toNode":"missing"}
        ]
    }"##;

    #[test]
    fn reads_nodes_and_edges_with_the_spec_defaults() {
        let board = parse(SAMPLE).unwrap();
        assert_eq!(board.nodes.len(), 3);
        assert_eq!((board.skipped_nodes, board.skipped_edges), (1, 1));
        assert_eq!(board.nodes[0].kind, Kind::Group("Sección".into()));
        assert_eq!(board.nodes[1].color, Some(Color::Preset(4)));
        assert_eq!(board.nodes[2].color, Some(Color::Hex(0x0F766E)));
        let first = &board.edges[0];
        assert_eq!((first.from_arrow, first.to_arrow), (false, true));
        assert_eq!((first.from_side, first.to_side), (Side::Right, Side::Left));
        let second = &board.edges[1];
        assert_eq!((second.from_side, second.to_side), (Side::Top, Side::Top));
        assert_eq!((second.from_arrow, second.to_arrow), (true, false));
        assert_eq!(second.label.as_deref(), Some("vuelve"));
    }

    #[test]
    fn rejects_what_is_not_a_canvas() {
        assert!(parse("[]").is_err());
        assert!(parse("{").is_err());
        assert!(parse("{}").unwrap().nodes.is_empty());
    }

    #[test]
    fn the_committed_boards_have_the_sizes_they_claim() {
        for (json, cards, edges) in [(crate::BOARD_200, 200, 250), (crate::BOARD_1000, 1000, 1250)] {
            let board = parse(json).unwrap();
            assert_eq!(board.nodes.iter().filter(|node| matches!(node.kind, Kind::Text(_))).count(), cards);
            assert_eq!(board.edges.len(), edges);
            assert_eq!((board.skipped_nodes, board.skipped_edges), (0, 0));
        }
    }
}
