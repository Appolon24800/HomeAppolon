use crate::ServerId;

/// Something changed. Screens reload what they show from the backend, which answers from its
/// store, so an event carries no data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// Servers were added, edited, removed or reordered.
    Servers,
    /// Stored answers below `path` are stale. An empty path means all of them.
    Changed { server: ServerId, path: String },
    /// The live connection of a server came up or went down.
    Live { server: ServerId, connected: bool },
    /// Pending changes were added, sent, failed or discarded.
    Queue,
    /// The dashboard configuration, banner or favorites changed.
    Dashboard,
    /// Accounts or the signed-in identity changed.
    Account,
    /// The device went online or offline.
    Connectivity { online: bool },
    /// The proxy, theme, notification switch or another app setting changed.
    Settings,
}
