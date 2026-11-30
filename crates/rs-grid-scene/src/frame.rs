use crate::primitives::ScenePrimitive;

/// A hit-testable zone for a rendered cell button.
///
/// Populated by `SceneBuilder::build()` alongside the drawing
/// primitives.  The web layer reads this list on mousedown to
/// detect sub-cell button clicks before dispatching cell
/// selection.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct ButtonZone {
    /// Data row index.
    pub row: u64,
    /// Column index (use to look up the column key in
    /// `GridState::model.columns`).
    pub col: usize,
    /// Button identifier from [`ButtonDef::id`].
    pub button_id: String,
    /// Left edge in viewport-relative logical pixels.
    pub x: f64,
    /// Top edge in viewport-relative logical pixels.
    pub y: f64,
    /// Width in logical pixels.
    pub width: f64,
    /// Height in logical pixels.
    pub height: f64,
}

impl ButtonZone {
    /// Returns `true` when `(vx, vy)` falls inside this zone.
    #[inline]
    pub fn contains(&self, vx: f64, vy: f64) -> bool {
        vx >= self.x
            && vx < self.x + self.width
            && vy >= self.y
            && vy < self.y + self.height
    }
}

/// What a footer control does when clicked.
///
/// Page numbers are zero-based, like
/// [`GridCommand::SetPage`](rs_grid_core::commands::GridCommand::SetPage).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum FooterAction {
    /// Jump to the first page.
    FirstPage,
    /// Go to the previous page.
    PrevPage,
    /// Go to the next page.
    NextPage,
    /// Jump to the last page.
    LastPage,
    /// Jump to a specific zero-based page.
    GoToPage(u64),
    /// Open the rows-per-page menu.
    PageSizeMenu,
}

/// A hit-testable zone for a footer control (page button, page-size
/// selector).
///
/// Populated by `SceneBuilder::build()` next to the drawing primitives, so
/// the web layer routes footer clicks without recomputing the layout.
/// Only *enabled* controls get a zone: a disabled "previous" button at the
/// first page is not clickable.
#[derive(Debug, Clone, Copy)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct FooterZone {
    /// What the control does.
    pub action: FooterAction,
    /// Left edge in viewport-relative logical pixels.
    pub x: f64,
    /// Top edge in viewport-relative logical pixels.
    pub y: f64,
    /// Width in logical pixels.
    pub width: f64,
    /// Height in logical pixels.
    pub height: f64,
}

impl FooterZone {
    /// Returns `true` when `(vx, vy)` falls inside this zone.
    #[inline]
    pub fn contains(&self, vx: f64, vy: f64) -> bool {
        vx >= self.x
            && vx < self.x + self.width
            && vy >= self.y
            && vy < self.y + self.height
    }
}

/// A hit-testable zone for a tree row's chevron (expand / collapse).
///
/// Populated by `SceneBuilder::build()` for every visible tree row that has
/// children; the web layer reads it on mousedown so a click on the chevron
/// toggles the row instead of starting a cell selection.
#[derive(Debug, Clone, Copy)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct TreeToggleZone {
    /// Display (logical) row index.
    pub row: u64,
    /// Physical (data source) row index — what
    /// `GridCommand::ToggleRowExpanded` takes.
    pub physical: u64,
    /// Left edge in viewport-relative logical pixels.
    pub x: f64,
    /// Top edge in viewport-relative logical pixels.
    pub y: f64,
    /// Width in logical pixels.
    pub width: f64,
    /// Height in logical pixels.
    pub height: f64,
}

impl TreeToggleZone {
    /// Returns `true` when `(vx, vy)` falls inside this zone.
    #[inline]
    pub fn contains(&self, vx: f64, vy: f64) -> bool {
        vx >= self.x
            && vx < self.x + self.width
            && vy >= self.y
            && vy < self.y + self.height
    }
}

/// A hit-testable zone for a row-drag handle.
///
/// Populated by `SceneBuilder::build()` for every visible row of a
/// `ColumnDef::row_drag` column while rows can be moved
/// (`GridModel::can_move_rows`); the web layer starts a row drag when a
/// mousedown lands in one.
#[derive(Debug, Clone, Copy)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct RowDragZone {
    /// Display (logical) row index.
    pub row: u64,
    /// Physical (data source) row index — what `GridCommand::MoveRow`
    /// takes.
    pub physical: u64,
    /// Left edge in viewport-relative logical pixels.
    pub x: f64,
    /// Top edge in viewport-relative logical pixels.
    pub y: f64,
    /// Width in logical pixels.
    pub width: f64,
    /// Height in logical pixels.
    pub height: f64,
}

impl RowDragZone {
    /// Returns `true` when `(vx, vy)` falls inside this zone.
    #[inline]
    pub fn contains(&self, vx: f64, vy: f64) -> bool {
        vx >= self.x
            && vx < self.x + self.width
            && vy >= self.y
            && vy < self.y + self.height
    }
}

/// A complete, immutable snapshot of what should be drawn for one frame.
#[derive(Debug, Clone, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct SceneFrame {
    /// Ordered drawing primitives (back-to-front).
    pub primitives: Vec<ScenePrimitive>,
    /// Button hit-zones for the current frame.
    ///
    /// Populated by `SceneBuilder`; consumed by the web event
    /// layer for mousedown routing.
    pub button_zones: Vec<ButtonZone>,
    /// Footer control hit-zones for the current frame (empty when the
    /// footer is hidden). Omitted from the serialized form when empty,
    /// so frames built without a footer serialize exactly as before.
    #[cfg_attr(
        feature = "serde",
        serde(skip_serializing_if = "Vec::is_empty")
    )]
    pub footer_zones: Vec<FooterZone>,
    /// Tree chevron hit-zones (empty outside tree mode). Omitted from the
    /// serialized form when empty, like `footer_zones`.
    #[cfg_attr(
        feature = "serde",
        serde(skip_serializing_if = "Vec::is_empty")
    )]
    pub tree_zones: Vec<TreeToggleZone>,
    /// Row-drag handle hit-zones (empty without a `row_drag` column or
    /// while moves are disabled). Omitted from the serialized form when
    /// empty.
    #[cfg_attr(
        feature = "serde",
        serde(skip_serializing_if = "Vec::is_empty")
    )]
    pub row_drag_zones: Vec<RowDragZone>,
    /// Viewport width in logical pixels.
    pub viewport_width: f64,
    /// Viewport height in logical pixels.
    pub viewport_height: f64,
    /// Device pixel ratio at the time the frame was built.
    pub dpr: f64,
}

impl SceneFrame {
    /// Create an empty frame with the given dimensions and DPR.
    pub fn new(viewport_width: f64, viewport_height: f64, dpr: f64) -> Self {
        Self {
            primitives: Vec::new(),
            button_zones: Vec::new(),
            footer_zones: Vec::new(),
            tree_zones: Vec::new(),
            row_drag_zones: Vec::new(),
            viewport_width,
            viewport_height,
            dpr,
        }
    }

    /// Append a primitive to the frame.
    #[inline]
    pub fn push(&mut self, p: ScenePrimitive) {
        self.primitives.push(p);
    }

    /// Append a button zone to the frame.
    #[inline]
    pub fn push_button_zone(&mut self, z: ButtonZone) {
        self.button_zones.push(z);
    }

    /// Return the first [`ButtonZone`] that contains `(vx, vy)`.
    pub fn hit_button(&self, vx: f64, vy: f64) -> Option<&ButtonZone> {
        self.button_zones.iter().find(|z| z.contains(vx, vy))
    }

    /// Append a footer control zone to the frame.
    #[inline]
    pub fn push_footer_zone(&mut self, z: FooterZone) {
        self.footer_zones.push(z);
    }

    /// Return the first [`FooterZone`] that contains `(vx, vy)`.
    pub fn hit_footer(&self, vx: f64, vy: f64) -> Option<&FooterZone> {
        self.footer_zones.iter().find(|z| z.contains(vx, vy))
    }

    /// Append a row-drag handle zone to the frame.
    #[inline]
    pub fn push_row_drag_zone(&mut self, z: RowDragZone) {
        self.row_drag_zones.push(z);
    }

    /// Return the row-drag handle zone that contains `(vx, vy)` (bounded
    /// by the visible rows, like [`Self::hit_tree_toggle`]).
    pub fn hit_row_drag(&self, vx: f64, vy: f64) -> Option<&RowDragZone> {
        self.row_drag_zones.iter().find(|z| z.contains(vx, vy))
    }

    /// Append a tree chevron zone to the frame.
    #[inline]
    pub fn push_tree_zone(&mut self, z: TreeToggleZone) {
        self.tree_zones.push(z);
    }

    /// Return the tree chevron zone that contains `(vx, vy)`. Only
    /// visible rows have zones, so this scan is bounded by the viewport,
    /// not by the row count.
    pub fn hit_tree_toggle(&self, vx: f64, vy: f64) -> Option<&TreeToggleZone> {
        self.tree_zones.iter().find(|z| z.contains(vx, vy))
    }

    /// Return the number of primitives in this frame.
    pub fn primitive_count(&self) -> usize {
        self.primitives.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::{
        Color, LinePrimitive, RectPrimitive, TextPrimitive,
    };

    #[test]
    fn new_frame_is_empty() {
        let f = SceneFrame::new(800.0, 600.0, 2.0);
        assert_eq!(f.primitive_count(), 0);
        assert!(f.primitives.is_empty());
    }

    #[test]
    fn new_frame_stores_dimensions() {
        let f = SceneFrame::new(1024.0, 768.0, 1.5);
        assert_eq!(f.viewport_width, 1024.0);
        assert_eq!(f.viewport_height, 768.0);
        assert_eq!(f.dpr, 1.5);
    }

    #[test]
    fn push_increments_count() {
        let mut f = SceneFrame::new(100.0, 100.0, 1.0);
        f.push(ScenePrimitive::Rect(RectPrimitive {
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
            fill: Color::rgb(0, 0, 0),
            stroke: None,
            stroke_width: 0.0,
            corner_radius: 0.0,
            clip: None,
        }));
        assert_eq!(f.primitive_count(), 1);

        f.push(ScenePrimitive::Line(LinePrimitive {
            x1: 0.0,
            y1: 0.0,
            x2: 10.0,
            y2: 10.0,
            color: Color::rgb(0, 0, 0),
            width: 1.0,
        }));
        assert_eq!(f.primitive_count(), 2);
    }

    #[test]
    fn primitives_preserve_push_order() {
        let mut f = SceneFrame::new(100.0, 100.0, 1.0);
        f.push(ScenePrimitive::Rect(RectPrimitive {
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
            fill: Color::rgb(255, 0, 0),
            stroke: None,
            stroke_width: 0.0,
            corner_radius: 0.0,
            clip: None,
        }));
        f.push(ScenePrimitive::Text(TextPrimitive {
            x: 0.0,
            y: 0.0,
            text: "hi".into(),
            color: Color::rgb(0, 0, 0),
            font_size: 12.0,
            bold: false,
            italic: false,
            clip: None,
            align: crate::primitives::TextAlign::Left,
            max_width: None,
        }));

        assert!(matches!(f.primitives[0], ScenePrimitive::Rect(_)));
        assert!(matches!(f.primitives[1], ScenePrimitive::Text(_)));
    }

    #[test]
    fn default_frame_is_zero() {
        let f = SceneFrame::default();
        assert_eq!(f.viewport_width, 0.0);
        assert_eq!(f.viewport_height, 0.0);
        assert_eq!(f.dpr, 0.0);
        assert_eq!(f.primitive_count(), 0);
    }

    #[test]
    fn frame_clone() {
        let mut f = SceneFrame::new(800.0, 600.0, 1.0);
        f.push(ScenePrimitive::Rect(RectPrimitive {
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
            fill: Color::rgb(0, 0, 0),
            stroke: None,
            stroke_width: 0.0,
            corner_radius: 0.0,
            clip: None,
        }));
        let f2 = f.clone();
        assert_eq!(f2.primitive_count(), 1);
        assert_eq!(f2.viewport_width, 800.0);
    }

    #[test]
    fn frame_debug_does_not_panic() {
        let f = SceneFrame::new(800.0, 600.0, 1.0);
        let _ = format!("{:?}", f);
    }

    // ── ButtonZone ────────────────────────────────────────

    fn make_zone() -> ButtonZone {
        ButtonZone {
            row: 0,
            col: 0,
            button_id: "btn".into(),
            x: 10.0,
            y: 20.0,
            width: 50.0,
            height: 24.0,
        }
    }

    #[test]
    fn button_zone_contains_inside() {
        let z = make_zone();
        assert!(z.contains(35.0, 32.0));
    }

    #[test]
    fn button_zone_contains_left_edge() {
        let z = make_zone();
        assert!(z.contains(10.0, 20.0));
    }

    #[test]
    fn button_zone_contains_right_edge_is_outside() {
        let z = make_zone();
        assert!(!z.contains(60.0, 32.0));
    }

    #[test]
    fn button_zone_contains_bottom_edge_is_outside() {
        let z = make_zone();
        assert!(!z.contains(35.0, 44.0));
    }

    #[test]
    fn button_zone_contains_outside_left() {
        let z = make_zone();
        assert!(!z.contains(9.9, 32.0));
    }

    #[test]
    fn push_button_zone_increments_count() {
        let mut f = SceneFrame::new(800.0, 600.0, 1.0);
        assert_eq!(f.button_zones.len(), 0);
        f.push_button_zone(make_zone());
        assert_eq!(f.button_zones.len(), 1);
        f.push_button_zone(make_zone());
        assert_eq!(f.button_zones.len(), 2);
    }

    #[test]
    fn hit_button_returns_matching_zone() {
        let mut f = SceneFrame::new(800.0, 600.0, 1.0);
        f.push_button_zone(make_zone());
        let hit = f.hit_button(35.0, 32.0);
        assert!(hit.is_some());
        assert_eq!(hit.unwrap().button_id, "btn");
    }

    #[test]
    fn hit_button_returns_none_on_miss() {
        let mut f = SceneFrame::new(800.0, 600.0, 1.0);
        f.push_button_zone(make_zone());
        assert!(f.hit_button(0.0, 0.0).is_none());
    }

    #[test]
    fn hit_button_returns_first_match() {
        let mut f = SceneFrame::new(800.0, 600.0, 1.0);
        f.push_button_zone(ButtonZone {
            button_id: "first".into(),
            ..make_zone()
        });
        f.push_button_zone(ButtonZone {
            button_id: "second".into(),
            ..make_zone()
        });
        let hit = f.hit_button(35.0, 32.0);
        assert_eq!(hit.unwrap().button_id, "first");
    }
}
