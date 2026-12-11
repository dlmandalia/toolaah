//! The seven G7 paths (03-hld-wa-path §2 "G7 method"; 00-bench-hooks §2).

/// One measured path. `as_str` is the `metric_latency.path` value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LatencyPath {
    Code,
    Cloud,
    Local,
    File,
    UiSave,
    Reallot,
    Dashboard,
}

impl LatencyPath {
    /// Every path, in G7 order.
    pub const ALL: [LatencyPath; 7] = [
        LatencyPath::Code,
        LatencyPath::Cloud,
        LatencyPath::Local,
        LatencyPath::File,
        LatencyPath::UiSave,
        LatencyPath::Reallot,
        LatencyPath::Dashboard,
    ];

    /// Stable lower-case name, also the `summary.json` number prefix.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Code => "code",
            Self::Cloud => "cloud",
            Self::Local => "local",
            Self::File => "file",
            Self::UiSave => "ui_save",
            Self::Reallot => "reallot",
            Self::Dashboard => "dashboard",
        }
    }

    /// Inverse of [`LatencyPath::as_str`]; `None` for any other text.
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.as_str() == s)
    }

    /// WA reply paths, measured t0 -> t7 with the 60 s NFR-1 maximum.
    pub fn is_wa(self) -> bool {
        matches!(self, Self::Code | Self::Cloud | Self::Local | Self::File)
    }
}
