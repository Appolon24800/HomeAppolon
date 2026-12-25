//! Google's Material icons (Apache 2.0, see `assets/icons/LICENSE`), compiled in, so a host needs
//! no asset source.

use gpui::prelude::*;
use gpui::{App, Hsla, Pixels, Svg, px, svg};

use crate::theme::ActiveTheme as _;

macro_rules! icons {
    ($($name:ident $file:literal,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Icon { $($name,)* }

        impl Icon {
            fn data(self) -> &'static [u8] {
                match self {
                    $(Self::$name => include_bytes!(concat!("../../assets/icons/", $file, ".svg")),)*
                }
            }
        }
    };
}

icons! {
    Add "add",
    AddCircleOutline "add_circle_outline",
    Album "album",
    ArrowBack "arrow_back",
    ArrowDownward "arrow_downward",
    ArrowDropDown "arrow_drop_down",
    ArrowForward "arrow_forward",
    ArrowUpward "arrow_upward",
    AutoAwesome "auto_awesome",
    BarChart "bar_chart",
    Block "block",
    Bolt "bolt",
    Bookmark "bookmark",
    BookmarkBorder "bookmark_border",
    CalendarMonth "calendar_month",
    Category "category",
    Check "check",
    CheckBox "check_box",
    CheckBoxOutlineBlank "check_box_outline_blank",
    CheckCircle "check_circle",
    ChevronLeft "chevron_left",
    ChevronRight "chevron_right",
    Close "close",
    CloudOff "cloud_off",
    CloudUpload "cloud_upload",
    ContentCopy "content_copy",
    ContentCut "content_cut",
    ContentPaste "content_paste",
    CreateNewFolder "create_new_folder",
    Delete "delete",
    DeleteSweep "delete_sweep",
    Description "description",
    Dns "dns",
    DoneAll "done_all",
    Download "download",
    DownloadDone "download_done",
    DriveFileMove "drive_file_move",
    DriveFileRenameOutline "drive_file_rename_outline",
    Edit "edit",
    Error "error",
    ErrorOutline "error_outline",
    Event "event",
    ExpandLess "expand_less",
    ExpandMore "expand_more",
    Explicit "explicit",
    FilterList "filter_list",
    Fingerprint "fingerprint",
    Folder "folder",
    FolderOpen "folder_open",
    GridView "grid_view",
    Hearing "hearing",
    History "history",
    Home "home",
    HourglassEmpty "hourglass_empty",
    Inbox "inbox",
    IndeterminateCheckBox "indeterminate_check_box",
    Info "info",
    Input "input",
    KeyboardArrowDown "keyboard_arrow_down",
    KeyboardArrowUp "keyboard_arrow_up",
    Label "label",
    Language "language",
    LibraryBooks "library_books",
    LibraryMusic "library_music",
    Link "link",
    LiveTv "live_tv",
    Lock "lock",
    Logout "logout",
    Mail "mail",
    ManageSearch "manage_search",
    MoreVert "more_vert",
    Movie "movie",
    MovieFilter "movie_filter",
    MusicNote "music_note",
    Notifications "notifications",
    OpenInNew "open_in_new",
    Palette "palette",
    Pause "pause",
    Person "person",
    PersonSearch "person_search",
    PlayArrow "play_arrow",
    PowerSettingsNew "power_settings_new",
    QrCodeScanner "qr_code_scanner",
    QueryStats "query_stats",
    RadioButtonChecked "radio_button_checked",
    RadioButtonUnchecked "radio_button_unchecked",
    Refresh "refresh",
    Remove "remove",
    Replay "replay",
    RestartAlt "restart_alt",
    RssFeed "rss_feed",
    Save "save",
    Schedule "schedule",
    Science "science",
    Search "search",
    SelectAll "select_all",
    Settings "settings",
    Share "share",
    Sort "sort",
    Star "star",
    StarOutline "star_outline",
    Storage "storage",
    Subtitles "subtitles",
    SwapVert "swap_vert",
    Sync "sync",
    SystemUpdateAlt "system_update_alt",
    TaskAlt "task_alt",
    Today "today",
    Translate "translate",
    Tune "tune",
    Tv "tv",
    Update "update",
    Upload "upload",
    VideoLibrary "video_library",
    ViewList "view_list",
    Visibility "visibility",
    VisibilityOff "visibility_off",
    VpnLock "vpn_lock",
    Warning "warning",
}

impl Icon {
    /// The icon at 24 dp in the usual color of icons.
    pub fn view(self, cx: &App) -> Svg {
        self.sized(px(24.), cx.scheme().on_surface_variant)
    }

    pub fn sized(self, side: Pixels, color: Hsla) -> Svg {
        svg()
            .data(self.data())
            .size(side)
            .flex_none()
            .text_color(color)
    }
}
