//! The six docking modes of the island and their geometry contract.

use serde::{Deserialize, Serialize};

/// Where the island sits on the screen and how it is attached to the edge.
///
/// The first three are edge-anchored (`layer-shell` anchors + zero margin);
/// the floating variants keep a small gap from the screen edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, clap::ValueEnum, Default)]
#[serde(rename_all = "kebab-case")]
pub enum DockMode {
    /// Floating at the top centre (8 px gap, fully rounded).
    #[default]
    FloatingTop,
    /// Attached to the top edge — the notch with concave ears.
    DockedTop,
    /// Attached to the left edge (zero gap, flat left side).
    DockedLeft,
    /// Attached to the right edge (zero gap, flat right side).
    DockedRight,
    /// Floating near the left edge (10 px gap).
    FloatingLeft,
    /// Floating near the right edge (10 px gap).
    FloatingRight,
}

impl DockMode {
    pub const ALL: [DockMode; 6] = [
        DockMode::FloatingTop,
        DockMode::DockedTop,
        DockMode::DockedLeft,
        DockMode::DockedRight,
        DockMode::FloatingLeft,
        DockMode::FloatingRight,
    ];

    /// Advances to the next mode (used by the cycle button in the menu).
    pub fn next(self) -> DockMode {
        match self {
            DockMode::FloatingTop => DockMode::DockedTop,
            DockMode::DockedTop => DockMode::FloatingLeft,
            DockMode::FloatingLeft => DockMode::DockedLeft,
            DockMode::DockedLeft => DockMode::FloatingRight,
            DockMode::FloatingRight => DockMode::DockedRight,
            DockMode::DockedRight => DockMode::FloatingTop,
        }
    }

    pub fn is_top(self) -> bool {
        matches!(self, DockMode::FloatingTop | DockMode::DockedTop)
    }

    pub fn is_vertical(self) -> bool {
        matches!(
            self,
            DockMode::DockedLeft | DockMode::DockedRight | DockMode::FloatingLeft | DockMode::FloatingRight
        )
    }

    /// True when the mode touches the screen edge (flat side, no rim light).
    pub fn is_attached(self) -> bool {
        matches!(self, DockMode::DockedTop | DockMode::DockedLeft | DockMode::DockedRight)
    }

    /// Gap from the attached edge of the screen, logical pixels.
    pub fn screen_margin(self) -> i32 {
        match self {
            DockMode::FloatingTop => 8,
            DockMode::FloatingLeft | DockMode::FloatingRight => 10,
            DockMode::DockedTop | DockMode::DockedLeft | DockMode::DockedRight => 0,
        }
    }

    /// Stable CSS identifier, e.g. `floating-top`.
    pub fn as_str(self) -> &'static str {
        match self {
            DockMode::FloatingTop => "floating-top",
            DockMode::DockedTop => "docked-top",
            DockMode::DockedLeft => "docked-left",
            DockMode::DockedRight => "docked-right",
            DockMode::FloatingLeft => "floating-left",
            DockMode::FloatingRight => "floating-right",
        }
    }
}

impl std::fmt::Display for DockMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}
