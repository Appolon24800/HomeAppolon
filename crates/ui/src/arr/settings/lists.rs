//! Root folders, path mappings, exclusions, tags and languages.

use std::rc::Rc;

use api::{
    Arr, ImportListExclusion, Language, Paging, RemotePathMapping, Resource, RootFolder, Tag,
    TagDetails,
};
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, SharedString, Subscription, Window, div, px};
use model::AppType;
use serde_json::{Value, json};

use super::{Page, open};
use crate::action::Action;
use crate::arr::edit::{fact, form_sheet, send_form};
use crate::arr::item::{Refs, monitor};
use crate::form::{Form, Kind, Spec, browse, names, sheet_title};
use crate::format;
use crate::kit::{
    Button, Icon, IconButton, Keyboard, Row, Scaffold, Section, SectionList, Sections, TextField,
    col, empty, line, linear_progress, pull, skeleton_rows, stale_line,
};
use crate::load::{self, Paged, Remote};
use crate::record::{Record, RecordPage, json_of, plain, typed};
use crate::shell;

type Go = Rc<dyn Fn(&Arr, i64, &mut App)>;

/// A plain list of records, each of which opens its editor.
pub struct Records<T: Resource + Clone + Send + Sync + 'static> {
    arr: Arr,
    title: &'static str,
    none: &'static str,
    icon: Icon,
    all: Entity<Remote<Vec<T>>>,
    line: Rc<dyn Fn(&T) -> String>,
    go: Go,
    list: Sections,
    _watch: Subscription,
}

impl<T: Resource + Clone + Send + Sync + 'static> Records<T> {
    pub fn new(
        arr: Arr,
        title: &'static str,
        none: &'static str,
        icon: Icon,
        line: impl Fn(&T) -> String + 'static,
        go: impl Fn(&Arr, i64, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let all = Remote::map(
            arr.list::<T>(),
            |list| {
                let mut all = list.items;
                all.sort_by_key(|item| format::folded(item.label()));
                all
            },
            cx,
        );
        let watch = cx.observe(&all, |this: &mut Self, all, cx| {
            let count = all.read(cx).value().map_or(0, |all| all.len());
            this.list.set(vec![Section::new("", count)]);
            cx.notify();
        });
        Self {
            arr,
            title,
            none,
            icon,
            all,
            line: Rc::new(line),
            go: Rc::new(go),
            list: Sections::default(),
            _watch: watch,
        }
    }
}

impl<T: Resource + Clone + Send + Sync + 'static> shell::Page for Records<T> {}

impl<T: Resource + Clone + Send + Sync + 'static> Render for Records<T> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let remote = self.all.clone();
        let (list, arr, go, line_of) = (
            &self.list,
            self.arr.clone(),
            self.go.clone(),
            self.line.clone(),
        );
        let (icon, none) = (self.icon, self.none);
        let body = load::view(
            &remote,
            window,
            cx,
            |cx| skeleton_rows(None, cx).into_any_element(),
            |all, _, cx| {
                if all.is_empty() {
                    return empty(icon, none, cx).into_any_element();
                }
                SectionList::new(list, move |_, row, _, _| {
                    let Some(item) = all.get(row) else {
                        return div().into_any_element();
                    };
                    let (arr, go, id) = (arr.clone(), go.clone(), item.id());
                    let name = match item.label().trim() {
                        "" => format!("#{id}"),
                        name => name.to_owned(),
                    };
                    Row::new(("record", id as usize), name)
                        .line(line_of(item))
                        .on_click(move |_, _, cx| go(&arr, id, cx))
                        .into_any_element()
                })
                .into_any_element()
            },
        );
        let refreshing = remote.read(cx).refreshing();
        let stale = remote.read(cx).stale();
        let (arr, go) = (self.arr.clone(), self.go.clone());
        Scaffold::new(self.title)
            .action(
                IconButton::new("add", Icon::Add, "Add").on_click(move |_, _, cx| go(&arr, 0, cx)),
            )
            .body(framed(
                "records",
                refreshing,
                stale,
                &self.list,
                move |cx| load::refresh(&remote, cx),
                body,
                cx,
            ))
    }
}

/// A list with the line for old content above it and pull to refresh around it.
pub fn framed(
    id: &'static str,
    refreshing: bool,
    stale: Option<String>,
    list: &Sections,
    refresh: impl Fn(&mut App) + 'static,
    body: AnyElement,
    cx: &App,
) -> gpui::Div {
    col()
        .size_full()
        .children(stale.map(|text| stale_line(text, cx).flex_none()))
        .child(div().flex_1().min_h_0().child(pull::refreshable(
            id,
            refreshing,
            list.at_top(),
            move |_, cx| refresh(cx),
            body,
        )))
}

/// The editor of a record that needs nothing but a form. 0 starts from `start`.
pub fn record_editor<T>(
    arr: &Arr,
    id: i64,
    title: &'static str,
    start: impl FnOnce(&mut App) -> Entity<Remote<Value>>,
    specs: impl Fn(&Value, &App) -> Vec<Spec> + 'static,
    question: &'static str,
    cx: &mut App,
) -> Record
where
    T: Resource + Send + 'static,
{
    let remote = match id {
        0 => start(cx),
        id => json_of(arr.one::<T>(id), cx),
    };
    let (saved, deleted) = (arr.clone(), arr.clone());
    let record = Record::new(
        match id {
            0 => format!("New {title}"),
            _ => format!("Edit {title}"),
        },
        remote,
        specs,
        move |value, _| {
            let item: T = typed(value)?;
            Some(plain(match id {
                0 => saved.add(&item, false),
                _ => saved.save(&item, false),
            }))
        },
    );
    match id {
        0 => record.is_new(),
        _ => record.delete(question, move |value| {
            Some(plain(deleted.delete(&typed::<T>(value)?)))
        }),
    }
}

/// A start that is known without asking the server.
pub fn known(value: Value, cx: &mut App) -> Entity<Remote<Value>> {
    Remote::ready(value, cx)
}

// ---------------------------------------------------------------------------------------------

pub struct RootFolders {
    arr: Arr,
    all: Entity<Remote<Vec<RootFolder>>>,
    list: Sections,
    _watch: Subscription,
}

impl RootFolders {
    pub fn new(arr: Arr, cx: &mut Context<Self>) -> Self {
        let all = Remote::map(arr.list::<RootFolder>(), |list| list.items, cx);
        let watch = cx.observe(&all, |this: &mut Self, all, cx| {
            let count = all.read(cx).value().map_or(0, |all| all.len());
            this.list.set(vec![Section::new("", count)]);
            cx.notify();
        });
        Self {
            arr,
            all,
            list: Sections::default(),
            _watch: watch,
        }
    }

    fn add(&mut self, cx: &mut Context<Self>) {
        if self.arr.app == AppType::Lidarr {
            return open(&self.arr, Page::RootFolder(0), cx);
        }
        let arr = self.arr.clone();
        browse(
            &self.arr,
            String::new(),
            false,
            move |path, cx| {
                let folder = RootFolder {
                    path,
                    ..RootFolder::default()
                };
                Action::new(arr.add(&folder, false)).done("Added").run(cx);
            },
            cx,
        );
    }
}

fn folder_sheet(arr: &Arr, folder: RootFolder, cx: &mut App) {
    let arr = arr.clone();
    shell::sheet(
        move |_, cx| {
            let (deleted, edited) = ((arr.clone(), folder.clone()), (arr.clone(), folder.id));
            let unmapped = folder.unmapped_folders.clone();
            col()
                .child(sheet_title(folder.path.clone(), cx))
                .children(fact("Free", format::bytes(folder.free_space), cx))
                .children(
                    (folder.total_space > 0)
                        .then(|| fact("Total", format::bytes(folder.total_space), cx))
                        .flatten(),
                )
                .when(!unmapped.is_empty(), |this| {
                    this.child(crate::kit::group_header(
                        "Folders of nothing in the library",
                        cx,
                    ))
                })
                .children(
                    unmapped
                        .into_iter()
                        .take(200)
                        .enumerate()
                        .map(|(index, entry)| {
                            let arr = arr.clone();
                            Row::new(("unmapped", index), entry.name.clone())
                                .icon(Icon::Folder, cx)
                                .on_click(move |_, _, cx| {
                                    shell::close(cx);
                                    // The name of the folder is the best guess at what is in it.
                                    crate::arr::open_page(
                                        &arr,
                                        crate::arr::Page::Add {
                                            query: entry.name.clone(),
                                        },
                                        cx,
                                    );
                                })
                        }),
                )
                .child(
                    line()
                        .px(px(12.))
                        .pt(px(8.))
                        .justify_end()
                        .child(Button::text("delete", "Delete").danger(true).on_click(
                            move |_, _, cx| {
                                let (arr, folder) = deleted.clone();
                                shell::confirm(
                                    "Delete this root folder?",
                                    "Only the entry goes. Its files stay.",
                                    "Delete",
                                    move |_, cx| {
                                        shell::close(cx);
                                        Action::new(arr.delete(&folder)).done("Deleted").run(cx);
                                    },
                                    cx,
                                );
                            },
                        ))
                        .when(arr.app == AppType::Lidarr, |this| {
                            this.child(Button::text("edit", "Edit").on_click(move |_, _, cx| {
                                shell::close(cx);
                                open(&edited.0, Page::RootFolder(edited.1), cx);
                            }))
                        }),
                )
                .into_any_element()
        },
        cx,
    );
}

impl shell::Page for RootFolders {}

impl Render for RootFolders {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let remote = self.all.clone();
        let (list, arr) = (&self.list, self.arr.clone());
        let body = load::view(
            &remote,
            window,
            cx,
            |cx| skeleton_rows(None, cx).into_any_element(),
            |all, _, cx| {
                if all.is_empty() {
                    return empty(Icon::FolderOpen, "No root folders", cx).into_any_element();
                }
                SectionList::new(list, move |_, row, _, cx| {
                    let Some(folder) = all.get(row) else {
                        return div().into_any_element();
                    };
                    use crate::theme::ActiveTheme as _;
                    let (arr, tapped) = (arr.clone(), folder.clone());
                    let used = match folder.total_space {
                        0 => None,
                        total => Some((total - folder.free_space) as f32 / total as f32),
                    };
                    Row::new(("folder", folder.id as usize), folder.path.clone())
                        .icon(Icon::Folder, cx)
                        .line(format::joined([
                            folder.name.clone(),
                            format!("{} free", format::bytes(folder.free_space)),
                            match folder.unmapped_folders.len() {
                                0 => String::new(),
                                count => format!("{count} unknown folders"),
                            },
                        ]))
                        .when(!folder.accessible, |row| {
                            row.colored_line("Not reachable", cx.scheme().error)
                        })
                        .when_some(used, |row, used| {
                            row.below(div().pt(px(6.)).child(linear_progress(Some(used), cx)))
                        })
                        .on_click(move |_, _, cx| folder_sheet(&arr, tapped.clone(), cx))
                        .into_any_element()
                })
                .into_any_element()
            },
        );
        let refreshing = remote.read(cx).refreshing();
        let stale = remote.read(cx).stale();
        Scaffold::new("Root folders")
            .action(
                IconButton::new("add", Icon::Add, "Add a root folder")
                    .on_click(cx.listener(|this, _, _, cx| this.add(cx))),
            )
            .body(framed(
                "folders",
                refreshing,
                stale,
                &self.list,
                move |cx| load::refresh(&remote, cx),
                body,
                cx,
            ))
    }
}

pub fn root_folder(arr: Arr, id: i64, cx: &mut Context<RecordPage>) -> RecordPage {
    let refs = cx.new(|cx| Refs::new(&arr, cx));
    let lines = refs.clone();
    let record = record_editor::<RootFolder>(
        &arr,
        id,
        "root folder",
        |cx| {
            known(
                json!({ "name": "", "path": "", "defaultMonitorOption": "all",
                    "defaultNewItemMonitorOption": "all", "defaultTags": [] }),
                cx,
            )
        },
        move |_, cx| {
            let refs = lines.read(cx);
            vec![
                Spec::new("/name", "Name", Kind::Text(Keyboard::Text)),
                Spec::folder("/path", "Path"),
                Spec::choice(
                    "/defaultQualityProfileId",
                    "Quality profile",
                    refs.profile_choices(cx),
                ),
                Spec::choice(
                    "/defaultMetadataProfileId",
                    "Metadata profile",
                    refs.metadata_choices(cx),
                ),
                Spec::choice("/defaultMonitorOption", "Monitor", monitor(AppType::Lidarr)),
                Spec::choice(
                    "/defaultNewItemMonitorOption",
                    "New albums",
                    names(api::MonitorNew::ALL),
                ),
                Spec::tags("/defaultTags"),
            ]
        },
        "Delete this root folder?",
        cx,
    )
    .watch(&refs);
    RecordPage::new(arr, record, cx)
}

pub fn mappings(
    arr: Arr,
    cx: &mut Context<Records<RemotePathMapping>>,
) -> Records<RemotePathMapping> {
    Records::new(
        arr,
        "Remote path mappings",
        "No path mappings",
        Icon::Folder,
        |mapping| format::joined([mapping.host.clone(), format!("to {}", mapping.local_path)]),
        |arr, id, cx| open(arr, Page::Mapping(id), cx),
        cx,
    )
}

pub fn mapping(arr: Arr, id: i64, cx: &mut Context<RecordPage>) -> RecordPage {
    let record = record_editor::<RemotePathMapping>(
        &arr,
        id,
        "path mapping",
        |cx| known(json!({ "host": "", "remotePath": "", "localPath": "" }), cx),
        |_, _| {
            vec![
                Spec::text("/host", "Host of the download client"),
                Spec::text("/remotePath", "Path there"),
                Spec::folder("/localPath", "Path here"),
            ]
        },
        "Delete this mapping?",
        cx,
    );
    RecordPage::new(arr, record, cx)
}

// ---------------------------------------------------------------------------------------------

pub struct Exclusions {
    arr: Arr,
    items: Entity<Paged<ImportListExclusion>>,
    /// Lidarr answers all of them at once.
    whole: Option<Entity<Remote<Vec<ImportListExclusion>>>>,
    rows: Rc<Vec<ImportListExclusion>>,
    list: Sections,
    _watch: Subscription,
}

impl Exclusions {
    pub fn new(arr: Arr, cx: &mut Context<Self>) -> Self {
        let asked = arr.clone();
        let items = cx.new(|cx| {
            Paged::new(
                move |page| asked.exclusions(&Paging::first(50).page(page)),
                cx,
            )
        });
        let whole = (arr.app == AppType::Lidarr)
            .then(|| Remote::map(arr.list::<ImportListExclusion>(), |list| list.items, cx));
        let watch = match &whole {
            Some(whole) => cx.observe(whole, |this: &mut Self, whole, cx| {
                let rows = whole.read(cx).value().map(|all| (**all).clone());
                this.show(rows.unwrap_or_default(), cx);
            }),
            None => cx.observe(&items, |this: &mut Self, items, cx| {
                let rows = items.read(cx).rows(|item| item.id, cx);
                this.show(rows, cx);
            }),
        };
        let list = Sections::default();
        let more = items.downgrade();
        list.on_scroll_near_end(move |_, cx| {
            more.update(cx, |items, cx| items.more(cx)).ok();
        });
        Self {
            arr,
            items,
            whole,
            rows: Rc::default(),
            list,
            _watch: watch,
        }
    }

    fn show(&mut self, rows: Vec<ImportListExclusion>, cx: &mut Context<Self>) {
        self.list.set(vec![Section::new("", rows.len())]);
        self.rows = Rc::new(rows);
        cx.notify();
    }

    fn add(&mut self, cx: &mut Context<Self>) {
        let app = self.arr.app;
        let specs = match app {
            AppType::Radarr => vec![
                Spec::text("/movieTitle", "Title"),
                Spec::number("/movieYear", "Year"),
                Spec::number("/tmdbId", "TMDB number"),
            ],
            AppType::Lidarr => vec![
                Spec::text("/artistName", "Artist or album"),
                Spec::text("/foreignId", "MusicBrainz id"),
            ],
            _ => vec![
                Spec::text("/title", "Title"),
                Spec::number("/tvdbId", "TVDB number"),
            ],
        };
        let arr = self.arr.clone();
        let form = cx.new(|cx| Form::new(&arr, &json!({}), specs, cx));
        form_sheet(
            "New exclusion",
            "Add",
            form,
            "exclusion",
            move |form, cx| {
                if let Some(item) = form.read(cx).record::<ImportListExclusion>() {
                    send_form(
                        form,
                        arr.add(&item, false),
                        "exclusion",
                        "Added",
                        |_, _| {},
                        cx,
                    );
                }
            },
            cx,
        );
    }
}

impl shell::Page for Exclusions {}

impl Render for Exclusions {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (rows, list, arr) = (self.rows.clone(), &self.list, self.arr.clone());
        let loading = |cx: &App| skeleton_rows(None, cx).into_any_element();
        let content = |cx: &mut App| {
            if rows.is_empty() {
                return empty(Icon::Block, "No exclusions", cx).into_any_element();
            }
            SectionList::new(list, move |_, row, _, _| {
                let Some(item) = rows.get(row) else {
                    return div().into_any_element();
                };
                let (arr, deleted) = (arr.clone(), item.clone());
                let number = match (item.tmdb_id, item.tvdb_id) {
                    (0, 0) => item.foreign_id.clone(),
                    (0, tvdb) => format!("TVDB {tvdb}"),
                    (tmdb, _) => format!("TMDB {tmdb}"),
                };
                let year = if item.movie_year > 0 {
                    item.movie_year.to_string()
                } else {
                    String::new()
                };
                Row::new(("exclusion", item.id as usize), item.label().to_owned())
                    .line(format::joined([year, number]))
                    .trailing(IconButton::new("remove", Icon::Delete, "Remove").on_click(
                        move |_, _, cx| {
                            Action::new(arr.delete(&deleted)).done("Removed").run(cx);
                        },
                    ))
                    .into_any_element()
            })
            .into_any_element()
        };
        let (body, refreshing, stale) = match &self.whole {
            Some(whole) => (
                load::view(whole, window, cx, loading, |_, _, cx| content(cx)),
                whole.read(cx).refreshing(),
                whole.read(cx).stale(),
            ),
            None => {
                let first = self.items.read(cx).first();
                (
                    load::view(&first, window, cx, loading, |_, _, cx| content(cx)),
                    first.read(cx).refreshing(),
                    first.read(cx).stale(),
                )
            }
        };
        let (items, whole) = (self.items.clone(), self.whole.clone());
        Scaffold::new("Exclusions")
            .action(
                IconButton::new("add", Icon::Add, "Add an exclusion")
                    .on_click(cx.listener(|this, _, _, cx| this.add(cx))),
            )
            .body(framed(
                "exclusions",
                refreshing,
                stale,
                &self.list,
                move |cx| match &whole {
                    Some(whole) => load::refresh(whole, cx),
                    None => items.update(cx, |items, cx| items.refresh(cx)),
                },
                body,
                cx,
            ))
    }
}

// ---------------------------------------------------------------------------------------------

pub struct Tags {
    arr: Arr,
    all: Entity<Remote<Vec<TagDetails>>>,
    list: Sections,
    _watch: Subscription,
}

/// How often a tag is used, by what uses it.
fn uses(tag: &TagDetails) -> Vec<(&'static str, usize)> {
    [
        ("Movies", tag.movie_ids.len()),
        ("Series", tag.series_ids.len()),
        ("Artists", tag.artist_ids.len()),
        ("Indexers", tag.indexer_ids.len()),
        ("Download clients", tag.download_client_ids.len()),
        ("Import lists", tag.import_list_ids.len()),
        ("Connections", tag.notification_ids.len()),
        ("Delay profiles", tag.delay_profile_ids.len()),
        (
            "Release profiles",
            tag.release_profile_ids.len() + tag.restriction_ids.len(),
        ),
        ("Auto tagging", tag.auto_tag_ids.len()),
    ]
    .into_iter()
    .filter(|(_, count)| *count > 0)
    .collect()
}

impl Tags {
    pub fn new(arr: Arr, cx: &mut Context<Self>) -> Self {
        let all = Remote::map(
            arr.tag_details(),
            |list| {
                let mut all = list.items;
                all.sort_by_key(|tag| format::folded(&tag.label));
                all
            },
            cx,
        );
        let watch = cx.observe(&all, |this: &mut Self, all, cx| {
            let count = all.read(cx).value().map_or(0, |all| all.len());
            this.list.set(vec![Section::new("", count)]);
            cx.notify();
        });
        Self {
            arr,
            all,
            list: Sections::default(),
            _watch: watch,
        }
    }

    fn name(arr: &Arr, tag: Option<Tag>, cx: &mut App) {
        let field = cx.new(|cx| {
            TextField::new("Name", cx)
                .value(
                    tag.as_ref()
                        .map(|tag| tag.label.clone())
                        .unwrap_or_default(),
                )
                .keyboard(Keyboard::Plain)
                .autofocus()
        });
        let arr = arr.clone();
        shell::dialog(
            move |_, cx| {
                let (typed, arr, tag) = (field.clone(), arr.clone(), tag.clone());
                shell::dialog_frame(
                    if tag.is_some() {
                        "Rename tag"
                    } else {
                        "New tag"
                    },
                    field.clone(),
                    [
                        Button::text("cancel", "Cancel").on_click(|_, _, cx| shell::close(cx)),
                        Button::text("save", "Save").on_click(move |_, _, cx| {
                            let label = typed.read(cx).trimmed().to_lowercase();
                            if label.is_empty() {
                                return typed
                                    .update(cx, |field, cx| field.set_error(Some("Needed"), cx));
                            }
                            shell::close(cx);
                            let write = match tag.clone() {
                                Some(tag) => arr.save(&Tag { label, ..tag }, false),
                                None => arr.add(
                                    &Tag {
                                        label,
                                        ..Tag::default()
                                    },
                                    false,
                                ),
                            };
                            Action::new(write).done("Saved").run(cx);
                        }),
                    ],
                    cx,
                )
            },
            cx,
        );
    }

    fn sheet(arr: &Arr, tag: TagDetails, cx: &mut App) {
        let arr = arr.clone();
        shell::sheet(
            move |_, cx| {
                let plain = Tag {
                    id: tag.id,
                    label: tag.label.clone(),
                    ..Tag::default()
                };
                let used = uses(&tag);
                let (renamed, deleted) = ((arr.clone(), plain.clone()), (arr.clone(), plain));
                let free = used.is_empty();
                col()
                    .child(sheet_title(tag.label.clone(), cx))
                    .children(
                        used.into_iter()
                            .filter_map(|(name, count)| fact(name, count.to_string(), cx)),
                    )
                    .children(free.then(|| fact("Used", "By nothing", cx)).flatten())
                    .child(
                        line()
                            .px(px(12.))
                            .pt(px(8.))
                            .justify_end()
                            .child(
                                // The servers refuse to delete a tag that something uses.
                                Button::text("delete", "Delete")
                                    .danger(true)
                                    .disabled(!free)
                                    .on_click(move |_, _, cx| {
                                        shell::close(cx);
                                        Action::new(deleted.0.delete(&deleted.1))
                                            .done("Deleted")
                                            .run(cx);
                                    }),
                            )
                            .child(Button::text("rename", "Rename").on_click(move |_, _, cx| {
                                shell::close(cx);
                                Self::name(&renamed.0, Some(renamed.1.clone()), cx);
                            })),
                    )
                    .into_any_element()
            },
            cx,
        );
    }
}

impl shell::Page for Tags {}

impl Render for Tags {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let remote = self.all.clone();
        let (list, arr) = (&self.list, self.arr.clone());
        let body = load::view(
            &remote,
            window,
            cx,
            |cx| skeleton_rows(None, cx).into_any_element(),
            |all, _, cx| {
                if all.is_empty() {
                    return empty(Icon::Bookmark, "No tags", cx).into_any_element();
                }
                SectionList::new(list, move |_, row, _, _| {
                    let Some(tag) = all.get(row) else {
                        return div().into_any_element();
                    };
                    let (arr, tapped) = (arr.clone(), tag.clone());
                    let used: usize = uses(tag).iter().map(|(_, count)| count).sum();
                    Row::new(("tag", tag.id as usize), tag.label.clone())
                        .line(match used {
                            0 => "Not used".to_owned(),
                            count => format::count(count, "use", "uses"),
                        })
                        .on_click(move |_, _, cx| Self::sheet(&arr, tapped.clone(), cx))
                        .into_any_element()
                })
                .into_any_element()
            },
        );
        let refreshing = remote.read(cx).refreshing();
        let stale = remote.read(cx).stale();
        let arr = self.arr.clone();
        Scaffold::new("Tags")
            .action(
                IconButton::new("add", Icon::Add, "New tag")
                    .on_click(move |_, _, cx| Self::name(&arr, None, cx)),
            )
            .body(framed(
                "tags",
                refreshing,
                stale,
                &self.list,
                move |cx| load::refresh(&remote, cx),
                body,
                cx,
            ))
    }
}

/// The languages the server knows, which only an update of it changes.
pub struct Languages {
    all: Entity<Remote<Vec<Language>>>,
    list: Sections,
    _watch: Subscription,
}

impl Languages {
    pub fn new(arr: Arr, cx: &mut Context<Self>) -> Self {
        let all = Remote::map(
            arr.languages(),
            |list| {
                let mut all: Vec<_> = list
                    .items
                    .into_iter()
                    .filter(|language| language.id > 0)
                    .collect();
                all.sort_by_key(|language| format::folded(&language.name));
                all
            },
            cx,
        );
        let watch = cx.observe(&all, |this: &mut Self, all, cx| {
            let count = all.read(cx).value().map_or(0, |all| all.len());
            this.list.set(vec![Section::new("", count)]);
            cx.notify();
        });
        Self {
            all,
            list: Sections::default(),
            _watch: watch,
        }
    }
}

impl shell::Page for Languages {}

impl Render for Languages {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (remote, list) = (self.all.clone(), &self.list);
        let body = load::view(
            &remote,
            window,
            cx,
            |cx| skeleton_rows(None, cx).into_any_element(),
            |all, _, _| {
                SectionList::new(list, move |_, row, _, _| match all.get(row) {
                    Some(language) => {
                        Row::new(("language", row), SharedString::from(language.name.clone()))
                            .into_any_element()
                    }
                    None => div().into_any_element(),
                })
                .into_any_element()
            },
        );
        Scaffold::new("Languages").body(body)
    }
}
