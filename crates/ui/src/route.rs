//! Every page has a route. Routes are saved, so the app comes back where it was after Android
//! ended it.

use gpui::App;
use model::{AppType, ServerId};
use serde::{Deserialize, Serialize};

use crate::providers::Open;
use crate::shell::PageHandle;
use crate::{arr, bazarr, prowlarr, screens};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Route {
    Home,
    /// One search over all servers.
    Search {
        query: String,
    },
    Login,
    Settings,
    Servers,
    ServerEdit {
        id: Option<ServerId>,
        /// What a link or a dashboard service already said.
        #[serde(default)]
        app: Option<AppType>,
        #[serde(default)]
        url: String,
    },
    Proxy,
    Notifications,
    /// Changes that wait for a connection.
    Pending,
    /// The first page of a server.
    Server {
        server: ServerId,
    },
    Arr {
        server: ServerId,
        page: arr::Page,
    },
    Prowlarr {
        server: ServerId,
        page: prowlarr::Page,
    },
    Bazarr {
        server: ServerId,
        page: bazarr::Page,
    },
}

impl Route {
    pub fn server(&self) -> Option<&ServerId> {
        match self {
            Self::Server { server }
            | Self::Arr { server, .. }
            | Self::Prowlarr { server, .. }
            | Self::Bazarr { server, .. } => Some(server),
            _ => None,
        }
    }

    /// Whether the page belongs to the native half, which has the servers at its foot and always
    /// takes the phone's colors.
    pub fn is_native(&self) -> bool {
        self.server().is_some()
            || matches!(
                self,
                Self::Servers
                    | Self::Search { .. }
                    | Self::ServerEdit { .. }
                    | Self::Proxy
                    | Self::Notifications
                    | Self::Pending
            )
    }

    /// Whether the page only offers what kind of thing to add.
    pub fn is_choice(&self) -> bool {
        use crate::arr::settings::Page as Setting;
        matches!(
            self,
            Self::Prowlarr {
                page: crate::prowlarr::Page::Indexer(Open::Choose),
                ..
            } | Self::Arr {
                page: crate::arr::Page::Setting(Setting::Provider(_, Open::Choose)),
                ..
            }
        )
    }

    /// Whether the row of servers stands below the page. A form keeps that room.
    pub fn has_server_bar(&self) -> bool {
        self.is_native() && !matches!(self, Self::ServerEdit { .. })
    }

    pub(crate) fn build(&self, cx: &mut App) -> PageHandle {
        use screens::*;
        match self {
            Self::Home => PageHandle::new(home::Home::new, cx),
            Self::Search { query } => {
                let query = query.clone();
                PageHandle::new(move |cx| search::Search::new(query, cx), cx)
            }
            Self::Login => PageHandle::new(login::Login::new, cx),
            Self::Settings => PageHandle::new(settings::AppSettings::new, cx),
            Self::Servers => PageHandle::new(servers::Servers::new, cx),
            Self::ServerEdit { id, app, url } => {
                let (id, app, url) = (id.clone(), *app, url.clone());
                PageHandle::new(move |cx| server_edit::ServerEdit::new(id, app, url, cx), cx)
            }
            Self::Proxy => PageHandle::new(proxy::ProxyPage::new, cx),
            Self::Notifications => PageHandle::new(notifications::Notifications::new, cx),
            Self::Pending => PageHandle::new(pending::Pending::new, cx),
            Self::Server { server } => {
                let server = server.clone();
                PageHandle::new(move |cx| hub::Hub::new(server, cx), cx)
            }
            Self::Arr { server, page } => arr::build(server.clone(), page.clone(), cx),
            Self::Prowlarr { server, page } => prowlarr::build(server.clone(), page.clone(), cx),
            Self::Bazarr { server, page } => bazarr::build(server.clone(), page.clone(), cx),
        }
    }
}
