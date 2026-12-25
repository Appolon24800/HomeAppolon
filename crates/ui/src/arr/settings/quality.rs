//! What counts as good: profiles, sizes, custom formats, delays and required words.

use std::collections::HashMap;
use std::rc::Rc;

use api::{
    AppProfile, Arr, AutoTagging, CustomFormat, DelayProfile, MetadataProfile, QualityDefinition,
    QualityProfile, ReleaseProfile, Specification,
};
use gpui::prelude::*;
use gpui::{AnyElement, App, Context, Entity, Subscription, Window, div, px};
use model::AppType;
use serde_json::{Value, json};

use super::lists::{Records, framed, known, record_editor};
use super::{Page, open};
use crate::action::{self, Action};
use crate::form::{Choice, Form, Kind, Spec, schema, sheet_title, words};
use crate::format;
use crate::kit::{
    Button, Checkbox, Icon, IconButton, Keyboard, Row, Scaffold, Section, SectionList, Sections,
    Slider, Type as _, col, empty, group_header, line, skeleton_rows,
};
use crate::load::{self, Remote};
use crate::record::{Record, RecordPage, typed};
use crate::shell::{self, MenuItem};
use crate::theme::ActiveTheme as _;

// Quality profiles ----------------------------------------------------------------------------

pub fn profiles(arr: Arr, cx: &mut Context<Records<QualityProfile>>) -> Records<QualityProfile> {
    Records::new(
        arr,
        "Quality profiles",
        "No quality profiles",
        Icon::Tune,
        |profile| {
            let allowed: Vec<_> = profile
                .items
                .iter()
                .rev()
                .filter(|item| item.allowed)
                .map(item_name)
                .collect();
            allowed.join(", ")
        },
        |arr, id, cx| open(arr, Page::QualityProfile(id), cx),
        cx,
    )
}

fn item_name(item: &api::QualityItem) -> String {
    match (&item.quality, item.name.is_empty()) {
        (Some(quality), _) => quality.name.clone(),
        (None, false) => item.name.clone(),
        (None, true) => {
            let names: Vec<_> = item
                .items
                .iter()
                .filter_map(|item| item.quality.as_ref())
                .map(|quality| quality.name.clone())
                .collect();
            names.join(", ")
        }
    }
}

/// What the cutoff names: a quality by its own id, a group by the group's.
fn item_id(item: &Value) -> i64 {
    match item["quality"]["id"].as_i64() {
        Some(id) => id,
        None => item["id"].as_i64().unwrap_or(0),
    }
}

fn name_of(item: &Value) -> String {
    typed::<api::QualityItem>(item)
        .map(|item| item_name(&item))
        .unwrap_or_default()
}

/// The next free id for a group. The servers number groups from 1000.
fn next_group(items: &[Value]) -> i64 {
    items
        .iter()
        .filter(|item| item["quality"].is_null())
        .filter_map(|item| item["id"].as_i64())
        .max()
        .unwrap_or(999)
        .max(999)
        + 1
}

/// Joins an item with the one below it in the list, which is worse and so before it.
fn join(items: &mut Vec<Value>, place: usize) {
    if place == 0 || place >= items.len() {
        return;
    }
    let id = next_group(items);
    let upper = items.remove(place);
    let lower = items.remove(place - 1);
    let parts = |item: &Value| match item["quality"].is_null() {
        true => item["items"].as_array().cloned().unwrap_or_default(),
        false => vec![item.clone()],
    };
    let allowed = upper["allowed"] == true || lower["allowed"] == true;
    let mut all = parts(&lower);
    all.extend(parts(&upper));
    for part in &mut all {
        part["allowed"] = allowed.into();
    }
    // A group keeps its name and id when another quality joins it.
    let (id, name) = [&upper, &lower]
        .into_iter()
        .find(|item| item["quality"].is_null())
        .map(|group| {
            (
                group["id"].clone(),
                group["name"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .unwrap_or_else(|| (id.into(), name_of(&upper)));
    items.insert(
        place - 1,
        json!({ "id": id, "name": name, "items": all, "allowed": allowed }),
    );
}

/// Takes a group apart.
fn split(items: &mut Vec<Value>, place: usize) {
    let Some(group) = items
        .get(place)
        .filter(|item| item["quality"].is_null())
        .cloned()
    else {
        return;
    };
    items.remove(place);
    let parts = group["items"].as_array().cloned().unwrap_or_default();
    for (index, part) in parts.into_iter().enumerate() {
        items.insert(place + index, part);
    }
}

/// The qualities of a profile, best first, with what is allowed.
fn quality_items(form: &Entity<Form>, cx: &App) -> AnyElement {
    let items: Vec<Value> = form
        .read(cx)
        .at("/items")
        .as_array()
        .cloned()
        .unwrap_or_default();
    let count = items.len();
    let change = |edit: Rc<dyn Fn(&mut Vec<Value>)>| {
        let form = form.clone();
        move |cx: &mut App| {
            form.update(cx, |form, cx| {
                let mut items = form.at("/items").as_array().cloned().unwrap_or_default();
                edit(&mut items);
                // The cutoff has to name something that is still there and allowed.
                let cutoff = form.at("/cutoff").as_i64().unwrap_or(0);
                let allowed: Vec<i64> = items
                    .iter()
                    .filter(|item| item["allowed"] == true)
                    .map(item_id)
                    .collect();
                form.set("/items", items, cx);
                if !allowed.contains(&cutoff)
                    && let Some(best) = allowed.last()
                {
                    form.set("/cutoff", *best, cx);
                }
            });
        }
    };
    let rows = items.iter().enumerate().rev().map(|(place, item)| {
        let on = item["allowed"] == true;
        let name = name_of(item);
        let group = item["quality"].is_null();
        let parts: Vec<_> = item["items"]
            .as_array()
            .into_iter()
            .flatten()
            .rev()
            .map(name_of)
            .collect();
        let toggle = change(Rc::new(move |items| {
            if let Some(item) = items.get_mut(place) {
                item["allowed"] = (!on).into();
                for part in item["items"].as_array_mut().into_iter().flatten() {
                    part["allowed"] = (!on).into();
                }
            }
        }));
        let trade = |other: Option<usize>| {
            change(Rc::new(move |items: &mut Vec<Value>| {
                if let Some(other) = other.filter(|other| (*other).max(place) < items.len()) {
                    items.swap(place, other);
                }
            }))
        };
        let (up, down) = (trade(Some(place + 1)), trade(place.checked_sub(1)));
        let merge = change(Rc::new(move |items| join(items, place)));
        let apart = change(Rc::new(move |items| split(items, place)));
        let (up, down, merge, apart) = (Rc::new(up), Rc::new(down), Rc::new(merge), Rc::new(apart));
        Row::new(("quality", place), name.clone())
            .line(if group {
                parts.join(", ")
            } else {
                String::new()
            })
            .leading(div().m(px(-12.)).child(Checkbox::new("check", on, name)))
            .trailing(IconButton::new("more", Icon::MoreVert, "Move").on_click(
                move |event, _, cx| {
                    let run =
                        |run: Rc<dyn Fn(&mut App)>| move |_: &mut Window, cx: &mut App| run(cx);
                    let mut menu = vec![
                        MenuItem::new("Move up", run(up.clone()))
                            .icon(Icon::ArrowUpward)
                            .disabled(place + 1 >= count),
                        MenuItem::new("Move down", run(down.clone()))
                            .icon(Icon::ArrowDownward)
                            .disabled(place == 0),
                        MenuItem::new("Group with the next one", run(merge.clone()))
                            .icon(Icon::Link)
                            .disabled(place == 0),
                    ];
                    if group {
                        menu.push(
                            MenuItem::new("Take the group apart", run(apart.clone()))
                                .icon(Icon::ContentCut),
                        );
                    }
                    shell::menu(event.position(), menu, cx);
                },
            ))
            .on_click(move |_, _, cx| toggle(cx))
    });
    col()
        .child(group_header("Qualities", cx))
        .children(rows)
        .into_any_element()
}

pub fn profile(arr: Arr, id: i64, cx: &mut Context<RecordPage>) -> RecordPage {
    let languages = Remote::map(arr.languages(), |list| list.items, cx);
    let known_languages = languages.clone();
    let schema = arr.clone();
    let record = record_editor::<QualityProfile>(
        &arr,
        id,
        "quality profile",
        move |cx| {
            Remote::map(
                schema.quality_profile_schema(),
                |mut profile| {
                    profile.id = 0;
                    if profile.name.is_empty() {
                        profile.name = "New profile".to_owned();
                    }
                    serde_json::to_value(profile).unwrap_or_default()
                },
                cx,
            )
        },
        move |value, cx| {
            let items = value["items"].as_array().cloned().unwrap_or_default();
            let cutoffs: Vec<_> = items
                .iter()
                .rev()
                .filter(|item| item["allowed"] == true)
                .map(|item| Choice::new(item_id(item), name_of(item)))
                .collect();
            let mut specs = vec![
                Spec::new("/name", "Name", Kind::Text(Keyboard::Text)),
                Spec::toggle("/upgradeAllowed", "Upgrade when something better comes"),
                Spec::choice("/cutoff", "Upgrade until", cutoffs).when("/upgradeAllowed", true),
            ];
            if !value["language"].is_null() {
                let all = known_languages
                    .read(cx)
                    .value()
                    .cloned()
                    .unwrap_or_default();
                specs.push(Spec::choice(
                    "/language",
                    "Language",
                    all.iter()
                        .filter_map(|language| {
                            let value = serde_json::to_value(language).ok()?;
                            Some(Choice::new(value, language.name.clone()))
                        })
                        .collect(),
                ));
            }
            let formats = value["formatItems"].as_array().cloned().unwrap_or_default();
            if !formats.is_empty() {
                specs.extend([
                    Spec::header("Custom formats"),
                    Spec::number("/minFormatScore", "Minimum score"),
                    Spec::number("/cutoffFormatScore", "Upgrade until score")
                        .when("/upgradeAllowed", true),
                    Spec::number("/minUpgradeFormatScore", "Minimum gain for an upgrade")
                        .when("/upgradeAllowed", true),
                ]);
                let mut order: Vec<(usize, i64, String)> = formats
                    .iter()
                    .enumerate()
                    .map(|(index, item)| {
                        (
                            index,
                            item["score"].as_i64().unwrap_or(0),
                            item["name"].as_str().unwrap_or_default().to_owned(),
                        )
                    })
                    .collect();
                order.sort_by_key(|(_, _, name)| format::folded(name));
                specs.extend(order.into_iter().map(|(index, _, name)| {
                    Spec::number(format!("/formatItems/{index}/score"), name)
                }));
            }
            specs
        },
        "Delete this quality profile?",
        cx,
    )
    .watch(&languages)
    .extra(|form, _, cx| quality_items(form, cx));
    RecordPage::new(arr, record, cx)
}

// Sync profiles of Prowlarr --------------------------------------------------------------------

pub fn sync_profiles(arr: Arr, cx: &mut Context<Records<AppProfile>>) -> Records<AppProfile> {
    Records::new(
        arr,
        "Sync profiles",
        "No sync profiles",
        Icon::Tune,
        |profile| {
            let uses = [
                (profile.enable_rss, "RSS"),
                (profile.enable_automatic_search, "Automatic search"),
                (profile.enable_interactive_search, "Interactive search"),
            ];
            let uses: Vec<_> = uses
                .iter()
                .filter(|(on, _)| *on)
                .map(|(_, name)| *name)
                .collect();
            uses.join(", ")
        },
        |arr, id, cx| open(arr, Page::SyncProfile(id), cx),
        cx,
    )
}

pub fn sync_profile(arr: Arr, id: i64, cx: &mut Context<RecordPage>) -> RecordPage {
    let record = record_editor::<AppProfile>(
        &arr,
        id,
        "sync profile",
        |cx| {
            known(
                json!({
                    "name": "", "enableRss": true, "enableAutomaticSearch": true,
                    "enableInteractiveSearch": true, "minimumSeeders": 1
                }),
                cx,
            )
        },
        |_, _| {
            vec![
                Spec::new("/name", "Name", Kind::Text(Keyboard::Text)),
                Spec::toggle("/enableRss", "RSS"),
                Spec::toggle("/enableAutomaticSearch", "Automatic search"),
                Spec::toggle("/enableInteractiveSearch", "Interactive search"),
                Spec::number("/minimumSeeders", "Minimum seeders"),
            ]
        },
        "Delete this sync profile?",
        cx,
    );
    RecordPage::new(arr, record, cx)
}

// Metadata profiles of Lidarr -----------------------------------------------------------------

pub fn metadata_profiles(
    arr: Arr,
    cx: &mut Context<Records<MetadataProfile>>,
) -> Records<MetadataProfile> {
    Records::new(
        arr,
        "Metadata profiles",
        "No metadata profiles",
        Icon::Album,
        |profile| {
            let kinds: Vec<_> = profile
                .primary_album_types
                .iter()
                .filter(|item| item.allowed)
                .filter_map(|item| item.album_type.as_ref())
                .map(|kind| kind.name.clone())
                .collect();
            kinds.join(", ")
        },
        |arr, id, cx| open(arr, Page::MetadataProfile(id), cx),
        cx,
    )
}

pub fn metadata_profile(arr: Arr, id: i64, cx: &mut Context<RecordPage>) -> RecordPage {
    let schema = arr.clone();
    let record = record_editor::<MetadataProfile>(
        &arr,
        id,
        "metadata profile",
        move |cx| {
            Remote::map(
                schema.metadata_profile_schema(),
                |mut profile| {
                    profile.id = 0;
                    serde_json::to_value(profile).unwrap_or_default()
                },
                cx,
            )
        },
        |value, _| {
            let mut specs = vec![Spec::new("/name", "Name", Kind::Text(Keyboard::Text))];
            for (list, title, inner) in [
                ("primaryAlbumTypes", "Kinds of albums", "albumType"),
                ("secondaryAlbumTypes", "More kinds", "albumType"),
                ("releaseStatuses", "Releases", "releaseStatus"),
            ] {
                let items = value[list].as_array().cloned().unwrap_or_default();
                specs.push(Spec::header(title));
                specs.extend(items.iter().enumerate().map(|(index, item)| {
                    let name = item[inner]["name"].as_str().unwrap_or_default().to_owned();
                    Spec::toggle(format!("/{list}/{index}/allowed"), name)
                }));
            }
            specs
        },
        "Delete this metadata profile?",
        cx,
    );
    RecordPage::new(arr, record, cx)
}

// Custom formats and auto tagging ---------------------------------------------------------------

pub fn formats(arr: Arr, cx: &mut Context<Records<CustomFormat>>) -> Records<CustomFormat> {
    Records::new(
        arr,
        "Custom formats",
        "No custom formats",
        Icon::Category,
        |custom| format::count(custom.specifications.len(), "condition", "conditions"),
        |arr, id, cx| open(arr, Page::CustomFormat(id), cx),
        cx,
    )
}

pub fn auto_tags(arr: Arr, cx: &mut Context<Records<AutoTagging>>) -> Records<AutoTagging> {
    Records::new(
        arr,
        "Auto tagging",
        "No rules",
        Icon::AutoAwesome,
        |rule| format::count(rule.specifications.len(), "condition", "conditions"),
        |arr, id, cx| open(arr, Page::AutoTag(id), cx),
        cx,
    )
}

/// The conditions of a format or rule, below its form.
fn conditions(
    arr: &Arr,
    kinds: &Entity<Remote<Vec<Specification>>>,
    form: &Entity<Form>,
    cx: &App,
) -> AnyElement {
    let all: Vec<Specification> = typed(form.read(cx).at("/specifications")).unwrap_or_default();
    let (adds, kinds) = (form.clone(), kinds.clone());
    let arr = arr.clone();
    let rows = all.into_iter().enumerate().map({
        let (arr, form) = (arr.clone(), form.clone());
        move |(index, condition)| {
            let mut marks = vec![match condition.implementation_name.is_empty() {
                true => words(&condition.implementation),
                false => condition.implementation_name.clone(),
            }];
            if condition.required {
                marks.push("Required".to_owned());
            }
            if condition.negate {
                marks.push("Must not match".to_owned());
            }
            let (arr, form, removed) = (arr.clone(), form.clone(), form.clone());
            let tapped = condition.clone();
            Row::new(("condition", index), condition.name.clone())
                .line(format::joined(marks))
                .trailing(IconButton::new("remove", Icon::Close, "Remove").on_click(
                    move |_, _, cx| {
                        removed.update(cx, |form, cx| {
                            let mut all = list_at(form, "/specifications");
                            if index < all.len() {
                                all.remove(index);
                                form.set("/specifications", all, cx);
                            }
                        });
                    },
                ))
                .on_click(move |_, _, cx| {
                    condition_sheet(&arr, &form, tapped.clone(), Some(index), cx);
                })
        }
    });
    let rows: Vec<_> = rows.collect();
    let none = rows.is_empty();
    col()
        .child(group_header("Conditions", cx))
        .children(rows)
        .when(none, |this| {
            this.child(
                div()
                    .px(px(16.))
                    .py(px(8.))
                    .body_medium()
                    .text_color(cx.scheme().on_surface_variant)
                    .child("Without a condition it matches nothing"),
            )
        })
        .child(
            line().px(px(4.)).child(
                Button::text("add-condition", "Add a condition")
                    .icon(Icon::Add)
                    .on_click(move |_, _, cx| choose_condition(&arr, &kinds, &adds, cx)),
            ),
        )
        .into_any_element()
}

fn list_at(form: &Form, at: &str) -> Vec<Value> {
    form.at(at).as_array().cloned().unwrap_or_default()
}

fn choose_condition(
    arr: &Arr,
    kinds: &Entity<Remote<Vec<Specification>>>,
    form: &Entity<Form>,
    cx: &mut App,
) {
    let (arr, kinds, form) = (arr.clone(), kinds.clone(), form.clone());
    shell::sheet(
        move |window, cx| {
            let (arr, form) = (arr.clone(), form.clone());
            let rows = load::view(
                &kinds,
                window,
                cx,
                |cx| {
                    div()
                        .h(px(320.))
                        .child(skeleton_rows(None, cx))
                        .into_any_element()
                },
                move |kinds, _, _| {
                    col()
                        .children(kinds.iter().enumerate().map(|(index, kind)| {
                            let (arr, form, mut new) = (arr.clone(), form.clone(), kind.clone());
                            new.id = 0;
                            new.name.clone_from(&kind.implementation_name);
                            new.presets.clear();
                            Row::new(("kind", index), kind.implementation_name.clone()).on_click(
                                move |_, _, cx| {
                                    shell::close(cx);
                                    condition_sheet(&arr, &form, new.clone(), None, cx);
                                },
                            )
                        }))
                        .into_any_element()
                },
            );
            col()
                .child(sheet_title("Add a condition", cx))
                .child(rows)
                .into_any_element()
        },
        cx,
    );
}

/// Edits one condition. `place` is where it is, or nothing for a new one.
fn condition_sheet(
    arr: &Arr,
    owner: &Entity<Form>,
    condition: Specification,
    place: Option<usize>,
    cx: &mut App,
) {
    let mut specs = vec![Spec::new("/name", "Name", Kind::Text(Keyboard::Text))];
    specs.extend(schema(&condition.fields, ""));
    specs.push(Spec::toggle("/negate", "Must not match"));
    specs.push(Spec::toggle("/required", "Required"));
    let title = condition.implementation_name.clone();
    let form = cx.new(|cx| Form::new(arr, &condition, specs, cx));
    let owner = owner.clone();
    crate::arr::edit::form_sheet(
        title,
        "Done",
        form,
        "condition",
        move |form, cx| {
            let value = form.read(cx).value().clone();
            if value["name"]
                .as_str()
                .is_none_or(|name| name.trim().is_empty())
            {
                return form.update(cx, |form, cx| {
                    form.set_error(Some("It needs a name"), cx);
                });
            }
            owner.update(cx, |owner, cx| {
                let mut all = list_at(owner, "/specifications");
                match place.and_then(|place| all.get_mut(place)) {
                    Some(held) => *held = value,
                    None => all.push(value),
                }
                owner.set("/specifications", all, cx);
            });
            shell::close(cx);
        },
        cx,
    );
}

/// Reads a format as other people share it, where the fields are an object and not a list.
fn shared_format(text: &str, kinds: &[Specification]) -> Option<Value> {
    let mut value: Value = serde_json::from_str(text).ok()?;
    let object = value.as_object_mut()?;
    if !object.get("name").is_some_and(Value::is_string) {
        return None;
    }
    object.insert("id".into(), 0.into());
    object.retain(|key, _| !key.starts_with("trash_"));
    for condition in object.get_mut("specifications")?.as_array_mut()? {
        let kind = kinds
            .iter()
            .find(|kind| condition["implementation"] == kind.implementation.as_str())?;
        if let Some(given) = condition["fields"].as_object().cloned() {
            let mut fields = serde_json::to_value(&kind.fields).ok()?;
            for field in fields.as_array_mut()? {
                let name = field["name"].as_str().unwrap_or_default().to_owned();
                if let Some(value) = given.get(&name) {
                    field["value"] = value.clone();
                }
            }
            condition["fields"] = fields;
        }
        condition["implementationName"] = kind.implementation_name.clone().into();
    }
    Some(value)
}

#[allow(clippy::too_many_arguments)]
fn conditional<T>(
    arr: Arr,
    id: i64,
    title: &'static str,
    question: &'static str,
    kinds: Entity<Remote<Vec<Specification>>>,
    specs: impl Fn(&Value, &App) -> Vec<Spec> + 'static,
    share: bool,
    cx: &mut Context<RecordPage>,
) -> RecordPage
where
    T: api::Resource + Send + 'static,
{
    let (shown, watched) = (arr.clone(), kinds.clone());
    let record: Record = record_editor::<T>(
        &arr,
        id,
        title,
        |cx| known(json!({ "name": "", "specifications": [] }), cx),
        specs,
        question,
        cx,
    )
    .watch(&watched)
    .extra(move |form, _, cx| {
        let below = conditions(&shown, &kinds, form, cx);
        let (form, kinds) = (form.clone(), kinds.clone());
        col()
            .child(below)
            .when(share, |this| {
                this.child(
                    line().px(px(4.)).child(
                        Button::text("paste", "Paste a shared format")
                            .icon(Icon::ContentPaste)
                            .on_click(move |_, _, cx| {
                                let text = cx
                                    .read_from_clipboard()
                                    .and_then(|item| item.text())
                                    .unwrap_or_default();
                                let kinds = kinds.read(cx).value().cloned().unwrap_or_default();
                                match shared_format(&text, &kinds) {
                                    Some(value) => form.update(cx, |form, cx| {
                                        for name in ["name", "specifications"] {
                                            form.set(&format!("/{name}"), value[name].clone(), cx);
                                        }
                                    }),
                                    None => {
                                        shell::toast("The clipboard holds no custom format", cx)
                                    }
                                }
                            }),
                    ),
                )
            })
            .into_any_element()
    });
    RecordPage::new(arr, record, cx)
}

pub fn format(arr: Arr, id: i64, cx: &mut Context<RecordPage>) -> RecordPage {
    let kinds = Remote::map(arr.custom_format_schema(), |list| list.items, cx);
    conditional::<CustomFormat>(
        arr,
        id,
        "custom format",
        "Delete this custom format?",
        kinds,
        |_, _| {
            vec![
                Spec::new("/name", "Name", Kind::Text(Keyboard::Text)),
                Spec::toggle(
                    "/includeCustomFormatWhenRenaming",
                    "Put its name in file names",
                ),
            ]
        },
        id == 0,
        cx,
    )
}

pub fn auto_tag(arr: Arr, id: i64, cx: &mut Context<RecordPage>) -> RecordPage {
    let kinds = Remote::map(arr.auto_tagging_schema(), |list| list.items, cx);
    conditional::<AutoTagging>(
        arr,
        id,
        "rule",
        "Delete this rule?",
        kinds,
        |_, _| {
            vec![
                Spec::new("/name", "Name", Kind::Text(Keyboard::Text)),
                Spec::tags("/tags"),
                Spec::toggle(
                    "/removeTagsAutomatically",
                    "Remove the tags when it no longer matches",
                ),
            ]
        },
        false,
        cx,
    )
}

// Delay profiles --------------------------------------------------------------------------------

pub struct DelayProfiles {
    arr: Arr,
    all: Entity<Remote<Vec<DelayProfile>>>,
    tags: Entity<Remote<HashMap<i64, String>>>,
    list: Sections,
    _watch: Vec<Subscription>,
}

fn delay(on: bool, minutes: i64, name: &str) -> String {
    match (on, minutes) {
        (false, _) => format!("No {name}"),
        (true, 0) => format!("{name} at once"),
        (true, minutes) => format!("{name} after {}", format::duration(minutes * 60)),
    }
}

impl DelayProfiles {
    pub fn new(arr: Arr, cx: &mut Context<Self>) -> Self {
        let all = Remote::map(
            arr.list::<DelayProfile>(),
            |list| {
                let mut all = list.items;
                all.sort_by_key(|profile| profile.order);
                all
            },
            cx,
        );
        let tags = Remote::map(
            arr.list::<api::Tag>(),
            |list| {
                list.items
                    .into_iter()
                    .map(|tag| (tag.id, tag.label))
                    .collect()
            },
            cx,
        );
        let watch = vec![
            cx.observe(&all, |this: &mut Self, all, cx| {
                let count = all.read(cx).value().map_or(0, |all| all.len());
                this.list.set(vec![Section::new("", count)]);
                cx.notify();
            }),
            cx.observe(&tags, |_, _, cx| cx.notify()),
        ];
        Self {
            arr,
            all,
            tags,
            list: Sections::default(),
            _watch: watch,
        }
    }

    /// Puts a profile one place up or down.
    fn shift(arr: &Arr, all: &[DelayProfile], place: usize, up: bool, cx: &mut App) {
        let after = match up {
            // Behind the one two places above, or first.
            true => place.checked_sub(2).and_then(|place| all.get(place)),
            false => all.get(place + 1),
        };
        if let Some(profile) = all.get(place) {
            let after = after.map(|profile| profile.id);
            Action::new(arr.reorder_delay_profile(profile.id, after)).run(cx);
        }
    }
}

impl shell::Page for DelayProfiles {}

impl Render for DelayProfiles {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let remote = self.all.clone();
        let (list, arr) = (&self.list, self.arr.clone());
        let tags = self.tags.read(cx).value().cloned().unwrap_or_default();
        let body = load::view(
            &remote,
            window,
            cx,
            |cx| skeleton_rows(None, cx).into_any_element(),
            |all, _, cx| {
                if all.is_empty() {
                    return empty(Icon::Schedule, "No delay profiles", cx).into_any_element();
                }
                SectionList::new(list, move |_, row, _, _| {
                    let Some(profile) = all.get(row) else {
                        return div().into_any_element();
                    };
                    let names: Vec<_> = profile
                        .tags
                        .iter()
                        .filter_map(|id| tags.get(id).cloned())
                        .collect();
                    // The one without tags takes what no other does, and stays last.
                    let rest = profile.tags.is_empty();
                    let (arr, moved, id) = (arr.clone(), arr.clone(), profile.id);
                    let (all, count) = (all.clone(), all.len());
                    let last_movable = all.get(row + 1).is_none_or(|next| next.tags.is_empty());
                    let line_of = Row::new(
                        ("delay", id as usize),
                        match rest {
                            true => "Everything else".to_owned(),
                            false => names.join(", "),
                        },
                    )
                    .line(format::joined([
                        delay(profile.enable_usenet, profile.usenet_delay, "Usenet"),
                        delay(profile.enable_torrent, profile.torrent_delay, "Torrent"),
                    ]))
                    .on_click(move |_, _, cx| open(&arr, Page::DelayProfile(id), cx));
                    match rest || count < 3 {
                        true => line_of,
                        false => line_of.trailing(
                            IconButton::new("move", Icon::MoreVert, "Move").on_click(
                                move |event, _, cx| {
                                    let shift = |up: bool| {
                                        let (arr, all) = (moved.clone(), all.clone());
                                        move |_: &mut Window, cx: &mut App| {
                                            Self::shift(&arr, &all, row, up, cx);
                                        }
                                    };
                                    shell::menu(
                                        event.position(),
                                        vec![
                                            MenuItem::new("Move up", shift(true))
                                                .icon(Icon::ArrowUpward)
                                                .disabled(row == 0),
                                            MenuItem::new("Move down", shift(false))
                                                .icon(Icon::ArrowDownward)
                                                .disabled(last_movable),
                                        ],
                                        cx,
                                    );
                                },
                            ),
                        ),
                    }
                    .into_any_element()
                })
                .into_any_element()
            },
        );
        let refreshing = remote.read(cx).refreshing();
        let stale = remote.read(cx).stale();
        let arr = self.arr.clone();
        Scaffold::new("Delay profiles")
            .action(
                IconButton::new("add", Icon::Add, "New delay profile")
                    .on_click(move |_, _, cx| open(&arr, Page::DelayProfile(0), cx)),
            )
            .body(framed(
                "delays",
                refreshing,
                stale,
                &self.list,
                move |cx| load::refresh(&remote, cx),
                body,
                cx,
            ))
    }
}

pub fn delay_profile(arr: Arr, id: i64, cx: &mut Context<RecordPage>) -> RecordPage {
    let record = record_editor::<DelayProfile>(
        &arr,
        id,
        "delay profile",
        |cx| {
            known(
                json!({ "enableUsenet": true, "enableTorrent": true, "preferredProtocol": "usenet",
                    "usenetDelay": 0, "torrentDelay": 0, "bypassIfHighestQuality": false,
                    "bypassIfAboveCustomFormatScore": false, "minimumCustomFormatScore": 0,
                    "tags": [] }),
                cx,
            )
        },
        move |_, _| {
            let mut specs = vec![
                Spec::toggle("/enableUsenet", "Usenet"),
                Spec::number("/usenetDelay", "Usenet delay")
                    .unit("minutes")
                    .when("/enableUsenet", true),
                Spec::toggle("/enableTorrent", "Torrent"),
                Spec::number("/torrentDelay", "Torrent delay")
                    .unit("minutes")
                    .when("/enableTorrent", true),
                Spec::choice(
                    "/preferredProtocol",
                    "Prefer",
                    vec![
                        Choice::new("usenet", "Usenet"),
                        Choice::new("torrent", "Torrent"),
                    ],
                ),
                Spec::toggle(
                    "/bypassIfHighestQuality",
                    "No delay for the highest quality",
                ),
                Spec::toggle(
                    "/bypassIfAboveCustomFormatScore",
                    "No delay above a custom format score",
                ),
                Spec::number("/minimumCustomFormatScore", "Score")
                    .when("/bypassIfAboveCustomFormatScore", true),
            ];
            // The first profile is for everything without a tag of another, and has none.
            if id != 1 {
                specs.push(Spec::tags("/tags"));
            }
            specs
        },
        "Delete this delay profile?",
        cx,
    );
    RecordPage::new(arr, record, cx)
}

// Release profiles ------------------------------------------------------------------------------

/// Words as a list, however this version of the server writes them.
fn terms(value: &Value) -> Vec<String> {
    match value {
        Value::Array(items) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        Value::String(text) => text
            .split(',')
            .map(|word| word.trim().to_owned())
            .filter(|word| !word.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

pub fn release_profiles(
    arr: Arr,
    cx: &mut Context<Records<ReleaseProfile>>,
) -> Records<ReleaseProfile> {
    Records::new(
        arr,
        "Release profiles",
        "No release profiles",
        Icon::FilterList,
        |profile| {
            let with = |label: &str, value: &Value| match terms(value) {
                words if words.is_empty() => String::new(),
                words => format!("{label} {}", words.join(", ")),
            };
            format::joined([
                if profile.enabled { "" } else { "Off" }.to_owned(),
                with("Needs", &profile.required),
                with("Without", &profile.ignored),
            ])
        },
        |arr, id, cx| open(arr, Page::ReleaseProfile(id), cx),
        cx,
    )
}

pub fn release_profile(arr: Arr, id: i64, cx: &mut Context<RecordPage>) -> RecordPage {
    let indexers = Remote::map(arr.list::<api::Indexer>(), |list| list.items, cx);
    let shown = indexers.clone();
    let app = arr.app;
    let record = record_editor::<ReleaseProfile>(
        &arr,
        id,
        "release profile",
        |cx| {
            known(
                json!({ "name": "", "enabled": true, "required": [], "ignored": [],
                    "indexerId": 0, "tags": [] }),
                cx,
            )
        },
        move |value, cx| {
            let words = |at: &'static str, label: &'static str, value: &Value| {
                let kind = match value {
                    Value::String(_) => Kind::Text(Keyboard::Plain),
                    _ => Kind::Words,
                };
                Spec::new(at, label, kind).help("With commas between them. /x/ is an expression.")
            };
            let mut choices = vec![Choice::new(0, "Any")];
            let all = shown.read(cx).value().cloned().unwrap_or_default();
            choices.extend(
                all.iter()
                    .map(|indexer| Choice::new(indexer.id, indexer.name.clone())),
            );
            let mut specs = vec![
                Spec::new("/name", "Name", Kind::Text(Keyboard::Text)),
                Spec::toggle("/enabled", "Enabled"),
                words("/required", "Must contain one of", &value["required"]),
                words("/ignored", "Must not contain", &value["ignored"]),
                Spec::choice("/indexerId", "Indexer", choices),
                Spec::tags("/tags"),
            ];
            if app == AppType::Sonarr && !value["excludedTags"].is_null() {
                specs.push(Spec::new("/excludedTags", "Not for tags", Kind::Tags));
            }
            specs
        },
        "Delete this release profile?",
        cx,
    )
    .watch(&indexers);
    RecordPage::new(arr, record, cx)
}

// Sizes -----------------------------------------------------------------------------------------

/// How large files of each quality may be.
pub struct Sizes {
    arr: Arr,
    remote: Entity<Remote<Vec<QualityDefinition>>>,
    limits: Option<Entity<Remote<api::QualityDefinitionLimits>>>,
    seen: usize,
    items: Vec<QualityDefinition>,
    changed: bool,
    list: Sections,
    _watch: Vec<Subscription>,
}

impl Sizes {
    pub fn new(arr: Arr, cx: &mut Context<Self>) -> Self {
        let remote = Remote::map(
            arr.quality_definitions(),
            |list| {
                let mut all = list.items;
                all.sort_by_key(|item| std::cmp::Reverse(item.weight));
                all
            },
            cx,
        );
        let limits = (arr.app != AppType::Lidarr).then(|| Remote::new(arr.quality_limits(), cx));
        let mut watch = vec![cx.observe(&remote, |this: &mut Self, remote, cx| {
            let remote = remote.read(cx);
            if remote.version() != this.seen
                && !this.changed
                && let Some(all) = remote.value()
            {
                this.seen = remote.version();
                this.items = (**all).clone();
                this.list.set(vec![Section::new("", this.items.len())]);
            }
            cx.notify();
        })];
        watch.extend(
            limits
                .iter()
                .map(|limits| cx.observe(limits, |_, _, cx| cx.notify())),
        );
        Self {
            arr,
            remote,
            limits,
            seen: 0,
            items: Vec::new(),
            changed: false,
            list: Sections::default(),
            _watch: watch,
        }
    }

    /// The largest size there is. A slider at this end means no limit.
    fn most(&self, cx: &App) -> f64 {
        let limit = self
            .limits
            .as_ref()
            .and_then(|limits| limits.read(cx).value().map(|limits| limits.max))
            .filter(|most| *most > 0);
        match (limit, self.arr.app) {
            (Some(most), _) => most as f64,
            (None, AppType::Lidarr) => 1500.,
            (None, AppType::Sonarr) => 1000.,
            _ => 2000.,
        }
    }

    fn unit(&self) -> &'static str {
        match self.arr.app {
            AppType::Lidarr => "kbps",
            _ => "MB/min",
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let page = cx.weak_entity();
        Action::new(self.arr.save_quality_definitions(&self.items))
            .key("sizes")
            .done("Saved")
            .then(move |_, cx| {
                page.update(cx, |page, cx| {
                    page.changed = false;
                    cx.notify();
                })
                .ok();
            })
            .run(cx);
    }

    /// Keeps the three values in their order while one of them moves.
    fn slide(&mut self, place: usize, which: usize, to: f64, cx: &mut Context<Self>) {
        let most = self.most(cx);
        let Some(item) = self.items.get_mut(place) else {
            return;
        };
        let open = |value: Option<f64>| value.unwrap_or(most);
        let (mut min, mut preferred, mut max) = (
            item.min_size.unwrap_or(0.),
            open(item.preferred_size),
            open(item.max_size),
        );
        match which {
            0 => {
                min = to;
                preferred = preferred.max(min);
                max = max.max(min);
            }
            1 => {
                preferred = to;
                min = min.min(preferred);
                max = max.max(preferred);
            }
            _ => {
                max = to;
                preferred = preferred.min(max);
                min = min.min(max);
            }
        }
        let limit = |value: f64| (value < most).then_some(value);
        item.min_size = Some(min);
        item.preferred_size = limit(preferred);
        item.max_size = limit(max);
        self.changed = true;
        cx.notify();
    }

    fn sheet(&mut self, place: usize, cx: &mut Context<Self>) {
        let page = cx.entity();
        shell::sheet(
            move |_, cx| {
                let this = page.read(cx);
                let Some(item) = this.items.get(place).cloned() else {
                    return div().into_any_element();
                };
                let (most, unit) = (this.most(cx), this.unit());
                let scheme = cx.scheme();
                // Small sizes matter most, so the slider gives them more room.
                let to_share = move |value: f64| (value / most).clamp(0., 1.).sqrt() as f32;
                let from_share =
                    move |share: f32| (f64::from(share) * f64::from(share) * most).round();
                let values = [
                    ("Minimum", item.min_size.or(Some(0.))),
                    ("Preferred", item.preferred_size),
                    ("Maximum", item.max_size),
                ];
                col()
                    .child(sheet_title(item.title.clone(), cx))
                    .children(
                        values
                            .into_iter()
                            .enumerate()
                            .map(|(which, (label, value))| {
                                let page = page.clone();
                                col()
                                    .px(px(16.))
                                    .child(
                                        line()
                                            .justify_between()
                                            .body_medium()
                                            .child(div().text_color(scheme.on_surface).child(label))
                                            .child(
                                                div().text_color(scheme.on_surface_variant).child(
                                                    match value {
                                                        Some(value) => format!("{value:.0} {unit}"),
                                                        None => "No limit".to_owned(),
                                                    },
                                                ),
                                            ),
                                    )
                                    .child(Slider::new(
                                        label,
                                        to_share(value.unwrap_or(most)),
                                        label,
                                        move |share: &f32, _, cx| {
                                            page.update(cx, |page, cx| {
                                                page.slide(place, which, from_share(*share), cx);
                                            });
                                        },
                                    ))
                            }),
                    )
                    .into_any_element()
            },
            cx,
        );
    }
}

impl shell::Page for Sizes {
    fn back(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.changed {
            return false;
        }
        let page = cx.weak_entity();
        crate::record::ask_discard(
            move |cx| {
                page.update(cx, |page, _| page.changed = false).ok();
            },
            cx,
        );
        true
    }

    fn holds_back(&self, _: &App) -> bool {
        self.changed
    }
}

impl Render for Sizes {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let unit = self.unit();
        let (items, list, page) = (self.items.clone(), &self.list, cx.entity());
        let sizes = move |item: &QualityDefinition| {
            let least = item.min_size.unwrap_or_default();
            let range = match (item.max_size, least > 0.) {
                (Some(most), true) => format!("{least:.0} to {most:.0} {unit}"),
                (Some(most), false) => format!("Up to {most:.0} {unit}"),
                (None, true) => format!("From {least:.0} {unit}"),
                (None, false) => "Any size".to_owned(),
            };
            let best = item.preferred_size.map(|best| format!("best {best:.0}"));
            format::joined([range, best.unwrap_or_default()])
        };
        let body = load::view(
            &self.remote.clone(),
            window,
            cx,
            |cx| skeleton_rows(None, cx).into_any_element(),
            |_, _, _| {
                SectionList::new(list, move |_, row, _, _| {
                    let Some(item) = items.get(row) else {
                        return div().into_any_element();
                    };
                    let page = page.clone();
                    Row::new(("size", row), item.title.clone())
                        .line(sizes(item))
                        .on_click(move |_, _, cx| page.update(cx, |page, cx| page.sheet(row, cx)))
                        .into_any_element()
                })
                .into_any_element()
            },
        );
        Scaffold::new("Quality sizes")
            .action(
                Button::text("save", "Save")
                    .busy(action::running("sizes", cx))
                    .disabled(!self.changed)
                    .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
            )
            .body(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quality(id: i64, name: &str, allowed: bool) -> Value {
        json!({ "quality": { "id": id, "name": name }, "items": [], "allowed": allowed })
    }

    #[test]
    fn qualities_join_into_a_group_and_come_apart() {
        let mut items = vec![
            quality(1, "A", false),
            quality(2, "B", true),
            quality(3, "C", true),
        ];
        join(&mut items, 2);
        assert_eq!(items.len(), 2);
        assert_eq!(items[1]["id"], 1000);
        assert_eq!(items[1]["items"][0]["quality"]["id"], 2);
        assert_eq!(item_id(&items[1]), 1000);
        // The group takes one more and keeps its id.
        join(&mut items, 1);
        assert_eq!((items.len(), &items[0]["id"]), (1, &json!(1000)));
        assert_eq!(items[0]["items"].as_array().map(Vec::len), Some(3));
        split(&mut items, 0);
        let ids: Vec<_> = items.iter().map(item_id).collect();
        assert_eq!(ids, [1, 2, 3]);
    }

    #[test]
    fn a_shared_format_gets_the_fields_of_this_server() {
        let kinds: Vec<Specification> = vec![
            typed(&json!({ "implementation": "ReleaseTitleSpecification", "implementationName": "Release Title",
                "fields": [{ "order": 0, "name": "value", "label": "Regular expression", "type": "textbox" }] }))
            .unwrap_or_default(),
        ];
        let text = r#"{"trash_id":"x","name":"x265","specifications":[{"name":"x265",
            "implementation":"ReleaseTitleSpecification","negate":false,"required":true,
            "fields":{"value":"[xh]265"}}]}"#;
        let value = shared_format(text, &kinds).unwrap_or_default();
        assert_eq!(value["specifications"][0]["fields"][0]["value"], "[xh]265");
        assert!(value.get("trash_id").is_none());
        assert_eq!(shared_format("hello", &kinds), None);
        assert_eq!(shared_format("{\"a\":1}", &kinds), None);
    }

    #[test]
    fn terms_in_both_writings() {
        assert_eq!(terms(&json!(["a", "b"])), ["a", "b"]);
        assert_eq!(terms(&json!("a, b,")), ["a", "b"]);
        assert!(terms(&Value::Null).is_empty());
    }
}
