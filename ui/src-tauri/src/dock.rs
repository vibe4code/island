//! Docking geometry (pure functions, physical pixels) and its persisted config.
//!
//! The island window docks flush to one edge of a monitor's work area:
//! top/bottom → horizontal island, left/right → vertical island.
//! `offset` (0..1) is the position along that edge.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    #[default]
    Top,
    Bottom,
    Left,
    Right,
}

impl Edge {
    pub fn vertical(self) -> bool {
        matches!(self, Edge::Left | Edge::Right)
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct DockConfig {
    pub edge: Edge,
    pub offset: f64,
    /// Monitor name; falls back to the primary monitor if it is gone.
    pub monitor: Option<String>,
}

impl Default for DockConfig {
    fn default() -> Self {
        Self {
            edge: Edge::Top,
            offset: 0.5,
            monitor: None,
        }
    }
}

impl DockConfig {
    fn path() -> Option<std::path::PathBuf> {
        Some(
            std::path::PathBuf::from(std::env::var_os("APPDATA")?)
                .join("Island")
                .join("ui.json"),
        )
    }

    pub fn load() -> Self {
        Self::path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .map(|c: Self| Self {
                offset: c.offset.clamp(0.0, 1.0),
                ..c
            })
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(p) = Self::path() else { return };
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(p, s);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// Logical window size per orientation – large enough for the biggest state.
pub const WIN_H: (f64, f64) = (720.0, 400.0);
pub const WIN_V: (f64, f64) = (320.0, 720.0);

/// Distance of the island from the screen edge (CSS px) – must match App.svelte.
pub const MARGIN: f64 = 10.0;
/// Half the compact island's thickness (36 px horizontal, 44 px vertical).
const HALF_H: f64 = 18.0;
const HALF_V: f64 = 22.0;

pub fn logical_size(edge: Edge) -> (f64, f64) {
    if edge.vertical() {
        WIN_V
    } else {
        WIN_H
    }
}

pub fn physical_size(edge: Edge, scale: f64) -> (i32, i32) {
    let (w, h) = logical_size(edge);
    ((w * scale).round() as i32, (h * scale).round() as i32)
}

/// Edge of `area` closest to the cursor.
pub fn nearest_edge(area: Area, cx: i32, cy: i32) -> Edge {
    let d = [
        (Edge::Top, cy - area.y),
        (Edge::Bottom, area.y + area.h - cy),
        (Edge::Left, cx - area.x),
        (Edge::Right, area.x + area.w - cx),
    ];
    d.iter()
        .min_by_key(|(_, v)| *v)
        .map(|(e, _)| *e)
        .unwrap_or_default()
}

/// Window position while dragging: compact island centered under the cursor.
pub fn drag_pos(edge: Edge, cx: i32, cy: i32, scale: f64) -> (i32, i32) {
    let (w, h) = physical_size(edge, scale);
    let m = |v: f64| (v * scale).round() as i32;
    let (ax, ay) = match edge {
        Edge::Top => (w / 2, m(MARGIN + HALF_H)),
        Edge::Bottom => (w / 2, h - m(MARGIN + HALF_H)),
        Edge::Left => (m(MARGIN + HALF_V), h / 2),
        Edge::Right => (w - m(MARGIN + HALF_V), h / 2),
    };
    (cx - ax, cy - ay)
}

/// Where along the edge the cursor is, as 0..1 (window stays inside the area).
pub fn offset_from_cursor(edge: Edge, area: Area, cx: i32, cy: i32, scale: f64) -> f64 {
    let (w, h) = physical_size(edge, scale);
    let (pos, start, span) = if edge.vertical() {
        (cy - h / 2, area.y, area.h - h)
    } else {
        (cx - w / 2, area.x, area.w - w)
    };
    if span <= 0 {
        return 0.5;
    }
    ((pos - start) as f64 / span as f64).clamp(0.0, 1.0)
}

/// Final docked window position.
pub fn docked_pos(edge: Edge, area: Area, offset: f64, scale: f64) -> (i32, i32) {
    let (w, h) = physical_size(edge, scale);
    let along = |start: i32, span: i32| {
        start + (offset.clamp(0.0, 1.0) * span.max(0) as f64).round() as i32
    };
    match edge {
        Edge::Top => (along(area.x, area.w - w), area.y),
        Edge::Bottom => (along(area.x, area.w - w), area.y + area.h - h),
        Edge::Left => (area.x, along(area.y, area.h - h)),
        Edge::Right => (area.x + area.w - w, along(area.y, area.h - h)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Area = Area {
        x: 0,
        y: 0,
        w: 1920,
        h: 1150,
    };

    #[test]
    fn nearest() {
        assert_eq!(nearest_edge(A, 960, 5), Edge::Top);
        assert_eq!(nearest_edge(A, 960, 1140), Edge::Bottom);
        assert_eq!(nearest_edge(A, 3, 500), Edge::Left);
        assert_eq!(nearest_edge(A, 1915, 500), Edge::Right);
    }

    #[test]
    fn docks_flush() {
        assert_eq!(docked_pos(Edge::Top, A, 0.5, 1.0), (600, 0));
        assert_eq!(docked_pos(Edge::Right, A, 0.0, 1.0), (1600, 0));
        assert_eq!(docked_pos(Edge::Bottom, A, 1.0, 1.0), (1200, 750));
        assert_eq!(docked_pos(Edge::Left, A, 1.0, 1.5), (0, 70));
    }

    #[test]
    fn offset_roundtrip() {
        let o = offset_from_cursor(Edge::Right, A, 1900, 575, 1.0);
        assert!((o - 0.5).abs() < 0.01);
        let (_, y) = docked_pos(Edge::Right, A, o, 1.0);
        assert_eq!(y + 360, 575, "island centered on the cursor");
    }

    #[test]
    fn offset_clamped() {
        assert_eq!(offset_from_cursor(Edge::Top, A, -500, 0, 1.0), 0.0);
        assert_eq!(offset_from_cursor(Edge::Top, A, 99_999, 0, 1.0), 1.0);
    }

    #[test]
    fn drag_anchor_under_cursor() {
        let (x, y) = drag_pos(Edge::Top, 1000, 40, 1.0);
        assert_eq!((x + 360, y + 28), (1000, 40));
        let (x, y) = drag_pos(Edge::Right, 1800, 500, 2.0);
        assert_eq!((x + 640 - 64, y + 720), (1800, 500));
    }
}
