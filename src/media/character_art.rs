//! Character artwork shared by terminal and native renderers.
#[cfg(any(feature = "desktop", feature = "mobile"))]
use crate::app::state::ArtworkMode;
use image::DynamicImage;
/// Render an image as Braille characters in the given area.
///
/// Uses adaptive thresholding: computes the median luminance of the resized image
/// so that roughly half the dots are lit, producing dense output regardless of
/// whether the source image is dark or bright.
///
/// Each terminal cell maps to a 2x4 pixel block using Unicode Braille patterns (U+2800..U+28FF).
/// Dot bit mapping per cell:
///   Col 0: bits 0,1,2,6 (rows 0-3)
///   Col 1: bits 3,4,5,7 (rows 0-3)
#[derive(Clone, Copy)]
pub(crate) struct BrailleCell {
    pub symbol: char,
    pub foreground: [u8; 3],
    pub background: Option<[u8; 3]>,
}

pub(crate) struct BrailleRender {
    pub width: u16,
    pub height: u16,
    pub cells: Vec<BrailleCell>,
}

pub(crate) fn build_braille_render(
    img: &DynamicImage,
    max_width: u16,
    max_height: u16,
) -> Option<BrailleRender> {
    use image::GenericImageView;

    if max_width == 0 || max_height == 0 {
        return None;
    }

    // Preserve the source aspect ratio and center the result inside `area`.
    // Braille cells contain 2 × 4 pixels.
    let (src_w, src_h) = img.dimensions();
    if src_w == 0 || src_h == 0 {
        return None;
    }
    let area_px_w = max_width as u32 * 2;
    let area_px_h = max_height as u32 * 4;
    let (dest_px_w, dest_px_h) = if src_w * area_px_h <= src_h * area_px_w {
        // Height-limited.
        ((src_w * area_px_h / src_h).max(1), area_px_h)
    } else {
        // Width-limited.
        (area_px_w, (src_h * area_px_w / src_w).max(1))
    };
    let dest_w = ((dest_px_w / 2) as u16).clamp(1, max_width);
    let dest_h = ((dest_px_h / 4) as u16).clamp(1, max_height);
    let pixel_w = dest_w as u32 * 2;
    let pixel_h = dest_h as u32 * 4;

    let resized = img.resize_exact(pixel_w, pixel_h, image::imageops::FilterType::Triangle);

    // Build luminance histogram for adaptive thresholding
    let mut histogram = [0u32; 256];
    let mut total_pixels = 0;
    for y in 0..pixel_h {
        for x in 0..pixel_w {
            let pixel = resized.get_pixel(x, y);
            if pixel[3] < 128 {
                continue;
            }
            total_pixels += 1;
            let lum =
                (pixel[0] as u32 * 299 + pixel[1] as u32 * 587 + pixel[2] as u32 * 114) / 1000;
            histogram[lum.min(255) as usize] += 1;
        }
    }

    // Find the median luminance — threshold where ~50% of pixels are above
    let target = total_pixels / 2;
    let mut cumulative = 0u32;
    let mut threshold = 128u32;
    for (lum, &count) in histogram.iter().enumerate() {
        cumulative += count;
        if cumulative >= target {
            threshold = lum as u32;
            break;
        }
    }
    // Clamp threshold so we never go fully black or fully white
    threshold = threshold.clamp(15, 240);

    // Braille dot bit positions:
    // (0,0)→bit0  (1,0)→bit3
    // (0,1)→bit1  (1,1)→bit4
    // (0,2)→bit2  (1,2)→bit5
    // (0,3)→bit6  (1,3)→bit7
    let bit_map: [[u8; 4]; 2] = [
        [0, 1, 2, 6], // col 0, rows 0-3
        [3, 4, 5, 7], // col 1, rows 0-3
    ];

    let mut cells = Vec::with_capacity(dest_width_len(dest_w, dest_h));

    for row in 0..dest_h as u32 {
        for col in 0..dest_w as u32 {
            let px = col * 2;
            let py = row * 4;

            let mut pattern: u8 = 0;
            let mut fg_r: u32 = 0;
            let mut fg_g: u32 = 0;
            let mut fg_b: u32 = 0;
            let mut bright_count: u32 = 0;
            let mut bg_r: u32 = 0;
            let mut bg_g: u32 = 0;
            let mut bg_b: u32 = 0;
            let mut dark_count: u32 = 0;

            let has_transparency = (0..2).any(|dx| {
                (0..4).any(|dy| {
                    px + dx >= pixel_w
                        || py + dy >= pixel_h
                        || resized.get_pixel(px + dx, py + dy)[3] < 128
                })
            });
            for dx in 0..2u32 {
                for dy in 0..4u32 {
                    let x = px + dx;
                    let y = py + dy;
                    if x < pixel_w && y < pixel_h {
                        let pixel = resized.get_pixel(x, y);
                        if pixel[3] < 128 {
                            continue;
                        }
                        let r = pixel[0] as u32;
                        let g = pixel[1] as u32;
                        let b = pixel[2] as u32;
                        let lum = (r * 299 + g * 587 + b * 114) / 1000;
                        if has_transparency || lum >= threshold {
                            pattern |= 1 << bit_map[dx as usize][dy as usize];
                            fg_r += r;
                            fg_g += g;
                            fg_b += b;
                            bright_count += 1;
                        } else {
                            bg_r += r;
                            bg_g += g;
                            bg_b += b;
                            dark_count += 1;
                        }
                    }
                }
            }

            let ch = char::from_u32(0x2800 + pattern as u32).unwrap_or(' ');
            let fg_color = if let Some(count) = std::num::NonZeroU32::new(bright_count) {
                [
                    (fg_r / count.get()) as u8,
                    (fg_g / count.get()) as u8,
                    (fg_b / count.get()) as u8,
                ]
            } else {
                [0, 0, 0]
            };
            let bg_color = if let Some(count) = std::num::NonZeroU32::new(dark_count) {
                [
                    (bg_r / count.get()) as u8,
                    (bg_g / count.get()) as u8,
                    (bg_b / count.get()) as u8,
                ]
            } else {
                fg_color
            };

            cells.push(BrailleCell {
                symbol: ch,
                foreground: fg_color,
                background: (!has_transparency).then_some(bg_color),
            });
        }
    }

    Some(BrailleRender {
        width: dest_w,
        height: dest_h,
        cells,
    })
}

fn dest_width_len(width: u16, height: u16) -> usize {
    usize::from(width).saturating_mul(usize::from(height))
}

#[cfg(feature = "desktop")]
pub(crate) fn character_render(
    data: &[u8],
    mode: ArtworkMode,
) -> Option<(u16, u16, Vec<BrailleCell>)> {
    character_render_image(&image::load_from_memory(data).ok()?, mode)
}

#[cfg(any(feature = "desktop", feature = "mobile"))]
fn character_render_image(
    image: &DynamicImage,
    mode: ArtworkMode,
) -> Option<(u16, u16, Vec<BrailleCell>)> {
    let result = match mode {
        ArtworkMode::Braille => {
            let render = build_braille_render(image, 48, 24)?;
            (render.width, render.height, render.cells)
        }
        ArtworkMode::Halfblocks => {
            let scaled = image.thumbnail(48, 48).to_rgb8();
            let width = scaled.width() as u16;
            let height = scaled.height().div_ceil(2) as u16;
            let cells = (0..height)
                .flat_map(|y| (0..width).map(move |x| (x, y)))
                .map(|(x, y)| {
                    let top = scaled.get_pixel(u32::from(x), u32::from(y) * 2).0;
                    let bottom = scaled
                        .get_pixel(
                            u32::from(x),
                            (u32::from(y) * 2 + 1).min(scaled.height() - 1),
                        )
                        .0;
                    BrailleCell {
                        symbol: '▀',
                        foreground: top,
                        background: Some(bottom),
                    }
                })
                .collect();
            (width, height, cells)
        }
        ArtworkMode::Auto => return None,
    };
    Some(result)
}

/// Colored character cells for hosts that draw ANSI artwork without a terminal emulator.
#[cfg(feature = "mobile")]
pub(crate) type RgbCharacterCell = (char, [u8; 3], [u8; 3]);

/// Encode a character grid with explicit RGB foreground and background colors.
#[cfg(feature = "mobile")]
pub(crate) fn character_cells(
    image: &DynamicImage,
    mode: ArtworkMode,
) -> Option<(u16, u16, Vec<RgbCharacterCell>)> {
    let (width, height, cells) = character_render_image(image, mode)?;
    let cells = cells
        .into_iter()
        .map(|cell| {
            (
                cell.symbol,
                cell.foreground,
                cell.background.unwrap_or([0, 0, 0]),
            )
        })
        .collect();
    Some((width, height, cells))
}
