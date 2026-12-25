//! Pictures from servers. They load only while a view asks for them, are decoded and shrunk off
//! GPUI's thread, and leave memory when others need the room.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::channel::oneshot;
use gpui::prelude::*;
use gpui::{
    App, Context, DevicePixels, Entity, Global, ObjectFit, Pixels, RenderImage, Role, SharedString,
    SvgRenderer, SvgSize, Task, Window, div, img, px, relative, size,
};
use image::imageops::FilterType;
use model::ServerId;

use super::Icon;
use crate::theme::ActiveTheme as _;

/// Decoded pictures in memory. A phone shows about 15 posters of 0.8 MB at a time.
const LIMIT: usize = 128 << 20;
const AT_ONCE: usize = 6;
/// How long a picture nobody asks for any more still waits for its turn.
const PATIENCE: Duration = Duration::from_millis(1500);
/// When a picture that failed is asked for again.
const RETRY: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    server: Option<ServerId>,
    url: SharedString,
    side: u32,
}

enum Entry {
    /// Wanted, not started.
    Waiting,
    Loading {
        _task: Task<()>,
    },
    Ready {
        image: Arc<RenderImage>,
        bytes: usize,
    },
    Failed(Instant),
}

pub(crate) struct Images {
    entries: HashMap<Key, (Entry, Instant)>,
    bytes: usize,
    loading: usize,
}

struct Shared(Entity<Images>);
impl Global for Shared {}

impl Images {
    pub(crate) fn init(cx: &mut App) {
        let images = cx.new(|cx| {
            crate::turn::announce(cx);
            Self {
                entries: HashMap::new(),
                bytes: 0,
                loading: 0,
            }
        });
        cx.set_global(Shared(images));
    }

    pub(crate) fn entity(cx: &App) -> Entity<Self> {
        cx.global::<Shared>().0.clone()
    }

    /// Forgets failures, once the device is online again.
    pub(crate) fn retry_failed(&mut self, cx: &mut Context<Self>) {
        self.entries
            .retain(|_, (entry, _)| !matches!(entry, Entry::Failed(_)));
        cx.notify();
    }

    /// Drops what no page showed lately. For low memory.
    pub(crate) fn trim(&mut self, limit: usize, cx: &mut Context<Self>) {
        if self.bytes <= limit {
            return;
        }
        let mut ready: Vec<_> = self
            .entries
            .iter()
            .filter(|(_, (entry, _))| matches!(entry, Entry::Ready { .. }))
            .map(|(key, (_, used))| (*used, key.clone()))
            .collect();
        ready.sort_by_key(|(used, _)| *used);
        let fresh = Instant::now().checked_sub(Duration::from_millis(500));
        for (used, key) in ready {
            if self.bytes <= limit || fresh.is_some_and(|fresh| used > fresh) {
                break;
            }
            if let Some((Entry::Ready { image, bytes }, _)) = self.entries.remove(&key) {
                self.bytes -= bytes;
                cx.drop_image(image, None);
            }
        }
    }

    fn get(&mut self, key: Key, cx: &mut Context<Self>) -> Option<Arc<RenderImage>> {
        let now = Instant::now();
        let (entry, used) = self
            .entries
            .entry(key)
            .or_insert_with(|| (Entry::Waiting, now));
        *used = now;
        match entry {
            Entry::Ready { image, .. } => return Some(image.clone()),
            Entry::Failed(at) if at.elapsed() > RETRY => *entry = Entry::Waiting,
            Entry::Failed(_) | Entry::Loading { .. } => return None,
            Entry::Waiting => {}
        }
        self.start(cx);
        None
    }

    /// Starts what was asked for last, since that is what is on screen now.
    fn start(&mut self, cx: &mut Context<Self>) {
        self.entries.retain(|_, (entry, used)| {
            !matches!(entry, Entry::Waiting) || used.elapsed() < PATIENCE
        });
        while self.loading < AT_ONCE {
            let next = self
                .entries
                .iter()
                .filter(|(_, (entry, _))| matches!(entry, Entry::Waiting))
                .max_by_key(|(_, (_, used))| *used)
                .map(|(key, _)| key.clone());
            let Some(key) = next else { return };
            self.loading += 1;
            let task = self.load(key.clone(), cx);
            if let Some((entry, _)) = self.entries.get_mut(&key) {
                *entry = Entry::Loading { _task: task };
            }
        }
    }

    fn load(&self, key: Key, cx: &mut Context<Self>) -> Task<()> {
        let client = cx.global::<crate::Services>().client.clone();
        let svg = cx.svg_renderer();
        let body = client.image(key.server.as_ref(), &key.url);
        cx.spawn(async move |this, cx| {
            let image = async {
                let body = body.await.ok()?;
                let (sender, receiver) = oneshot::channel();
                let side = key.side;
                client.offload(Box::new(move || {
                    let image = decode(&body, side, &svg);
                    if let Some(image) = &image {
                        gpui::preload_image(image);
                    }
                    sender.send(image).ok();
                }));
                receiver.await.ok().flatten()
            }
            .await;
            this.update(cx, |this, cx| {
                this.loading -= 1;
                let entry = match image {
                    Some(image) => {
                        let bytes = image.as_bytes(0).map_or(0, <[u8]>::len);
                        this.bytes += bytes;
                        Entry::Ready { image, bytes }
                    }
                    None => Entry::Failed(Instant::now()),
                };
                // Answering a finished task's own entry drops the task, which has nothing left
                // to do.
                this.entries.insert(key, (entry, Instant::now()));
                this.trim(LIMIT, cx);
                this.start(cx);
                cx.notify();
            })
            .ok();
        })
    }
}

/// Decodes a picture no larger than needed: `side` is the width it is drawn at, in pixels.
fn decode(body: &[u8], side: u32, svg: &SvgRenderer) -> Option<Arc<RenderImage>> {
    let Ok(format) = image::guess_format(body) else {
        let parsed = svg.parse_svg(body).ok()?;
        let side = DevicePixels(side as i32);
        return svg
            .render_parsed(&parsed, SvgSize::Size(size(side, side)))
            .ok();
    };
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(body), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(192 << 20);
    reader.limits(limits);
    let picture = reader.decode().ok()?;
    let (width, height) = (picture.width(), picture.height());
    if width == 0 || height == 0 {
        return None;
    }
    let picture = match width > side {
        true => {
            let height = (u64::from(height) * u64::from(side) / u64::from(width)).max(1) as u32;
            match width > side * 2 {
                true => picture.thumbnail_exact(side, height),
                false => picture.resize_exact(side, height, FilterType::Triangle),
            }
        }
        false => picture,
    };
    let mut pixels = picture.into_rgba8();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new([image::Frame::new(pixels)])))
}

pub(crate) fn fetch(
    server: Option<&ServerId>,
    url: Option<&SharedString>,
    width: Pixels,
    window: &Window,
    cx: &mut App,
) -> Option<Arc<RenderImage>> {
    let url = url.filter(|url| !url.trim().is_empty())?.clone();
    const SIDES: [u32; 9] = [48, 96, 144, 256, 384, 512, 768, 1080, 1440];
    let needed = (width.as_f32() * window.scale_factor()) as u32;
    let side = SIDES
        .into_iter()
        .find(|side| *side >= needed)
        .unwrap_or(1440);
    let key = Key {
        server: server.cloned(),
        url,
        side,
    };
    let images = Images::entity(cx);
    // Reading it makes this view draw again when a picture arrives.
    images.read(cx);
    images.update(cx, |images, cx| images.get(key, cx))
}

/// The first letter of a title, for a picture that is missing.
pub(crate) fn monogram(title: &str) -> String {
    use unicode_segmentation::UnicodeSegmentation as _;
    title
        .trim()
        .graphemes(true)
        .find(|letter| letter.chars().any(char::is_alphanumeric))
        .unwrap_or("?")
        .to_uppercase()
}

/// What surrounds a picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// 2:3, for movies and series.
    Poster,
    /// For artists, albums and services.
    Square,
    Round,
    /// 16:9, for the top of a page.
    Wide,
}

/// A picture that fills its frame, or the first letter of its title.
#[derive(IntoElement)]
pub struct Poster {
    server: Option<ServerId>,
    url: Option<SharedString>,
    title: SharedString,
    shape: Shape,
    width: Pixels,
    height: Option<Pixels>,
    radius: Pixels,
}

impl Poster {
    pub fn new(
        server: Option<ServerId>,
        url: Option<impl Into<SharedString>>,
        title: impl Into<SharedString>,
        shape: Shape,
        width: Pixels,
    ) -> Self {
        Self {
            server,
            url: url.map(Into::into),
            title: title.into(),
            shape,
            width,
            height: None,
            radius: px(12.).min(width / 8.),
        }
    }
    pub fn radius(mut self, radius: Pixels) -> Self {
        self.radius = radius;
        self
    }
    /// A fixed height instead of the shape's own.
    pub fn height(mut self, height: Pixels) -> Self {
        self.height = Some(height);
        self
    }
}

impl RenderOnce for Poster {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scheme = cx.scheme();
        let height = self.height.unwrap_or(match self.shape {
            Shape::Poster => self.width * 1.5,
            Shape::Square | Shape::Round => self.width,
            Shape::Wide => self.width * 9. / 16.,
        });
        let radius = match self.shape {
            Shape::Round => self.width / 2.,
            _ => self.radius,
        };
        let picture = fetch(
            self.server.as_ref(),
            self.url.as_ref(),
            self.width,
            window,
            cx,
        );
        div()
            .id("picture")
            .role(Role::Image)
            .aria_label(self.title.clone())
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(self.width)
            .h(height)
            .rounded(radius)
            .map(|this| match picture {
                Some(picture) => this.child(
                    img(picture)
                        .size_full()
                        .rounded(radius)
                        .object_fit(ObjectFit::Cover),
                ),
                None => this
                    .bg(scheme.primary_container)
                    .text_color(scheme.on_primary_container)
                    .text_size((self.width * 0.4).min(px(40.)))
                    .line_height(relative(1.))
                    .child(monogram(&self.title)),
            })
    }
}

/// A service's own icon, which brings its shape and stands on nothing.
#[derive(IntoElement)]
pub struct Logo {
    pub url: Option<SharedString>,
    pub title: SharedString,
    pub side: Pixels,
}

impl RenderOnce for Logo {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let scheme = cx.scheme();
        let picture = fetch(None, self.url.as_ref(), self.side, window, cx);
        let frame = div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(self.side)
            .rounded(px(10.));
        match picture {
            Some(picture) => frame.child(img(picture).size_full().object_fit(ObjectFit::Contain)),
            None if self.title.is_empty() => {
                frame.child(Icon::Dns.sized(self.side * 0.6, scheme.on_surface_variant))
            }
            None => frame
                .bg(scheme.primary_container)
                .text_color(scheme.on_primary_container)
                .text_size(self.side * 0.45)
                .line_height(relative(1.))
                .child(monogram(&self.title)),
        }
    }
}
