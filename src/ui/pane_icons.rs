#[derive(Clone, Copy)]
pub(crate) enum PaneIcon {
    SidebarClosed,
    SidebarOpen,
    QueueClosed,
    QueueOpen,
    HistoryClosed,
    HistoryOpen,
}
impl PaneIcon {
    pub(crate) fn sidebar(open: bool) -> Self {
        if open {
            Self::SidebarOpen
        } else {
            Self::SidebarClosed
        }
    }
    pub(crate) fn queue(history: bool, active: bool) -> Self {
        match (history, active) {
            (false, false) => Self::QueueClosed,
            (false, true) => Self::QueueOpen,
            (true, false) => Self::HistoryClosed,
            (true, true) => Self::HistoryOpen,
        }
    }
    pub(crate) fn symbol(self) -> &'static str {
        match self {
            Self::SidebarClosed => "▯",
            Self::SidebarOpen => "◧",
            Self::QueueClosed => "▷",
            Self::QueueOpen => "▶",
            Self::HistoryClosed => "◷",
            Self::HistoryOpen => "◕",
        }
    }
    #[cfg(all(feature = "desktop", target_os = "macos"))]
    pub(crate) fn svg(self) -> &'static [u8] {
        match self {
            Self::SidebarClosed => include_bytes!(
                "../../ios/Presa/Assets.xcassets/PaneSidebarClosed.imageset/PaneSidebarClosed.svg"
            ),
            Self::SidebarOpen => include_bytes!(
                "../../ios/Presa/Assets.xcassets/PaneSidebarOpen.imageset/PaneSidebarOpen.svg"
            ),
            Self::QueueClosed => include_bytes!(
                "../../ios/Presa/Assets.xcassets/PaneQueueClosed.imageset/PaneQueueClosed.svg"
            ),
            Self::QueueOpen => include_bytes!(
                "../../ios/Presa/Assets.xcassets/PaneQueueOpen.imageset/PaneQueueOpen.svg"
            ),
            Self::HistoryClosed => include_bytes!(
                "../../ios/Presa/Assets.xcassets/PaneHistoryClosed.imageset/PaneHistoryClosed.svg"
            ),
            Self::HistoryOpen => include_bytes!(
                "../../ios/Presa/Assets.xcassets/PaneHistoryOpen.imageset/PaneHistoryOpen.svg"
            ),
        }
    }
}
