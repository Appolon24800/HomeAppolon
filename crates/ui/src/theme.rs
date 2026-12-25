//! Colors. The dashboard takes Homer's palette or the phone's, the native screens always take the
//! phone's, as in the Kotlin app.

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Bounds, Element, ElementId, Global, GlobalElementId, Hsla, InspectorElementId,
    LayoutId, Pixels, Rgba, Window, WindowAppearance, rgb, rgba,
};
use model::{Palette, ThemeSource};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;

/// Material 3's color roles.
#[derive(Clone, Debug, PartialEq)]
pub struct Scheme {
    pub dark: bool,
    pub primary: Hsla,
    pub on_primary: Hsla,
    pub primary_container: Hsla,
    pub on_primary_container: Hsla,
    pub secondary: Hsla,
    pub secondary_container: Hsla,
    pub on_secondary_container: Hsla,
    pub tertiary: Hsla,
    pub tertiary_container: Hsla,
    pub on_tertiary_container: Hsla,
    pub error: Hsla,
    pub on_error: Hsla,
    pub error_container: Hsla,
    pub on_error_container: Hsla,
    pub surface: Hsla,
    pub on_surface: Hsla,
    pub on_surface_variant: Hsla,
    pub container_low: Hsla,
    pub container: Hsla,
    pub container_high: Hsla,
    pub container_highest: Hsla,
    pub outline: Hsla,
    pub outline_variant: Hsla,
    pub inverse_surface: Hsla,
    pub inverse_on_surface: Hsla,
    pub inverse_primary: Hsla,
    /// The top bar of the dashboard, which Homer paints in its own color.
    pub bar: Hsla,
    pub on_bar: Hsla,
}

/// A green that stays green when the primary color is red.
pub fn healthy() -> Hsla {
    rgb(0x4caf50).into()
}

pub fn mix(from: Hsla, to: Hsla, share: f32) -> Hsla {
    let (from, to) = (Rgba::from(from), Rgba::from(to));
    let at = |a: f32, b: f32| a + (b - a) * share;
    Rgba {
        r: at(from.r, to.r),
        g: at(from.g, to.g),
        b: at(from.b, to.b),
        a: at(from.a, to.a),
    }
    .into()
}

pub(crate) fn luminance(color: Hsla) -> f32 {
    let color = Rgba::from(color);
    let linear = |c: f32| match c <= 0.04045 {
        true => c / 12.92,
        false => ((c + 0.055) / 1.055).powf(2.4),
    };
    0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
}

pub fn contrast(a: Hsla, b: Hsla) -> f32 {
    let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
    a.max(b) / a.min(b)
}

fn hex(value: u32) -> Hsla {
    rgb(value).into()
}

/// The text color that reads better on `color`.
fn on(color: Hsla) -> Hsla {
    let (dark, light) = (hex(0x171717), hex(0xf2f2f2));
    match contrast(color, dark) > contrast(color, light) {
        true => dark,
        false => light,
    }
}

/// `color`, moved toward the text until it can be read as text on `surface`.
fn readable(color: Hsla, surface: Hsla, text: Hsla) -> Hsla {
    (0..=10)
        .map(|step| mix(color, text, step as f32 / 10.))
        .find(|color| contrast(*color, surface) >= 4.5)
        .unwrap_or(text)
}

impl Scheme {
    /// The colors of the Kotlin app before Android 12.
    pub fn fallback(dark: bool) -> Self {
        let ramp = |surface: Hsla, share: f32| match dark {
            true => mix(surface, gpui::white(), share),
            false => mix(surface, hex(0x775651), share),
        };
        let surface = hex(if dark { 0x1a1918 } else { 0xfff8f7 });
        let base = Self::errors(dark);
        let mut scheme = match dark {
            true => Self {
                primary: hex(0xff5a50),
                on_primary: hex(0x2b0503),
                primary_container: hex(0x5d1510),
                on_primary_container: hex(0xffdad5),
                secondary: hex(0xe6bcb7),
                secondary_container: hex(0x5d3f3b),
                on_secondary_container: hex(0xffdad5),
                tertiary: hex(0xe0c38d),
                tertiary_container: hex(0x584419),
                on_tertiary_container: hex(0xfddfa6),
                on_surface: hex(0xeae0dd),
                on_surface_variant: hex(0xd8c2be),
                outline: hex(0xa08c89),
                outline_variant: hex(0x534341),
                inverse_primary: hex(0xb3261e),
                ..base
            },
            false => Self {
                primary: hex(0xb3261e),
                on_primary: hex(0xffffff),
                primary_container: hex(0xffdad5),
                on_primary_container: hex(0x410001),
                secondary: hex(0x775651),
                secondary_container: hex(0xffdad5),
                on_secondary_container: hex(0x2c1512),
                tertiary: hex(0x705c2e),
                tertiary_container: hex(0xfcdfa6),
                on_tertiary_container: hex(0x251a00),
                on_surface: hex(0x221a19),
                on_surface_variant: hex(0x534341),
                outline: hex(0x857371),
                outline_variant: hex(0xd8c2be),
                inverse_primary: hex(0xffb4aa),
                ..base
            },
        };
        scheme.surface = surface;
        scheme.container_low = ramp(surface, 0.03);
        scheme.container = ramp(surface, 0.05);
        scheme.container_high = ramp(surface, 0.08);
        scheme.container_highest = ramp(surface, 0.12);
        scheme.finish()
    }

    /// Material You, from the colors Android names. `None` before Android 12.
    pub fn system(colors: &HashMap<String, Hsla>, dark: bool) -> Option<Self> {
        let suffix = if dark { "dark" } else { "light" };
        let tone = |palette: &str, tone: u32| -> Option<Hsla> {
            // Android counts from white, and has only these steps.
            const STEPS: [u32; 13] = [0, 10, 20, 30, 40, 50, 60, 70, 80, 90, 95, 99, 100];
            let color = |tone: u32| {
                let step = match tone {
                    99 => 10,
                    95 => 50,
                    tone => 1000 - tone * 10,
                };
                colors.get(&format!("system_{palette}_{step}")).copied()
            };
            let below = STEPS.iter().copied().rfind(|step| *step <= tone)?;
            let above = STEPS.iter().copied().find(|step| *step >= tone)?;
            if below == above {
                return color(below);
            }
            let share = (tone - below) as f32 / (above - below) as f32;
            Some(mix(color(below)?, color(above)?, share))
        };
        let pick = |role: &str, palette: &str, on_dark: u32, on_light: u32| {
            colors
                .get(&format!("system_{role}_{suffix}"))
                .copied()
                .or_else(|| tone(palette, if dark { on_dark } else { on_light }))
        };
        let surface = pick("surface", "neutral1", 6, 98)?;
        Some(
            Self {
                primary: pick("primary", "accent1", 80, 40)?,
                on_primary: pick("on_primary", "accent1", 20, 100)?,
                primary_container: pick("primary_container", "accent1", 30, 90)?,
                on_primary_container: pick("on_primary_container", "accent1", 90, 10)?,
                secondary: pick("secondary", "accent2", 80, 40)?,
                secondary_container: pick("secondary_container", "accent2", 30, 90)?,
                on_secondary_container: pick("on_secondary_container", "accent2", 90, 10)?,
                tertiary: pick("tertiary", "accent3", 80, 40)?,
                tertiary_container: pick("tertiary_container", "accent3", 30, 90)?,
                on_tertiary_container: pick("on_tertiary_container", "accent3", 90, 10)?,
                surface,
                on_surface: pick("on_surface", "neutral1", 90, 10)?,
                on_surface_variant: pick("on_surface_variant", "neutral2", 80, 30)?,
                container_low: pick("surface_container_low", "neutral1", 10, 96)?,
                container: pick("surface_container", "neutral1", 12, 94)?,
                container_high: pick("surface_container_high", "neutral1", 17, 92)?,
                container_highest: pick("surface_container_highest", "neutral1", 22, 90)?,
                outline: pick("outline", "neutral2", 60, 50)?,
                outline_variant: pick("outline_variant", "neutral2", 30, 80)?,
                inverse_primary: tone("accent1", if dark { 40 } else { 80 })?,
                ..Self::errors(dark)
            }
            .finish(),
        )
    }

    /// Homer's palette on Material's roles, with the shades a short palette leaves out. `None`
    /// when the configuration sets no colors.
    pub fn homer(palette: &Palette, dark: bool) -> Option<Self> {
        let color = |name: &str| palette.get(name).map(|value| Hsla::from(rgba(*value)));
        if palette.is_empty() {
            return None;
        }
        let primary = color("highlight-primary").unwrap_or(hex(0xb3261e));
        let primary_container = color("highlight-secondary").unwrap_or(primary);
        let hover = color("highlight-hover").unwrap_or(primary);
        let link = color("link").unwrap_or(primary);
        let surface = color("background").unwrap_or(hex(if dark { 0x050505 } else { 0xf5f5f5 }));
        let title = readable(
            color("text-title").unwrap_or(hex(if dark { 0xe8e8e8 } else { 0x303030 })),
            surface,
            on(surface),
        );
        let subtitle = readable(
            color("text-subtitle").unwrap_or(mix(title, surface, 0.3)),
            surface,
            title,
        );
        let card = color("card-background").unwrap_or(hex(if dark { 0x0d0d0d } else { 0xffffff }));
        // Homer's dark palettes hold little more than the highlights, so the steps between
        // containers go toward white, or a sheet could not be told from its scrim.
        let lift = |color: Hsla, share: f32| match dark {
            true => mix(color, gpui::white(), share),
            false => mix(color, title, share),
        };
        let bar = primary;
        let on_bar = color("text-header")
            .filter(|text| contrast(*text, bar) >= 3.)
            .unwrap_or(on(bar));
        Some(Self {
            primary: readable(primary, surface, title),
            on_primary: on(readable(primary, surface, title)),
            primary_container,
            on_primary_container: on(primary_container),
            secondary: readable(link, surface, title),
            secondary_container: mix(card, link, 0.22),
            on_secondary_container: readable(
                title,
                mix(card, link, 0.22),
                on(mix(card, link, 0.22)),
            ),
            tertiary: readable(hover, surface, title),
            tertiary_container: mix(card, hover, 0.22),
            on_tertiary_container: on(mix(card, hover, 0.22)),
            surface,
            on_surface: title,
            on_surface_variant: subtitle,
            container_low: match dark {
                true => lift(surface, 0.055),
                false => mix(surface, card, 0.6),
            },
            container: card,
            container_high: lift(card, if dark { 0.10 } else { 0.05 }),
            container_highest: lift(card, if dark { 0.16 } else { 0.10 }),
            outline: mix(surface, subtitle, 0.6),
            outline_variant: mix(surface, subtitle, 0.25),
            inverse_primary: primary,
            inverse_surface: title,
            inverse_on_surface: surface,
            bar,
            on_bar,
            ..Self::errors(dark)
        })
    }

    fn errors(dark: bool) -> Self {
        let none = gpui::transparent_black();
        let (error, on_error, container, on_container) = match dark {
            true => (0xffb4ab, 0x690005, 0x93000a, 0xffdad6),
            false => (0xba1a1a, 0xffffff, 0xffdad6, 0x410002),
        };
        Self {
            dark,
            error: hex(error),
            on_error: hex(on_error),
            error_container: hex(container),
            on_error_container: hex(on_container),
            primary: none,
            on_primary: none,
            primary_container: none,
            on_primary_container: none,
            secondary: none,
            secondary_container: none,
            on_secondary_container: none,
            tertiary: none,
            tertiary_container: none,
            on_tertiary_container: none,
            surface: none,
            on_surface: none,
            on_surface_variant: none,
            container_low: none,
            container: none,
            container_high: none,
            container_highest: none,
            outline: none,
            outline_variant: none,
            inverse_surface: none,
            inverse_on_surface: none,
            inverse_primary: none,
            bar: none,
            on_bar: none,
        }
    }

    fn finish(mut self) -> Self {
        self.inverse_surface = self.on_surface;
        self.inverse_on_surface = self.surface;
        self.bar = self.surface;
        self.on_bar = self.on_surface;
        self
    }
}

/// The schemes in use. `active` changes while a page of the other kind draws.
pub struct Theme {
    active: RefCell<Arc<Scheme>>,
    /// Whether the row of servers stands below the page that draws now.
    server_bar: Cell<bool>,
    /// What the system's gesture bar covers at the foot of the page that draws now. Lists end
    /// with that much room, so their content passes under the bar.
    pub(crate) foot: Cell<Pixels>,
    /// Whether the page that draws now is the one on top.
    pub(crate) on_top: Cell<bool>,
    /// What the host was last told about the icons of the status bar.
    pub(crate) dark_icons: Cell<Option<bool>>,
    pub dashboard: Arc<Scheme>,
    pub native: Arc<Scheme>,
    pub font_scale: f32,
    /// The cutout's rectangles in dp: left, top, right, bottom.
    pub cutouts: Vec<[f32; 4]>,
}

impl Global for Theme {}

static FORCED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

/// Fixes dark or light, for a picture.
pub fn force_dark(dark: bool) {
    FORCED.set(dark).ok();
}

impl Theme {
    pub fn load(appearance: WindowAppearance, cx: &mut App) {
        let services = cx.global::<crate::Services>().clone();
        let dark = FORCED.get().copied().unwrap_or(matches!(
            appearance,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ));
        let colors = services
            .platform
            .system_colors()
            .into_iter()
            .map(|(name, argb)| (name, Hsla::from(rgba(argb.rotate_left(8)))))
            .collect();
        let native =
            Arc::new(Scheme::system(&colors, dark).unwrap_or_else(|| Scheme::fallback(dark)));
        let homer = (services.client.settings().theme == ThemeSource::Homer)
            .then(|| services.client.dashboard())
            .flatten()
            .and_then(|board| Scheme::homer(if dark { &board.dark } else { &board.light }, dark));
        let dashboard = homer.map_or_else(|| native.clone(), Arc::new);
        cx.set_global(Self {
            active: RefCell::new(native.clone()),
            server_bar: Cell::new(false),
            foot: Cell::new(gpui::px(0.)),
            on_top: Cell::new(false),
            dark_icons: Cell::new(None),
            dashboard,
            native,
            font_scale: services.platform.font_scale().clamp(0.7, 2.5),
            cutouts: services.platform.cutouts(),
        });
    }

    pub(crate) fn has_server_bar(&self) -> bool {
        self.server_bar.get()
    }

    pub fn scheme(&self) -> Arc<Scheme> {
        self.active.borrow().clone()
    }
}

pub trait ActiveTheme {
    fn theme(&self) -> &Theme;
    fn scheme(&self) -> Arc<Scheme> {
        self.theme().scheme()
    }
}

impl ActiveTheme for App {
    fn theme(&self) -> &Theme {
        self.global::<Theme>()
    }
}

/// Draws `child` in `scheme`, whatever the rest of the window uses.
pub fn themed(scheme: Arc<Scheme>, child: impl IntoElement) -> Themed {
    Themed {
        scheme,
        server_bar: None,
        on_top: None,
        child: child.into_any_element(),
    }
}

pub struct Themed {
    scheme: Arc<Scheme>,
    server_bar: Option<bool>,
    on_top: Option<bool>,
    child: AnyElement,
}

impl Themed {
    /// Says whether the row of servers stands below what this draws.
    pub(crate) fn server_bar(mut self, bar: bool) -> Self {
        self.server_bar = Some(bar);
        self
    }

    /// Says whether this is the page on top, whose bar decides about the system's icons.
    pub(crate) fn on_top(mut self, top: bool) -> Self {
        self.on_top = Some(top);
        self
    }

    fn within<R>(&mut self, cx: &mut App, draw: impl FnOnce(&mut AnyElement, &mut App) -> R) -> R {
        let theme = cx.theme();
        let scheme = theme.active.replace(self.scheme.clone());
        let bar = theme.server_bar.get();
        theme.server_bar.set(self.server_bar.unwrap_or(bar));
        let top = theme.on_top.get();
        theme.on_top.set(self.on_top.unwrap_or(top));
        let result = draw(&mut self.child, cx);
        let theme = cx.theme();
        theme.active.replace(scheme);
        theme.server_bar.set(bar);
        theme.on_top.set(top);
        result
    }
}

impl Element for Themed {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let layout = self.within(cx, |child, cx| child.request_layout(window, cx));
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.within(cx, |child, cx| {
            child.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.within(cx, |child, cx| child.paint(window, cx));
    }
}
