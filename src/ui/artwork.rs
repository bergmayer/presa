//! Album artwork support using ratatui-image.
//!
//! Displays album art in terminals that support graphics protocols
//! (Kitty, iTerm2, Sixel) or falls back to halfblocks.

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use image::DynamicImage;
use ratatui::prelude::*;
use ratatui_image::{Resize, StatefulImage, picker::Picker, protocol::StatefulProtocol};

use crate::app::state::ArtworkMode;
#[cfg(feature = "desktop")]
use crate::media::character_art::character_render;
use crate::media::character_art::{BrailleRender, build_braille_render};

// Kitty uploads are emitted once per protocol. Compositing can discard the cell
// carrying an upload even when later frames still reference its image ID.
#[cfg(all(feature = "desktop", target_os = "macos"))]
thread_local! {
    static KITTY_UPLOADS: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
}

#[cfg(all(feature = "desktop", target_os = "macos"))]
pub(crate) fn with_kitty_uploads<T>(draw: impl FnOnce() -> T) -> (T, Vec<u8>) {
    KITTY_UPLOADS.with(|slot| {
        slot.replace(Some(Vec::new()));
        let result = draw();
        (result, slot.take().unwrap_or_default())
    })
}

#[cfg(all(feature = "desktop", target_os = "macos"))]
fn collect_kitty_upload(frame: &mut Frame, area: Rect) {
    KITTY_UPLOADS.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(uploads) = slot.as_mut() else { return };
        // ratatui-image encodes an entire placeholder row into its first
        // cell. Give each visible cell its own position before Ratatui
        // composites dialogs, scrolls columns or diffs the next frame.
        for y in area.top()..area.bottom() {
            let Some(cell) = frame.buffer_mut().cell_mut((area.left(), y)) else {
                continue;
            };
            let symbol = cell.symbol();
            let Some((prefix, placeholders)) = symbol.split_once("\u{10eeee}") else {
                continue;
            };
            let Some((upload, color)) = prefix.split_once("\x1b[s\x1b[38;2;") else {
                continue;
            };
            let Some(rgb) = color.strip_suffix('m') else {
                continue;
            };
            let mut components = rgb.split(';').filter_map(|s| s.parse::<u8>().ok());
            let (Some(r), Some(g), Some(b)) =
                (components.next(), components.next(), components.next())
            else {
                continue;
            };
            let mut marks = placeholders.chars();
            let (Some(row), Some(_), Some(high)) = (marks.next(), marks.next(), marks.next())
            else {
                continue;
            };
            let width = 1 + marks.take_while(|c| *c == '\u{10eeee}').count();
            uploads.extend_from_slice(upload.as_bytes());
            for (x, column) in KITTY_DIACRITICS
                .iter()
                .take(width.min(usize::from(area.width)))
                .enumerate()
            {
                let cell = &mut frame.buffer_mut()[(area.x + x as u16, y)];
                cell.set_skip(false);
                cell.set_fg(Color::Rgb(r, g, b));
                cell.set_symbol(&format!("\u{10eeee}{row}{column}{high}"));
            }
        }
    });
}

// Kitty graphics protocol's rowcolumn-diacritics.txt, in protocol order.
#[cfg(all(feature = "desktop", target_os = "macos"))]
#[rustfmt::skip]
const KITTY_DIACRITICS: &[char] = &[
    '\u{305}', '\u{30D}', '\u{30E}', '\u{310}', '\u{312}', '\u{33D}', '\u{33E}', '\u{33F}',
    '\u{346}', '\u{34A}', '\u{34B}', '\u{34C}', '\u{350}', '\u{351}', '\u{352}', '\u{357}',
    '\u{35B}', '\u{363}', '\u{364}', '\u{365}', '\u{366}', '\u{367}', '\u{368}', '\u{369}',
    '\u{36A}', '\u{36B}', '\u{36C}', '\u{36D}', '\u{36E}', '\u{36F}', '\u{483}', '\u{484}',
    '\u{485}', '\u{486}', '\u{487}', '\u{592}', '\u{593}', '\u{594}', '\u{595}', '\u{597}',
    '\u{598}', '\u{599}', '\u{59C}', '\u{59D}', '\u{59E}', '\u{59F}', '\u{5A0}', '\u{5A1}',
    '\u{5A8}', '\u{5A9}', '\u{5AB}', '\u{5AC}', '\u{5AF}', '\u{5C4}', '\u{610}', '\u{611}',
    '\u{612}', '\u{613}', '\u{614}', '\u{615}', '\u{616}', '\u{617}', '\u{657}', '\u{658}',
    '\u{659}', '\u{65A}', '\u{65B}', '\u{65D}', '\u{65E}', '\u{6D6}', '\u{6D7}', '\u{6D8}',
    '\u{6D9}', '\u{6DA}', '\u{6DB}', '\u{6DC}', '\u{6DF}', '\u{6E0}', '\u{6E1}', '\u{6E2}',
    '\u{6E4}', '\u{6E7}', '\u{6E8}', '\u{6EB}', '\u{6EC}', '\u{730}', '\u{732}', '\u{733}',
    '\u{735}', '\u{736}', '\u{73A}', '\u{73D}', '\u{73F}', '\u{740}', '\u{741}', '\u{743}',
    '\u{745}', '\u{747}', '\u{749}', '\u{74A}', '\u{7EB}', '\u{7EC}', '\u{7ED}', '\u{7EE}',
    '\u{7EF}', '\u{7F0}', '\u{7F1}', '\u{7F3}', '\u{816}', '\u{817}', '\u{818}', '\u{819}',
    '\u{81B}', '\u{81C}', '\u{81D}', '\u{81E}', '\u{81F}', '\u{820}', '\u{821}', '\u{822}',
    '\u{823}', '\u{825}', '\u{826}', '\u{827}', '\u{829}', '\u{82A}', '\u{82B}', '\u{82C}',
    '\u{82D}', '\u{951}', '\u{953}', '\u{954}', '\u{F82}', '\u{F83}', '\u{F86}', '\u{F87}',
    '\u{135D}', '\u{135E}', '\u{135F}', '\u{17DD}', '\u{193A}', '\u{1A17}', '\u{1A75}', '\u{1A76}',
    '\u{1A77}', '\u{1A78}', '\u{1A79}', '\u{1A7A}', '\u{1A7B}', '\u{1A7C}', '\u{1B6B}', '\u{1B6D}',
    '\u{1B6E}', '\u{1B6F}', '\u{1B70}', '\u{1B71}', '\u{1B72}', '\u{1B73}', '\u{1CD0}', '\u{1CD1}',
    '\u{1CD2}', '\u{1CDA}', '\u{1CDB}', '\u{1CE0}', '\u{1DC0}', '\u{1DC1}', '\u{1DC3}', '\u{1DC4}',
    '\u{1DC5}', '\u{1DC6}', '\u{1DC7}', '\u{1DC8}', '\u{1DC9}', '\u{1DCB}', '\u{1DCC}', '\u{1DD1}',
    '\u{1DD2}', '\u{1DD3}', '\u{1DD4}', '\u{1DD5}', '\u{1DD6}', '\u{1DD7}', '\u{1DD8}', '\u{1DD9}',
    '\u{1DDA}', '\u{1DDB}', '\u{1DDC}', '\u{1DDD}', '\u{1DDE}', '\u{1DDF}', '\u{1DE0}', '\u{1DE1}',
    '\u{1DE2}', '\u{1DE3}', '\u{1DE4}', '\u{1DE5}', '\u{1DE6}', '\u{1DFE}', '\u{20D0}', '\u{20D1}',
    '\u{20D4}', '\u{20D5}', '\u{20D6}', '\u{20D7}', '\u{20DB}', '\u{20DC}', '\u{20E1}', '\u{20E7}',
    '\u{20E9}', '\u{20F0}', '\u{2CEF}', '\u{2CF0}', '\u{2CF1}', '\u{2DE0}', '\u{2DE1}', '\u{2DE2}',
    '\u{2DE3}', '\u{2DE4}', '\u{2DE5}', '\u{2DE6}', '\u{2DE7}', '\u{2DE8}', '\u{2DE9}', '\u{2DEA}',
    '\u{2DEB}', '\u{2DEC}', '\u{2DED}', '\u{2DEE}', '\u{2DEF}', '\u{2DF0}', '\u{2DF1}', '\u{2DF2}',
    '\u{2DF3}', '\u{2DF4}', '\u{2DF5}', '\u{2DF6}', '\u{2DF7}', '\u{2DF8}', '\u{2DF9}', '\u{2DFA}',
    '\u{2DFB}', '\u{2DFC}', '\u{2DFD}', '\u{2DFE}', '\u{2DFF}', '\u{A66F}', '\u{A67C}', '\u{A67D}',
    '\u{A6F0}', '\u{A6F1}', '\u{A8E0}', '\u{A8E1}', '\u{A8E2}', '\u{A8E3}', '\u{A8E4}', '\u{A8E5}',
    '\u{A8E6}', '\u{A8E7}', '\u{A8E8}', '\u{A8E9}', '\u{A8EA}', '\u{A8EB}', '\u{A8EC}', '\u{A8ED}',
    '\u{A8EE}', '\u{A8EF}', '\u{A8F0}', '\u{A8F1}', '\u{AAB0}', '\u{AAB2}', '\u{AAB3}', '\u{AAB7}',
    '\u{AAB8}', '\u{AABE}', '\u{AABF}', '\u{AAC1}', '\u{FE20}', '\u{FE21}', '\u{FE22}', '\u{FE23}',
    '\u{FE24}', '\u{FE25}', '\u{FE26}', '\u{10A0F}', '\u{10A38}', '\u{1D185}', '\u{1D186}', '\u{1D187}',
    '\u{1D188}', '\u{1D189}', '\u{1D1AA}', '\u{1D1AB}', '\u{1D1AC}', '\u{1D1AD}', '\u{1D242}', '\u{1D243}',
    '\u{1D244}',
];

/// Placeholder identity matching the graphical frontend's artwork icons.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Placeholder {
    Track,
    Album,
    Artist,
}

impl Placeholder {
    fn mask(self) -> &'static [u8] {
        match self {
            Self::Track => include_bytes!("../../assets/artwork/track.png"),
            Self::Album => include_bytes!("../../assets/artwork/album.png"),
            Self::Artist => include_bytes!("../../assets/artwork/artist.png"),
        }
    }
}

/// Render missing artwork through the selected image, half-block or braille encoder.
pub fn render_placeholder(frame: &mut Frame, area: Rect, kind: Placeholder) -> bool {
    render_placeholder_slice(frame, area, kind, 0, area.height)
}
pub fn render_placeholder_slice(
    frame: &mut Frame,
    area: Rect,
    kind: Placeholder,
    skip: u16,
    full: u16,
) -> bool {
    let colors = crate::ui::theme::theme().colors;
    let key = format!(
        "placeholder:{kind:?}:{:?}:{:?}",
        colors.fg_muted, colors.bg_secondary
    );
    let data = PLACEHOLDERS.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(data) = cache.get(&key) {
            return Some(data.clone());
        }
        let data = match placeholder_png(kind, colors.fg_muted, colors.bg_secondary) {
            Ok(data) => Arc::new(data),
            Err(error) => {
                tracing::warn!(%error, "Could not prepare artwork placeholder");
                return None;
            }
        };
        cache.insert(key.clone(), data.clone());
        Some(data)
    });
    if data.is_some_and(|data| match kind {
        Placeholder::Artist => render_grid_portrait_slice(frame, area, &key, &data, skip, full),
        _ => render_grid_image_slice(frame, area, &key, &data, skip, full),
    }) {
        return true;
    }
    if area.is_empty() {
        return false;
    }
    let symbol = match kind {
        Placeholder::Track => "♪",
        Placeholder::Artist => "♙",
        Placeholder::Album => "◉",
    };
    let center = full / 2;
    if !(skip..skip.saturating_add(area.height)).contains(&center) {
        return true;
    }
    let line = Rect::new(area.x, area.y + (center - skip), area.width, 1);
    frame.render_widget(
        ratatui::widgets::Paragraph::new(symbol)
            .centered()
            .style(Style::default().fg(colors.fg_muted)),
        line,
    );
    true
}

fn placeholder_png(
    kind: Placeholder,
    foreground: Color,
    background: Color,
) -> image::ImageResult<Vec<u8>> {
    let rgb = |color| match color {
        Color::Rgb(r, g, b) => [r, g, b],
        Color::White => [255; 3],
        Color::Reset => [128; 3],
        _ => [0; 3],
    };
    let foreground = rgb(foreground);
    let background = rgb(background);
    let mut pixels = image::load_from_memory(kind.mask())?.to_rgba8();
    for pixel in pixels.pixels_mut() {
        let alpha = u32::from(pixel[3]);
        for channel in 0..3 {
            pixel[channel] = ((u32::from(foreground[channel]) * alpha
                + u32::from(background[channel]) * (255 - alpha))
                / 255) as u8;
        }
        pixel[3] = 255;
    }
    let mut output = std::io::Cursor::new(Vec::new());
    pixels.write_to(&mut output, image::ImageFormat::Png)?;
    Ok(output.into_inner())
}

/// Artwork renderer using ratatui-image.
///
/// This struct manages the picker (terminal capability detection) and the
/// current image protocol for rendering.
pub struct ArtworkRenderer {
    picker: Option<Picker>,
    protocol: Option<StatefulProtocol>,
    current_thumb: Option<String>,
    current_image_id: Option<u64>,
    braille_image: Option<Arc<DynamicImage>>,
    mode: ArtworkMode,
    /// The protocol type detected at startup (for restoring after Halfblocks override).
    native_protocol: Option<ratatui_image::picker::ProtocolType>,
}

impl Default for ArtworkRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl ArtworkRenderer {
    /// Create without a picker (no graphics, placeholder fallback).
    pub fn new() -> Self {
        Self {
            picker: None,
            protocol: None,
            current_thumb: None,
            current_image_id: None,
            braille_image: None,
            mode: ArtworkMode::Auto,
            native_protocol: None,
        }
    }

    /// Create with a pre-initialized picker for graphics support.
    pub fn new_with_picker(picker: Picker) -> Self {
        let native = picker.protocol_type();
        tracing::info!("Artwork protocol: {:?}", native);
        Self {
            picker: Some(picker),
            protocol: None,
            current_thumb: None,
            current_image_id: None,
            braille_image: None,
            mode: ArtworkMode::Auto,
            native_protocol: Some(native),
        }
    }

    /// Get the detected protocol type name (for display in settings).
    pub fn protocol_name(&self) -> &'static str {
        match &self.picker {
            Some(picker) => match picker.protocol_type() {
                ratatui_image::picker::ProtocolType::Halfblocks => "halfblocks",
                ratatui_image::picker::ProtocolType::Sixel => "sixel",
                ratatui_image::picker::ProtocolType::Kitty => "kitty",
                ratatui_image::picker::ProtocolType::Iterm2 => "iterm2",
            },
            None => "none",
        }
    }

    /// Load and prepare an image for rendering.
    /// Returns true if the image was loaded successfully.
    pub fn load_image(&mut self, image_data: &[u8], thumb_path: &str) -> bool {
        let image_id = artwork_id(thumb_path, image_data);
        if self.current_image_id == Some(image_id) {
            if self.mode == ArtworkMode::Braille && self.braille_image.is_some() {
                return true;
            }
            if self.mode != ArtworkMode::Braille && self.protocol.is_some() {
                return true;
            }
        }

        let Some(img) = decoded_image(image_id, image_data) else {
            return false;
        };
        self.protocol = None;
        self.braille_image = Some(img.clone());
        if self.mode != ArtworkMode::Braille {
            let Some(picker) = self.picker.as_mut() else {
                return false;
            };
            self.protocol = Some(picker.new_resize_protocol((*img).clone()));
        }
        self.current_thumb = Some(thumb_path.into());
        self.current_image_id = Some(image_id);
        true
    }

    /// Load an image with the top portion cropped (for scrolling).
    /// `crop_fraction` is 0.0..1.0 indicating how much of the top to remove.
    pub fn load_image_cropped(
        &mut self,
        image_data: &[u8],
        thumb_path: &str,
        crop_fraction: f32,
    ) -> bool {
        if crop_fraction <= 0.0 {
            return self.load_image(image_data, thumb_path);
        }

        // Cache key includes crop amount to avoid re-creating protocol unnecessarily
        let crop_key = format!("{}:c{}", thumb_path, (crop_fraction * 100.0) as u32);
        let image_id = artwork_id(&crop_key, image_data);
        if self.current_image_id == Some(image_id) && self.has_image() {
            return true;
        }

        let Some(img) = decoded_image(artwork_id(thumb_path, image_data), image_data) else {
            return false;
        };

        let crop_pixels =
            (img.height() as f32 * crop_fraction).min(img.height() as f32 - 1.0) as u32;
        let cropped = if crop_pixels > 0 && crop_pixels < img.height() {
            img.crop_imm(0, crop_pixels, img.width(), img.height() - crop_pixels)
        } else {
            (*img).clone()
        };

        if self.mode == ArtworkMode::Braille {
            self.braille_image = Some(Arc::new(cropped));
            self.protocol = None;
            self.current_thumb = Some(crop_key);
            self.current_image_id = Some(image_id);
            return true;
        }

        let Some(ref mut picker) = self.picker else {
            return false;
        };
        self.protocol = Some(picker.new_resize_protocol(cropped));
        self.braille_image = None;
        self.current_thumb = Some(crop_key);
        self.current_image_id = Some(image_id);
        true
    }

    /// Clear the current image.
    pub fn clear(&mut self) {
        self.protocol = None;
        self.braille_image = None;
        self.current_thumb = None;
        self.current_image_id = None;
    }

    /// Render the artwork to a frame area.
    ///
    /// `Resize::Scale` rather than `Resize::Crop`/`Resize::Fit` because
    /// in ratatui-image 9 only `Scale` actually upscales when the
    /// source image is smaller than the render area — the other two
    /// cap at source pixel size and leave a tiny cover drifting in the
    /// upper-left of a much larger box. server thumbs come back at
    /// 300–600 px while the now-playing panel can easily be 800+ px
    /// tall on a wide terminal, so without `Scale` the cover doesn't
    /// fill its square.
    pub fn render(&mut self, frame: &mut Frame, area: Rect) {
        if self.mode == ArtworkMode::Braille {
            if let Some(ref img) = self.braille_image {
                render_braille_image(
                    frame,
                    img,
                    area,
                    self.current_image_id.unwrap_or(0),
                    0,
                    area.height,
                );
            }
            return;
        }
        if let Some(ref mut protocol) = self.protocol {
            let image = StatefulImage::new().resize(Resize::Scale(None));
            frame.render_stateful_widget(image, area, protocol);
            #[cfg(all(feature = "desktop", target_os = "macos"))]
            collect_kitty_upload(frame, area);
        }
    }

    /// Check if there's an image loaded.
    pub fn has_image(&self) -> bool {
        if self.mode == ArtworkMode::Braille {
            return self.braille_image.is_some();
        }
        self.protocol.is_some()
    }

    /// Get the current thumb path.
    pub fn current_thumb(&self) -> Option<&str> {
        self.current_thumb.as_deref()
    }

    /// Change protocol only when the terminal encoder changes.
    pub fn set_protocol_type(&mut self, protocol_type: ratatui_image::picker::ProtocolType) {
        if let Some(picker) = self.picker.as_mut()
            && picker.protocol_type() != protocol_type
        {
            picker.set_protocol_type(protocol_type);
            self.protocol = None;
        }
    }
    /// Restore the terminal's native graphics encoder.
    pub fn restore_native_protocol(&mut self) {
        if let Some(native) = self.native_protocol {
            self.set_protocol_type(native);
        }
    }
    /// Select character or pixel artwork without discarding decoded pixels.
    pub fn set_mode(&mut self, mode: ArtworkMode) {
        self.mode = mode;
    }
}

// ============================================================================
// Braille Image Rendering
// ============================================================================

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct BrailleRenderKey {
    image_id: u64,
    max_width: u16,
    max_height: u16,
}

fn artwork_id(key: &str, data: &[u8]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut hasher);
    data.hash(&mut hasher);
    hasher.finish()
}

fn paint_braille_render(
    frame: &mut Frame,
    area: Rect,
    rendered: &BrailleRender,
    skip: u16,
    full: u16,
) {
    let origin_x = area.x + area.width.saturating_sub(rendered.width) / 2;
    let margin = full.saturating_sub(rendered.height) / 2;
    let buffer = frame.buffer_mut();
    for row in skip.saturating_sub(margin)
        ..rendered
            .height
            .min(skip.saturating_add(area.height).saturating_sub(margin))
    {
        for column in 0..rendered.width {
            let index = usize::from(row) * usize::from(rendered.width) + usize::from(column);
            let cell = rendered.cells[index];
            if cell.background.is_none() && cell.symbol == '⠀' {
                continue;
            }
            let target = &mut buffer[(origin_x + column, area.y + (margin + row - skip))];
            let [r, g, b] = cell.foreground;
            target.set_char(cell.symbol).set_fg(Color::Rgb(r, g, b));
            if let Some([r, g, b]) = cell.background {
                target.set_bg(Color::Rgb(r, g, b));
            }
        }
    }
}

fn render_braille_image(
    frame: &mut Frame,
    img: &DynamicImage,
    area: Rect,
    image_id: u64,
    skip: u16,
    full: u16,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let key = BrailleRenderKey {
        image_id,
        max_width: area.width,
        max_height: full,
    };
    BRAILLE_RENDERS.with(|renders| {
        let mut renders = renders.borrow_mut();
        if !renders.contains_key(&key) {
            let Some(rendered) = build_braille_render(img, area.width, full) else {
                return;
            };
            renders.insert(key, rendered);
        }
        if let Some(rendered) = renders.get(&key) {
            paint_braille_render(frame, area, rendered, skip, full);
        }
    });
}

// ============================================================================
// Album Art Grid — shared Picker and per-album protocol cache
// ============================================================================

const MAX_RENDERED_ARTWORK_ENTRIES: usize = 64;

struct BoundedCache<K, V> {
    values: HashMap<K, V>,
    order: VecDeque<K>,
    capacity: usize,
}

impl<K: Clone + Eq + Hash, V> BoundedCache<K, V> {
    fn new(capacity: usize) -> Self {
        Self {
            values: HashMap::new(),
            order: VecDeque::new(),
            capacity: capacity.max(1),
        }
    }

    fn contains_key(&self, key: &K) -> bool {
        self.values.contains_key(key)
    }

    fn touch(&mut self, key: &K) {
        if let Some(position) = self.order.iter().position(|candidate| candidate == key) {
            self.order.remove(position);
        }
        self.order.push_back(key.clone());
    }

    fn insert(&mut self, key: K, value: V) {
        if self.values.contains_key(&key) {
            self.values.insert(key.clone(), value);
            self.touch(&key);
            return;
        }
        while self.values.len() >= self.capacity {
            let Some(oldest) = self.order.pop_front() else {
                self.values.clear();
                break;
            };
            self.values.remove(&oldest);
        }
        self.values.insert(key.clone(), value);
        self.order.push_back(key);
    }

    fn get(&mut self, key: &K) -> Option<&V> {
        if !self.values.contains_key(key) {
            return None;
        }
        self.touch(key);
        self.values.get(key)
    }

    fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        if !self.values.contains_key(key) {
            return None;
        }
        self.touch(key);
        self.values.get_mut(key)
    }

    fn clear(&mut self) {
        self.values.clear();
        self.order.clear();
    }
}

thread_local! {
    static PLACEHOLDERS: RefCell<BoundedCache<String, Arc<Vec<u8>>>> = RefCell::new(BoundedCache::new(12));
    static GRID_PICKER: RefCell<Option<Picker>> = const { RefCell::new(None) };
    static GRID_PROTOCOLS: RefCell<BoundedCache<(u64, Rect, Option<[u8; 3]>), StatefulProtocol>> = RefCell::new(BoundedCache::new(MAX_RENDERED_ARTWORK_ENTRIES));
    static DECODED_IMAGES: RefCell<BoundedCache<u64, Arc<DynamicImage>>> = RefCell::new(BoundedCache::new(MAX_RENDERED_ARTWORK_ENTRIES));
    static BRAILLE_RENDERS: RefCell<BoundedCache<BrailleRenderKey, BrailleRender>> = RefCell::new(BoundedCache::new(MAX_RENDERED_ARTWORK_ENTRIES));
    static GRID_ARTWORK_MODE: RefCell<ArtworkMode> = const { RefCell::new(ArtworkMode::Auto) };
    static GRID_NATIVE_PROTOCOL: RefCell<Option<ratatui_image::picker::ProtocolType>> = const { RefCell::new(None) };
}

/// Initialize the grid renderer with a Picker clone.
/// Call once at startup alongside the main artwork renderer init.
pub fn init_grid_renderer(picker: Picker) {
    reset_grid_placements();
    GRID_NATIVE_PROTOCOL.with(|p| *p.borrow_mut() = Some(picker.protocol_type()));
    GRID_PICKER.with(|p| *p.borrow_mut() = Some(picker));
}

/// Render an album cover image to the given area.
/// Decoded pixels are shared; each on-screen placement owns its resize protocol.
/// Returns true if an image was rendered.
pub fn render_grid_image(frame: &mut Frame, area: Rect, key: &str, data: &[u8]) -> bool {
    render_grid_image_slice(frame, area, key, data, 0, area.height)
}
pub fn render_grid_image_slice(
    frame: &mut Frame,
    area: Rect,
    key: &str,
    data: &[u8],
    skip: u16,
    full: u16,
) -> bool {
    let id = artwork_id(key, data);
    render_grid_pixels(frame, area, skip, full, id, None, || {
        decoded_image(id, data)
    })
}

pub fn render_grid_portrait(frame: &mut Frame, area: Rect, key: &str, data: &[u8]) -> bool {
    render_grid_portrait_slice(frame, area, key, data, 0, area.height)
}
pub fn render_grid_portrait_slice(
    frame: &mut Frame,
    area: Rect,
    key: &str,
    data: &[u8],
    skip: u16,
    full: u16,
) -> bool {
    let id = artwork_id(key, data) ^ 0xc4fe_99d7_450c_1e11;
    let background = GRID_PICKER.with(|picker| {
        (picker.borrow().as_ref()?.protocol_type()
            == ratatui_image::picker::ProtocolType::Halfblocks)
            .then(|| {
                frame
                    .buffer_mut()
                    .cell((area.x, area.y))
                    .map(|cell| cell.bg)
            })
            .flatten()
    });
    let background = match background {
        Some(Color::Rgb(r, g, b)) => Some([r, g, b]),
        Some(_) => match crate::ui::theme::theme().colors.bg_primary {
            Color::Rgb(r, g, b) => Some([r, g, b]),
            _ => None,
        },
        None => None,
    };
    render_grid_pixels(frame, area, skip, full, id, background, || {
        if let Some(img) = DECODED_IMAGES.with(|cache| cache.borrow_mut().get(&id).cloned()) {
            return Some(img);
        }
        let image = image::load_from_memory(data).ok()?;
        let size = image.width().min(image.height()).min(256);
        let mut pixels = image
            .resize_to_fill(size, size, image::imageops::FilterType::Triangle)
            .to_rgba8();
        let radius = f64::from(size) / 2.;
        for (x, y, pixel) in pixels.enumerate_pixels_mut() {
            if (f64::from(x) + 0.5 - radius).powi(2) + (f64::from(y) + 0.5 - radius).powi(2)
                > radius * radius
            {
                *pixel = image::Rgba([0, 0, 0, 0]);
            }
        }
        let img = Arc::new(DynamicImage::ImageRgba8(pixels));
        DECODED_IMAGES.with(|cache| cache.borrow_mut().insert(id, img.clone()));
        Some(img)
    })
}

fn render_grid_pixels(
    frame: &mut Frame,
    area: Rect,
    skip: u16,
    full: u16,
    image_id: u64,
    background: Option<[u8; 3]>,
    pixels: impl FnOnce() -> Option<Arc<DynamicImage>>,
) -> bool {
    if area.is_empty() {
        return false;
    }
    if GRID_ARTWORK_MODE.with(|m| *m.borrow()) == ArtworkMode::Braille {
        let Some(image) = pixels() else { return false };
        render_braille_image(frame, &image, area, image_id, skip, full);
        return true;
    }
    let clipped = skip != 0 || full != area.height;
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    (image_id, skip, full, area.width, area.height).hash(&mut hash);
    let image_id = if clipped { hash.finish() } else { image_id };
    let pixels = || {
        let image = pixels()?;
        if !clipped {
            return Some(image);
        }
        let (cw, ch) = GRID_PICKER
            .with(|p| p.borrow().as_ref().map(|p| p.font_size()))
            .unwrap_or((10, 20));
        let width = u32::from(area.width) * u32::from(cw);
        let height = u32::from(full) * u32::from(ch);
        let scaled = image.resize(width, height, image::imageops::FilterType::Triangle);
        let mut slice = image::RgbaImage::new(width, u32::from(area.height) * u32::from(ch));
        image::imageops::overlay(&mut slice, &scaled, 0, -i64::from(skip) * i64::from(ch));
        Some(Arc::new(DynamicImage::ImageRgba8(slice)))
    };
    let placement = (image_id, area, background);
    let has_protocol = GRID_PROTOCOLS.with(|protos| protos.borrow().contains_key(&placement));

    if !has_protocol {
        let Some(img) = pixels() else {
            return false;
        };
        let created = GRID_PICKER.with(|picker_cell| {
            let mut picker_ref = picker_cell.borrow_mut();
            let Some(picker) = picker_ref.as_mut() else {
                return false;
            };

            let protocol = if let Some([r, g, b]) = background {
                let mut picker = picker.clone();
                picker.set_background_color([r, g, b, 255]);
                picker.new_resize_protocol((*img).clone())
            } else {
                picker.new_resize_protocol((*img).clone())
            };
            GRID_PROTOCOLS.with(|protos| {
                protos.borrow_mut().insert(placement, protocol);
            });
            true
        });
        if !created {
            return false;
        }
    }

    GRID_PROTOCOLS.with(|protos| {
        let mut map = protos.borrow_mut();
        if let Some(protocol) = map.get_mut(&placement) {
            // Scale thumbnails to fit the render area.
            let image = StatefulImage::new().resize(Resize::Scale(None));
            frame.render_stateful_widget(image, area, protocol);
            #[cfg(all(feature = "desktop", target_os = "macos"))]
            collect_kitty_upload(frame, area);
            true
        } else {
            false
        }
    })
}

fn decoded_image(image_id: u64, data: &[u8]) -> Option<Arc<DynamicImage>> {
    if let Some(image) = DECODED_IMAGES.with(|images| images.borrow_mut().get(&image_id).cloned()) {
        return Some(image);
    }
    let image = Arc::new(image::load_from_memory(data).ok()?);
    DECODED_IMAGES.with(|images| images.borrow_mut().insert(image_id, image.clone()));
    Some(image)
}

/// Recreate terminal placements while retaining decoded images and character artwork.
pub fn reset_grid_placements() {
    GRID_PROTOCOLS.with(|protocols| protocols.borrow_mut().clear());
}

/// Change the graphics encoder while retaining mode-independent decoded artwork.
pub fn set_grid_protocol_type(protocol_type: ratatui_image::picker::ProtocolType) {
    let changed = GRID_PICKER.with(|cell| {
        let mut picker = cell.borrow_mut();
        if let Some(picker) = picker.as_mut()
            && picker.protocol_type() != protocol_type
        {
            picker.set_protocol_type(protocol_type);
            return true;
        }
        false
    });
    if changed {
        reset_grid_placements();
    }
}
/// Whether the external terminal's detected protocol can display image placements.
pub(crate) fn native_images_available() -> bool {
    GRID_NATIVE_PROTOCOL.with(|native| {
        native
            .borrow()
            .is_some_and(|protocol| protocol != ratatui_image::picker::ProtocolType::Halfblocks)
    })
}

/// Encode the character artwork as SVG for a graphical image widget. Braille
/// shares the terminal encoder; half blocks use the same two-color cell geometry.
#[cfg(feature = "desktop")]
pub(crate) fn character_svg(data: &[u8], mode: ArtworkMode) -> Option<Vec<u8>> {
    use std::fmt::Write;
    let (width, height, cells) = character_render(data, mode)?;
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}" viewBox="0 0 {} {}">"#,
        width * 10,
        height * 20,
        width * 10,
        height * 20
    );
    for (index, cell) in cells.iter().enumerate() {
        let x = index % usize::from(width) * 10;
        let y = index / usize::from(width) * 20;
        let [br, bg, bb] = cell.background.unwrap_or([0, 0, 0]);
        let [fr, fg, fb] = cell.foreground;
        write!(
            svg,
            r#"<rect x="{x}" y="{y}" width="10" height="20" fill="rgb({br},{bg},{bb})"/>"#
        )
        .ok()?;
        if mode == ArtworkMode::Halfblocks {
            write!(
                svg,
                r#"<rect x="{x}" y="{y}" width="10" height="10" fill="rgb({fr},{fg},{fb})"/>"#
            )
            .ok()?;
        } else {
            write!(svg, r#"<text x="{x}" y="{}" font-family="monospace" font-size="20" fill="rgb({fr},{fg},{fb})">{}</text>"#, y+17,cell.symbol).ok()?;
        }
    }
    svg.push_str("</svg>");
    Some(svg.into_bytes())
}

/// Restore the detected terminal graphics encoder.
pub fn restore_grid_native_protocol() {
    if let Some(native) = GRID_NATIVE_PROTOCOL.with(|native| *native.borrow()) {
        set_grid_protocol_type(native);
    }
}
/// Choose pixel or character artwork, preserving reusable image and resize caches.
pub fn set_grid_artwork_mode(mode: ArtworkMode) {
    GRID_ARTWORK_MODE.with(|current| *current.borrow_mut() = mode);
}

#[cfg(test)]
mod cache_tests {
    use super::*;
    #[test]
    #[allow(deprecated)]
    fn placeholders_use_the_selected_character_encoder() {
        crate::ui::theme::set_theme(crate::app::theme::ThemeName::SolarizedDark);
        let mut picker = Picker::from_fontsize((8, 16));
        picker.set_protocol_type(ratatui_image::picker::ProtocolType::Halfblocks);
        init_grid_renderer(picker);
        for mode in [ArtworkMode::Halfblocks, ArtworkMode::Braille] {
            set_grid_artwork_mode(mode);
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(60, 20)).unwrap();
            terminal
                .draw(|frame| {
                    for (index, kind) in
                        [Placeholder::Track, Placeholder::Album, Placeholder::Artist]
                            .into_iter()
                            .enumerate()
                    {
                        assert!(render_placeholder(
                            frame,
                            Rect::new(index as u16 * 20, 0, 20, 10),
                            kind
                        ));
                    }
                })
                .unwrap();
            let buffer = terminal.backend().buffer();
            for column in 0..3 {
                assert!((column * 20..column * 20 + 20).any(|x| (0..10).any(|y| {
                    buffer[(x, y)].symbol().chars().any(|symbol| match mode {
                        ArtworkMode::Halfblocks => matches!(symbol, '▀' | '▄'),
                        ArtworkMode::Braille => ('\u{2801}'..='\u{28ff}').contains(&symbol),
                        ArtworkMode::Auto => false,
                    })
                })));
            }
        }
    }
    #[test]
    #[allow(deprecated)]
    fn terminal_character_portraits_keep_corners_in_the_tile_background() {
        let picker = Picker::from_fontsize((8, 16));
        init_grid_renderer(picker);
        let image =
            DynamicImage::ImageRgb8(image::RgbImage::from_pixel(64, 64, image::Rgb([230; 3])));
        let mut png = std::io::Cursor::new(Vec::new());
        image.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let background = Color::Rgb(23, 56, 89);
        for mode in [ArtworkMode::Halfblocks, ArtworkMode::Braille] {
            set_grid_artwork_mode(mode);
            let area = Rect::new(0, 0, 16, 8);
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(16, 8)).unwrap();
            terminal
                .draw(|frame| {
                    frame.render_widget(
                        ratatui::widgets::Block::default().style(Style::default().bg(background)),
                        area,
                    );
                    assert!(render_grid_portrait(frame, area, "artist", png.get_ref()));
                })
                .unwrap();
            let buffer = terminal.backend().buffer();
            assert_eq!(buffer[(0, 0)].bg, background, "{mode:?}");
            assert_ne!(buffer[(8, 4)].fg, background, "{mode:?}");
        }
    }

    #[test]
    fn artwork_presentation_changes_reuse_decoded_pixels() {
        let image = DynamicImage::new_rgb8(128, 128);
        let mut bytes = std::io::Cursor::new(Vec::new());
        image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        let bytes = bytes.into_inner();
        let id = artwork_id("cover", &bytes);
        let decoded = decoded_image(id, &bytes).unwrap();
        for mode in [
            ArtworkMode::Braille,
            ArtworkMode::Auto,
            ArtworkMode::Braille,
        ] {
            set_grid_artwork_mode(mode);
            let cached = decoded_image(id, &bytes).unwrap();
            assert!(Arc::ptr_eq(&decoded, &cached));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "desktop")]
    #[test]
    fn graphical_character_art_uses_the_braille_encoder_and_preserves_aspect_ratio() {
        let image = DynamicImage::ImageRgb8(image::RgbImage::from_fn(16, 16, |x, y| {
            image::Rgb([(x * 16) as u8, (y * 16) as u8, 128])
        }));
        let mut bytes = std::io::Cursor::new(Vec::new());
        image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        let braille =
            String::from_utf8(character_svg(bytes.get_ref(), ArtworkMode::Braille).unwrap())
                .unwrap();
        assert!(
            braille
                .chars()
                .any(|symbol| ('\u{2801}'..='\u{28ff}').contains(&symbol))
        );
        let blocks =
            String::from_utf8(character_svg(bytes.get_ref(), ArtworkMode::Halfblocks).unwrap())
                .unwrap();
        assert!(blocks.contains("width=\"480\" height=\"480\""));
        assert!(blocks.contains("height=\"10\""));
    }
    #[test]
    fn changing_pixels_at_the_same_artwork_path_replaces_the_cached_image() {
        use image::GenericImageView;
        let mut pixels = image::RgbaImage::from_pixel(32, 32, image::Rgba([0, 0, 0, 255]));
        let encode = |pixels| {
            let mut output = std::io::Cursor::new(Vec::new());
            DynamicImage::ImageRgba8(pixels)
                .write_to(&mut output, image::ImageFormat::Bmp)
                .unwrap();
            output.into_inner()
        };
        let first = encode(pixels.clone());
        pixels.put_pixel(16, 16, image::Rgba([255, 255, 255, 255]));
        let second = encode(pixels);
        assert_eq!(&first[..64], &second[..64]);
        assert_eq!(&first[first.len() - 64..], &second[second.len() - 64..]);
        let mut renderer = ArtworkRenderer::new();
        renderer.set_mode(ArtworkMode::Braille);
        assert!(renderer.load_image(&first, "same-path"));
        assert!(renderer.load_image(&second, "same-path"));
        assert_eq!(
            renderer.braille_image.as_ref().unwrap().get_pixel(16, 16).0,
            [255, 255, 255, 255]
        );
    }
}
