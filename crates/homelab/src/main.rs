//! The desktop preview: the phone interface in a window of a phone's size, on a demo engine.
//!
//! Everything is set by variables, so one command draws any page in any state:
//!
//! - `HOMELAB_PREVIEW_SIZE=412x915`
//! - `HOMELAB_ROUTE`: a route as JSON, such as `"Servers"`, or a list of them to stack
//! - `HOMELAB_THEME`: `dark` or `light`
//! - `HOMELAB_COLORS`: `homer` or `system`
//! - `HOMELAB_STATE`: any of `slow`, `offline`, `failing`, `empty`, `large`, `new`, `none`, with
//!   commas. `new` stores nothing, `none` has no servers and no account.
//! - `HOMELAB_FONT_SCALE=2`
//! - `HOMELAB_CUTOUT=1`: the bars and the camera of a phone
//! - `HOMELAB_FONT`: a font file to load, since a desktop may lack Roboto

#[cfg(target_os = "android")]
fn main() {}

#[cfg(not(target_os = "android"))]
fn main() {
    use std::time::Duration;

    use gpui::{Bounds, Edges, WindowBounds, WindowInsets, WindowOptions, px, size};
    use model::{Error, ThemeSource};
    use ui::demo::{Demo, Options};

    let var = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    let number = |text: &str| text.trim().parse::<f32>().ok();
    let window = var("HOMELAB_PREVIEW_SIZE")
        .and_then(|text| {
            let (width, height) = text.split_once('x')?;
            Some(size(px(number(width)?), px(number(height)?)))
        })
        .unwrap_or(size(px(412.), px(915.)));
    let states = var("HOMELAB_STATE").unwrap_or_default();
    let state = |name: &str| states.split(',').any(|state| state.trim() == name);
    let cutout = var("HOMELAB_CUTOUT").is_some();
    let width = window.width.as_f32();
    let options = Options {
        delay: match state("slow") {
            true => Duration::from_secs(600),
            false => Duration::ZERO,
        },
        offline: state("offline"),
        nothing_stored: state("new"),
        failing: state("failing").then_some(Error::Unauthorized),
        empty: state("empty"),
        items: if state("large") { 5000 } else { 60 },
        no_servers: state("none"),
        signed_out: state("none"),
        theme: match var("HOMELAB_COLORS").as_deref() {
            Some("system") => ThemeSource::System,
            _ => ThemeSource::Homer,
        },
        font_scale: var("HOMELAB_FONT_SCALE")
            .as_deref()
            .and_then(number)
            .unwrap_or(1.),
        cutouts: match cutout {
            true => vec![[width / 2. - 16., 10., width / 2. + 16., 42.]],
            false => Vec::new(),
        },
        ..Options::default()
    };
    ui::theme::force_dark(var("HOMELAB_THEME").as_deref() != Some("light"));
    if cutout {
        ui::pretend_insets(WindowInsets {
            safe_area: Edges {
                top: px(42.),
                bottom: px(24.),
                ..Edges::default()
            },
            ..WindowInsets::default()
        });
    }
    let routes = var("HOMELAB_ROUTE").map(|text| {
        serde_json::from_str::<Vec<ui::route::Route>>(&text)
            .or_else(|_| serde_json::from_str(&text).map(|route| vec![route]))
            .unwrap_or_else(|error| panic!("HOMELAB_ROUTE: {error}"))
    });
    let files = options.files.clone();

    gpui_platform::application().run(move |cx| {
        if let Some(font) = var("HOMELAB_FONT").and_then(|path| std::fs::read(path).ok()) {
            cx.text_system().add_fonts(vec![font.into()]).ok();
        }
        ui::init(Demo::new(options).services(), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, window, cx))),
            ..Default::default()
        };
        let opened = ui::open(options, cx);
        ui::set_visible(true, cx);
        cx.on_app_quit(move |_| {
            let files = files.clone();
            async move {
                std::fs::remove_dir_all(files).ok();
            }
        })
        .detach();
        cx.spawn(async move |cx| {
            if let Err(error) = opened.await {
                eprintln!("cannot open the window: {error}");
                cx.update(|cx| cx.quit());
            }
            cx.update(|cx| {
                for route in routes.into_iter().flatten() {
                    ui::shell::open(route, cx);
                }
            });
        })
        .detach();
    });
}
