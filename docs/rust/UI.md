# The interface

Crate `ui`. It draws with GPUI and reads and writes through `model::Client`. This page says how to
add a page. Read `crates/ui/src/screens/pending.rs` for a small one.

## Host

| Call | When |
| --- | --- |
| `ui::init(services, cx)` | Once, before a window exists |
| `ui::open(options, cx)` | Once a surface exists |
| `ui::open_link(link, cx)` | For each link, after `open` ended |
| `ui::back(cx) -> bool` | Back. False: nothing left to close |
| `ui::back_gesture(gesture, cx)` | The gesture under a finger |
| `ui::set_visible(visible, cx)` | `onStart`, `onStop`. The app counts as hidden until the first call. It calls the engine's `set_visible` and `watch`, and saves the open pages |
| `ui::system_changed(cx)` | Wallpaper colors, font scale, cutout or night mode changed |

`ui` needs no asset source. It draws with the font family `Roboto`. `Platform::cutouts` is empty
while the status bar shows.

## A page

A page is a view that implements `shell::Page`. It lives as long as it is in the stack, so its
fields are its state. Every page has a route. Prowlarr's and Bazarr's are the enums
`prowlarr::Page` and `bazarr::Page`; `build` turns one into a view, `entries` lists what the
server's first page offers, `settings` is what the gear opens.

```rust
pub struct Indexers {
    indexers: Entity<Remote<Vec<Indexer>>>,
    list: Sections,
    _watch: Subscription,
}

impl Indexers {
    pub fn new(server: ServerId, cx: &mut Context<Self>) -> Self {
        let indexers = Remote::new(api::prowlarr::indexers(&server), cx);
        let watch = cx.observe(&indexers, |this: &mut Self, indexers, cx| {
            let count = indexers.read(cx).value().map_or(0, |all| all.len());
            this.list.set(vec![Section::new("", count)]);
            cx.notify();
        });
        Self { indexers, list: Sections::default(), _watch: watch }
    }
}

impl shell::Page for Indexers {}

impl Render for Indexers {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (remote, list) = (self.indexers.clone(), &self.list);
        let body = load::view(
            &remote, window, cx,
            |cx| skeleton_rows(None, cx).into_any_element(),
            |all, _, _| SectionList::new(list, move |_, row, _, cx| { /* a Row */ }).into_any_element(),
        );
        let refreshing = remote.read(cx).refreshing();
        Scaffold::new("Indexers").body(pull::refreshable(
            "indexers", refreshing, self.list.at_top(),
            move |_, cx| load::refresh(&remote, cx),
            body,
        ))
    }
}
```

`shell::open(route, cx)` opens a page, `shell::pop(cx)` leaves it. A page with something to close
inside it, such as a selection, implements `back` and `holds_back`.

## Load

`Remote::new(get, cx)` shows the stored answer, asks the server, keeps old content when that fails
and loads again when the engine says the answer changed. `Remote::map(get, f, cx)` runs `f` off
GPUI's thread: sort, filter and format there. An answer for a page that closed, or for a server
that was edited meanwhile, is dropped.

A page must not read or update its own entity while it renders: GPUI panics. `load::view` is for
content that leaves the page alone. When the content needs the page, call
`load::shown(&remote, cx, loading)` in `render`, which gives the value or the element to show
instead, and use `self`. The closures of `SectionList` and `uniform_list` run later and may use the
entity.

`load::view` draws the four states. `stale()` is the text of the line above old content; put it in
a section of its own with `stale_line`. `load::offload` runs other work off this thread.

## Write

```rust
Action::new(api::prowlarr::delete_indexer(&server, id))
    .done("Deleted")
    .then(|_, cx| shell::pop(cx))
    .run(cx);
```

It shows the result, puts the change in the queue while offline and ignores a second tap.
`action::running(key, cx)` tells a button to show a spinner. Ask first with
`shell::confirm(title, text, "Delete", |_, cx| ..., cx)`. `action::run` does the same for any other
future of the engine.

## Forms

`form::Form` edits a JSON record. A list of `Spec` says what it shows: a JSON pointer, a label and a
`Kind`. `form::schema(fields, base)` makes that list from a provider's schema.

`record::RecordPage` is a whole page around a form: load, save, test, delete, show the server's
validation errors at their fields, and ask before unsaved changes are thrown away.
`Record::new(title, remote, specs, save)` builds it. See `arr/settings/config.rs` for the shortest
examples.

`providers.rs` covers everything Servarr describes with a schema. A kind of provider implements
`Shown`; indexers, download clients, import lists, connections, metadata, applications and indexer
proxies do. `Providers<T>` is the list, `Choose<T>` offers the implementations with their presets,
and `editor::<T>(arr, open, cx)` is the editor. `Open` says which one and belongs in the route.
After saving, `shell::finish` leaves the editor and the page of implementations below it, which
`Route::is_choice` has to know. Prowlarr sends each of its indexer definitions as an implementation
with a name of its own, so `preset` holds that name.

`arr::Page::Settings` and `arr::Page::Setting(..)` work for Prowlarr's servers too: applications,
sync profiles, indexer proxies, download clients, connections, general, tags, status, tasks, logs,
backups and updates. The gear opens them.

## Motion

While pages change, a back gesture is held or a sheet opens, the shell caches the pages and only
moves their picture (`turn.rs`). A page is then drawn again when its view is notified or when
`turn::changes` moves on. `Remote`, `Paged`, the pictures, the servers and the running writes move
it on by themselves. An entity of your own that a page reads without observing it needs
`turn::announce(cx)` where it is made. Time motion with `Window::frame_time`, not with `elapsed`.

## Components

All in `kit`. They take their colors from `cx.scheme()` and their sizes from Material 3.

`Scaffold`, `form` (scrolls, keeps the field with the keyboard in view), `Row`, `Button`,
`IconButton`, `Chip`, `Switch`, `Checkbox`, `Radio`, `Slider`, `tabs`, `TextField` (an entity that
emits `FieldEvent`), `Poster`, `Logo`, `SectionList` with `Sections`, `pull::refreshable`,
`skeleton_rows`, `empty`, `failed`, `group_header`, `linear_progress`, `spinner`, `Icon`.

Over a page: `shell::sheet`, `shell::dialog` with `dialog_frame`, `shell::confirm`, `shell::menu`,
`shell::toast`. The closure of a sheet or dialog draws every frame, so it reads the page's fields
through its entity.

Text sizes come from the trait `Type`, such as `.title_medium()`, never from `px`, or Android's
font scale does nothing. A round control keeps its size and uses `px` for its letter.

`Icon` is made from `crates/ui/assets/icons`. To add one, put the SVG of Google's Material icons
(24 by 24, one color) there and add its line to `kit/icon.rs`.

A long press comes as an event of its own on a phone, so `on_aux_click` alone never sees one. Use
`Row::on_hold`, or `kit::held` around another element.

For a screen reader, text that is only drawn does not exist. Give a card a label, and show a longer
text with `kit::said(id, text)`. The shell hides the pages behind a dialog with `kit::quiet`.

Rules: every tappable thing is at least 48 dp and has a label. Little text. No explanations.

## Look and test

```sh
HOMELAB_ROUTE='{"Server":{"server":"radarr"}}' HOMELAB_THEME=light scripts/preview.sh out.png
```

`crates/homelab/src/main.rs` lists the variables: theme, colors, state (`slow`, `offline`,
`failing`, `empty`, `large`, `new`, `none`), font scale, camera cutout. `HOMELAB_FONT` loads a
Roboto file on a desktop that has none. The answers come from `crates/ui/src/demo`; add yours to
`demo/media.rs`, `demo/settings.rs`, `demo/prowlarr.rs` or `demo/bazarr.rs`.

`crates/ui/src/tests` runs the app on the same demo engine. `demo.hold()` and `demo.release(path)`
decide when an answer arrives, for races.
