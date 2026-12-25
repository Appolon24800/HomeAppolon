//! The pages that are one record each: every line is where its value is and what it is called.

use std::rc::Rc;
use std::time::Duration;

use api::{
    AllowFingerprinting, Arr, Authentication, AuthenticationRequired, CertificateValidation,
    Config, Country, DownloadClientConfig, EpisodeTitleRequired, FileDate, HostConfig,
    ImportListConfig, IndexerConfig, ListSyncLevel, MediaManagementConfig, MetadataConfig,
    MetadataProviderConfig, NamingConfig, ProperDownloads, ProxyKind, RescanAfterRefresh,
    SeasonPackUpgrade, WriteAudioTags,
};
use gpui::prelude::*;
use gpui::{App, Context, Entity, Task, div, px};
use model::{AppType, Policy};
use serde_json::Value;

use crate::action::Action;
use crate::form::{Choice, Form, Kind, Spec, names, sheet_title};
use crate::kit::{Button, Icon, Row, Type as _, col, group_header, line};
use crate::record::{Record, RecordPage, json_of, plain, typed};
use crate::theme::ActiveTheme as _;
use crate::{Services, shell};

fn page<C: Config + Send + 'static>(
    arr: Arr,
    title: &'static str,
    specs: impl Fn(&Value, &App) -> Vec<Spec> + 'static,
    cx: &mut Context<RecordPage>,
) -> RecordPage {
    RecordPage::new(arr.clone(), record::<C>(&arr, title, specs, cx), cx)
}

fn record<C: Config + Send + 'static>(
    arr: &Arr,
    title: &'static str,
    specs: impl Fn(&Value, &App) -> Vec<Spec> + 'static,
    cx: &mut App,
) -> Record {
    let saved = arr.clone();
    Record::new(
        title,
        json_of(arr.config::<C>(), cx),
        specs,
        move |value, _| Some(plain(saved.save_config(&typed::<C>(value)?))),
    )
    .stays()
}

/// Leaves out the lines whose value this version of the server does not send.
fn known(specs: Vec<Spec>, value: &Value) -> Vec<Spec> {
    specs
        .into_iter()
        .filter(|spec| spec.kind == Kind::Header || value.pointer(&spec.at).is_some())
        .collect()
}

pub fn media_management(arr: Arr, cx: &mut Context<RecordPage>) -> RecordPage {
    let app = arr.app;
    page::<MediaManagementConfig>(
        arr,
        "Media management",
        move |value, _| {
            let dates = match app {
                AppType::Radarr => names(&[FileDate::None, FileDate::Cinemas, FileDate::Release]),
                AppType::Lidarr => names(&[FileDate::None, FileDate::AlbumReleaseDate]),
                _ => names(&[FileDate::None, FileDate::LocalAirDate, FileDate::UtcAirDate]),
            };
            known(
                vec![
                    Spec::header("Folders"),
                    Spec::toggle("/createEmptyMovieFolders", "Create empty movie folders"),
                    Spec::toggle("/createEmptySeriesFolders", "Create empty series folders"),
                    Spec::toggle("/createEmptyArtistFolders", "Create empty artist folders"),
                    Spec::toggle("/deleteEmptyFolders", "Delete empty folders"),
                    Spec::toggle("/autoRenameFolders", "Rename folders when titles change"),
                    Spec::header("Importing"),
                    Spec::choice(
                        "/episodeTitleRequired",
                        "Wait for episode titles",
                        names(EpisodeTitleRequired::ALL),
                    ),
                    Spec::toggle("/copyUsingHardlinks", "Use hard links instead of copies"),
                    Spec::toggle("/importExtraFiles", "Import extra files"),
                    Spec::text("/extraFileExtensions", "Extra file types")
                        .help("srt, nfo")
                        .when("/importExtraFiles", true),
                    Spec::toggle(
                        "/skipFreeSpaceCheckWhenImporting",
                        "Skip the free space check",
                    )
                    .advanced(),
                    Spec::number("/minimumFreeSpaceWhenImporting", "Minimum free space")
                        .unit("MB")
                        .advanced(),
                    Spec::toggle("/useScriptImport", "Import with a script").advanced(),
                    Spec::new("/scriptImportPath", "Script", Kind::Path { files: true })
                        .when("/useScriptImport", true)
                        .advanced(),
                    Spec::text("/userRejectedExtensions", "Rejected file types").advanced(),
                    Spec::choice(
                        "/seasonPackUpgrade",
                        "Season packs as upgrades",
                        names(SeasonPackUpgrade::ALL),
                    )
                    .advanced(),
                    Spec::number("/seasonPackUpgradeThreshold", "Episodes that must improve")
                        .unit("%")
                        .when("/seasonPackUpgrade", "threshold")
                        .advanced(),
                    Spec::header("Files"),
                    Spec::toggle(
                        "/autoUnmonitorPreviouslyDownloadedMovies",
                        "Stop monitoring deleted movies",
                    ),
                    Spec::toggle(
                        "/autoUnmonitorPreviouslyDownloadedEpisodes",
                        "Stop monitoring deleted episodes",
                    ),
                    Spec::toggle(
                        "/autoUnmonitorPreviouslyDownloadedTracks",
                        "Stop monitoring deleted tracks",
                    ),
                    Spec::choice(
                        "/downloadPropersAndRepacks",
                        "Propers and repacks",
                        names(ProperDownloads::ALL),
                    ),
                    Spec::toggle("/enableMediaInfo", "Read details from video files"),
                    Spec::toggle("/watchLibraryForChanges", "Watch the folders for changes"),
                    Spec::choice(
                        "/rescanAfterRefresh",
                        "Rescan after an update",
                        names(RescanAfterRefresh::ALL),
                    ),
                    Spec::choice(
                        "/allowFingerprinting",
                        "Recognize music by its sound",
                        names(AllowFingerprinting::ALL),
                    ),
                    Spec::choice("/fileDate", "Date of files", dates).advanced(),
                    Spec::folder("/recycleBin", "Recycling bin"),
                    Spec::number("/recycleBinCleanupDays", "Empty the bin after").unit("days"),
                    Spec::header("Permissions"),
                    Spec::toggle("/setPermissionsLinux", "Set permissions"),
                    Spec::text("/chmodFolder", "Folder permissions")
                        .when("/setPermissionsLinux", true),
                    Spec::text("/chownGroup", "Group").when("/setPermissionsLinux", true),
                ],
                value,
            )
        },
        cx,
    )
}

/// What the server makes of the names while the user changes them.
struct Examples {
    lines: Vec<(String, String)>,
    asked: Option<Value>,
    asking: Option<Task<()>>,
}

fn example_name(key: &str) -> &'static str {
    match key {
        "movieExample" => "Movie",
        "movieFolderExample" => "Movie folder",
        "singleEpisodeExample" => "Episode",
        "multiEpisodeExample" => "Several episodes",
        "dailyEpisodeExample" => "Daily episode",
        "animeEpisodeExample" => "Anime episode",
        "animeMultiEpisodeExample" => "Several anime episodes",
        "seriesFolderExample" => "Series folder",
        "seasonFolderExample" => "Season folder",
        "specialsFolderExample" => "Specials folder",
        "singleTrackExample" => "Track",
        "multiDiscTrackExample" => "Track of several discs",
        "artistFolderExample" => "Artist folder",
        "albumFolderExample" => "Album folder",
        _ => "Example",
    }
}

impl Examples {
    /// Asks once the typing pauses.
    fn ask(&mut self, arr: &Arr, value: &Value, cx: &mut Context<Self>) {
        if self.asked.as_ref() == Some(value) {
            return;
        }
        self.asked = Some(value.clone());
        let Some(config) = typed::<NamingConfig>(value) else {
            return;
        };
        let client = cx.global::<Services>().client.clone();
        let get = arr.naming_examples(&config);
        self.asking = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(400))
                .await;
            let Ok(answer) = client.load(&get, Policy::Fresh).await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.lines = answer
                    .value
                    .into_iter()
                    .filter_map(|(key, value)| {
                        let text = value.as_str()?.to_owned();
                        (!text.is_empty()).then(|| (example_name(&key).to_owned(), text))
                    })
                    .collect();
                cx.notify();
            })
            .ok();
        }));
    }
}

fn tokens(app: AppType) -> Vec<(&'static str, &'static [&'static str])> {
    let file: (&str, &[&str]) = (
        "Quality and file",
        &[
            "{Quality Full}",
            "{Quality Title}",
            "{MediaInfo VideoCodec}",
            "{MediaInfo AudioCodec}",
            "{MediaInfo AudioChannels}",
            "{MediaInfo VideoDynamicRange}",
            "{Custom Formats}",
            "{Release Group}",
            "{Original Title}",
            "{Original Filename}",
        ],
    );
    match app {
        AppType::Radarr => vec![
            (
                "Movie",
                &[
                    "{Movie Title}",
                    "{Movie CleanTitle}",
                    "{Movie TitleThe}",
                    "{Movie OriginalTitle}",
                    "{Release Year}",
                    "{Movie Collection}",
                    "{Movie Certification}",
                    "{ImdbId}",
                    "{TmdbId}",
                    "{Edition Tags}",
                ],
            ),
            file,
        ],
        AppType::Lidarr => vec![
            (
                "Artist and album",
                &[
                    "{Artist Name}",
                    "{Artist CleanName}",
                    "{Artist NameThe}",
                    "{Artist Disambiguation}",
                    "{Album Title}",
                    "{Album CleanTitle}",
                    "{Album Type}",
                    "{Release Year}",
                ],
            ),
            (
                "Track",
                &[
                    "{track:00}",
                    "{medium:00}",
                    "{Track Title}",
                    "{Track ArtistName}",
                    "{Medium Format}",
                ],
            ),
            file,
        ],
        _ => vec![
            (
                "Series",
                &[
                    "{Series Title}",
                    "{Series CleanTitle}",
                    "{Series TitleYear}",
                    "{Series TitleThe}",
                    "{Series Year}",
                    "{ImdbId}",
                    "{TvdbId}",
                ],
            ),
            (
                "Episode",
                &[
                    "{season:00}",
                    "{episode:00}",
                    "{absolute:000}",
                    "{Air-Date}",
                    "{Episode Title}",
                    "{Episode CleanTitle}",
                ],
            ),
            file,
        ],
    }
}

fn token_sheet(app: AppType, cx: &mut App) {
    shell::sheet(
        move |_, cx| {
            col()
                .child(sheet_title("Tokens", cx))
                .children(
                    tokens(app)
                        .into_iter()
                        .enumerate()
                        .map(|(group, (title, tokens))| {
                            col().child(group_header(title, cx)).children(
                                tokens.iter().enumerate().map(|(index, token)| {
                                    Row::new(("token", group * 100 + index), *token)
                                        .trailing(
                                            div().p(px(12.)).child(Icon::ContentCopy.view(cx)),
                                        )
                                        .on_click(move |_, _, cx| {
                                            cx.global::<Services>().platform.copy(token, false);
                                            shell::close(cx);
                                            shell::toast("Copied. Paste it in a format.", cx);
                                        })
                                }),
                            )
                        }),
                )
                .into_any_element()
        },
        cx,
    );
}

pub fn naming(arr: Arr, cx: &mut Context<RecordPage>) -> RecordPage {
    let app = arr.app;
    let examples = cx.new(|_| Examples {
        lines: Vec::new(),
        asked: None,
        asking: None,
    });
    let specs = move |value: &Value, _: &App| {
        // Radarr and Sonarr name the ways to replace a colon differently.
        let colons = match app {
            AppType::Radarr => names(&["delete", "dash", "spaceDash", "spaceDashSpace", "smart"]),
            _ => [
                "Delete",
                "Dash",
                "Space dash",
                "Space dash space",
                "Smart",
                "Own",
            ]
            .into_iter()
            .enumerate()
            .map(|(index, label)| Choice::new(index as i64, label))
            .collect(),
        };
        let styles = [
            "Extend",
            "Duplicate",
            "Repeat",
            "Scene",
            "Range",
            "Prefixed range",
        ];
        known(
            vec![
                Spec::toggle("/renameMovies", "Rename movies"),
                Spec::toggle("/renameEpisodes", "Rename episodes"),
                Spec::toggle("/renameTracks", "Rename tracks"),
                Spec::toggle(
                    "/replaceIllegalCharacters",
                    "Replace characters that files cannot have",
                ),
                Spec::choice("/colonReplacementFormat", "Replace colons with", colons)
                    .when("/replaceIllegalCharacters", true),
                Spec::text(
                    "/customColonReplacementFormat",
                    "Own replacement for colons",
                )
                .when("/colonReplacementFormat", 5),
                Spec::header("Formats"),
                Spec::text("/standardMovieFormat", "Movie").when("/renameMovies", true),
                Spec::text("/movieFolderFormat", "Movie folder"),
                Spec::text("/standardEpisodeFormat", "Episode").when("/renameEpisodes", true),
                Spec::text("/dailyEpisodeFormat", "Daily episode").when("/renameEpisodes", true),
                Spec::text("/animeEpisodeFormat", "Anime episode").when("/renameEpisodes", true),
                Spec::text("/seriesFolderFormat", "Series folder"),
                Spec::text("/seasonFolderFormat", "Season folder"),
                Spec::text("/specialsFolderFormat", "Specials folder"),
                Spec::choice(
                    "/multiEpisodeStyle",
                    "Several episodes in a file",
                    styles
                        .into_iter()
                        .enumerate()
                        .map(|(index, label)| Choice::new(index as i64, label))
                        .collect(),
                )
                .when("/renameEpisodes", true),
                Spec::text("/standardTrackFormat", "Track").when("/renameTracks", true),
                Spec::text("/multiDiscTrackFormat", "Track of several discs")
                    .when("/renameTracks", true),
                Spec::text("/artistFolderFormat", "Artist folder"),
            ],
            value,
        )
    };
    let asked = arr.clone();
    let shown = examples.clone();
    let record = record::<NamingConfig>(&arr, "Naming", specs, cx)
        .watch(&examples)
        .extra(move |form: &Entity<Form>, _, cx| {
            let value = form.read(cx).value().clone();
            shown.update(cx, |examples, cx| examples.ask(&asked, &value, cx));
            let lines = shown.read(cx).lines.clone();
            let scheme = cx.scheme();
            col()
                .child(
                    line().px(px(4.)).child(
                        Button::text("tokens", "Tokens")
                            .icon(Icon::Label)
                            .on_click(move |_, _, cx| token_sheet(app, cx)),
                    ),
                )
                .when(!lines.is_empty(), |this| {
                    this.child(group_header("Preview", cx))
                })
                .children(lines.into_iter().map(|(name, text)| {
                    col()
                        .px(px(16.))
                        .py(px(6.))
                        .child(
                            div()
                                .label_medium()
                                .text_color(scheme.on_surface_variant)
                                .child(name),
                        )
                        .child(
                            div()
                                .body_medium()
                                .text_color(scheme.on_surface)
                                .child(text),
                        )
                }))
                .into_any_element()
        });
    RecordPage::new(arr, record, cx)
}

pub fn indexers(arr: Arr, cx: &mut Context<RecordPage>) -> RecordPage {
    page::<IndexerConfig>(
        arr,
        "Indexer options",
        |value, _| {
            known(
                vec![
                    Spec::number("/rssSyncInterval", "RSS sync every")
                        .unit("minutes")
                        .help("0 turns it off"),
                    Spec::number("/minimumAge", "Minimum age").unit("minutes"),
                    Spec::number("/retention", "Retention").unit("days"),
                    Spec::number("/maximumSize", "Maximum size")
                        .unit("MB")
                        .help("0 sets no limit"),
                    Spec::number("/availabilityDelay", "Availability delay").unit("days"),
                    Spec::toggle("/preferIndexerFlags", "Prefer releases with indexer flags"),
                    Spec::toggle("/allowHardcodedSubs", "Allow hard coded subtitles"),
                    Spec::text("/whitelistedHardcodedSubs", "Allowed hard coded subtitles"),
                ],
                value,
            )
        },
        cx,
    )
}

pub fn clients(arr: Arr, cx: &mut Context<RecordPage>) -> RecordPage {
    page::<DownloadClientConfig>(
        arr,
        "Download options",
        |value, _| {
            known(
                vec![
                    Spec::toggle(
                        "/enableCompletedDownloadHandling",
                        "Import completed downloads",
                    ),
                    Spec::toggle("/autoRedownloadFailed", "Search again after a failure"),
                    Spec::toggle(
                        "/autoRedownloadFailedFromInteractiveSearch",
                        "Also for releases chosen by hand",
                    )
                    .when("/autoRedownloadFailed", true),
                    Spec::number(
                        "/checkForFinishedDownloadInterval",
                        "Check for finished downloads every",
                    )
                    .unit("minutes"),
                    Spec::text("/downloadClientWorkingFolders", "Working folders").advanced(),
                ],
                value,
            )
        },
        cx,
    )
}

pub fn lists(arr: Arr, cx: &mut Context<RecordPage>) -> RecordPage {
    page::<ImportListConfig>(
        arr,
        "List options",
        |value, _| {
            known(
                vec![
                    Spec::choice(
                        "/listSyncLevel",
                        "What is no longer on a list",
                        names(ListSyncLevel::ALL),
                    ),
                    Spec::number("/listSyncTag", "Tag").when("/listSyncLevel", "keepAndTag"),
                ],
                value,
            )
        },
        cx,
    )
}

pub fn metadata(arr: Arr, cx: &mut Context<RecordPage>) -> RecordPage {
    if arr.app == AppType::Lidarr {
        return page::<MetadataProviderConfig>(
            arr,
            "Tags in files",
            |value, _| {
                known(
                    vec![
                        Spec::choice(
                            "/writeAudioTags",
                            "Write tags to music files",
                            names(WriteAudioTags::ALL),
                        ),
                        Spec::toggle("/scrubAudioTags", "Remove tags that were there"),
                        Spec::toggle("/embedCoverArt", "Put the cover in the files"),
                        Spec::text("/metadataSource", "Metadata source").advanced(),
                    ],
                    value,
                )
            },
            cx,
        );
    }
    page::<MetadataConfig>(
        arr,
        "Certifications",
        |_, _| {
            vec![Spec::choice(
                "/certificationCountry",
                "Country",
                Country::ALL
                    .iter()
                    .map(|country| Choice::new(country.as_str(), country.as_str().to_uppercase()))
                    .collect(),
            )]
        },
        cx,
    )
}

pub fn general(arr: Arr, cx: &mut Context<RecordPage>) -> RecordPage {
    let (restart, stop) = (arr.clone(), arr.clone());
    let specs = |value: &Value, _: &App| {
        known(
            vec![
                Spec::header("Host"),
                Spec::text("/instanceName", "Instance name"),
                Spec::text("/bindAddress", "Bind address").help("* for all"),
                Spec::number("/port", "Port"),
                Spec::text("/urlBase", "URL base"),
                Spec::text("/applicationUrl", "Application URL"),
                Spec::toggle("/enableSsl", "SSL"),
                Spec::number("/sslPort", "SSL port").when("/enableSsl", true),
                Spec::new("/sslCertPath", "Certificate", Kind::Path { files: true })
                    .when("/enableSsl", true),
                Spec::new("/sslKeyPath", "Certificate key", Kind::Path { files: true })
                    .when("/enableSsl", true),
                Spec::new("/sslCertPassword", "Certificate password", Kind::Secret)
                    .when("/enableSsl", true),
                Spec::toggle("/launchBrowser", "Open a browser at start").advanced(),
                Spec::header("Security"),
                Spec::choice(
                    "/authenticationMethod",
                    "Authentication",
                    names(Authentication::ALL),
                ),
                Spec::choice(
                    "/authenticationRequired",
                    "Require it",
                    vec![
                        Choice::new(AuthenticationRequired::Enabled.as_str(), "Always"),
                        Choice::new(
                            AuthenticationRequired::DisabledForLocalAddresses.as_str(),
                            "Not for local addresses",
                        ),
                    ],
                ),
                Spec::text("/username", "User name"),
                Spec::new("/password", "Password", Kind::Secret),
                Spec::new("/passwordConfirmation", "Password again", Kind::Secret),
                Spec::choice(
                    "/certificateValidation",
                    "Check certificates",
                    names(CertificateValidation::ALL),
                ),
                Spec::header("Proxy"),
                Spec::toggle("/proxyEnabled", "Use a proxy"),
                Spec::choice("/proxyType", "Type", names(ProxyKind::ALL))
                    .when("/proxyEnabled", true),
                Spec::text("/proxyHostname", "Host").when("/proxyEnabled", true),
                Spec::number("/proxyPort", "Port").when("/proxyEnabled", true),
                Spec::text("/proxyUsername", "User name").when("/proxyEnabled", true),
                Spec::new("/proxyPassword", "Password", Kind::Secret).when("/proxyEnabled", true),
                Spec::text("/proxyBypassFilter", "Addresses without the proxy")
                    .when("/proxyEnabled", true),
                Spec::toggle("/proxyBypassLocalAddresses", "Not for local addresses")
                    .when("/proxyEnabled", true),
                Spec::header("Logs"),
                Spec::choice("/logLevel", "Level", names(&["info", "debug", "trace"])),
                Spec::number("/logSizeLimit", "Size limit")
                    .unit("MB")
                    .advanced(),
                Spec::toggle("/analyticsEnabled", "Send anonymous usage data"),
                Spec::header("Updates"),
                Spec::text("/branch", "Branch").advanced(),
                Spec::toggle("/updateAutomatically", "Install updates by itself"),
                Spec::header("Backups"),
                Spec::folder("/backupFolder", "Folder").advanced(),
                Spec::number("/backupInterval", "Every").unit("days"),
                Spec::number("/backupRetention", "Keep for").unit("days"),
            ],
            value,
        )
    };
    let record = record::<HostConfig>(&arr, "General", specs, cx).extra(move |_, _, _| {
        let ask = |arr: Arr, stop: bool| {
            Rc::new(move |cx: &mut App| {
                let arr = arr.clone();
                shell::confirm(
                    if stop {
                        "Shut the server down?"
                    } else {
                        "Restart the server?"
                    },
                    match stop {
                        true => "The app cannot start it again.",
                        false => "It is away for a moment.",
                    },
                    if stop { "Shut down" } else { "Restart" },
                    move |_, cx| {
                        let write = if stop { arr.shut_down() } else { arr.restart() };
                        Action::new(write)
                            .done(if stop { "Shutting down" } else { "Restarting" })
                            .run(cx);
                    },
                    cx,
                );
            })
        };
        let (again, down) = (ask(restart.clone(), false), ask(stop.clone(), true));
        line()
            .px(px(4.))
            .child(
                Button::text("restart", "Restart")
                    .icon(Icon::RestartAlt)
                    .on_click(move |_, _, cx| again(cx)),
            )
            .child(
                Button::text("stop", "Shut down")
                    .icon(Icon::PowerSettingsNew)
                    .danger(true)
                    .on_click(move |_, _, cx| down(cx)),
            )
            .into_any_element()
    });
    RecordPage::new(arr, record, cx)
}
