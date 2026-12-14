//! Presa Segno artwork. The same masters feed the Dock and mobile exports.
use crate::app::theme::ThemeName;
use image::{RgbaImage, imageops::FilterType};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    Light,
    Dark,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Ios,
    MacOs,
}

pub fn render(
    theme: ThemeName,
    appearance: Appearance,
    size: u32,
    platform: Platform,
) -> RgbaImage {
    let bytes: &[u8] = match theme {
        ThemeName::System if appearance == Appearance::Dark => {
            include_bytes!("../assets/Presa/Segno/PNG/system-dark.png")
        }
        ThemeName::System => include_bytes!("../assets/Presa/Segno/PNG/system.png"),
        ThemeName::Dark => include_bytes!("../assets/Presa/Segno/PNG/dark.png"),
        ThemeName::SolarizedDark => include_bytes!("../assets/Presa/Segno/PNG/solarized-dark.png"),
        ThemeName::SolarizedLight => {
            include_bytes!("../assets/Presa/Segno/PNG/solarized-light.png")
        }
        ThemeName::Platinum => include_bytes!("../assets/Presa/Segno/PNG/platinum.png"),
        ThemeName::BrushedAluminum => {
            include_bytes!("../assets/Presa/Segno/PNG/brushed-aluminum.png")
        }
        ThemeName::BlackAndWhite => include_bytes!("../assets/Presa/Segno/PNG/black-and-white.png"),
        ThemeName::WhiteOnBlack => include_bytes!("../assets/Presa/Segno/PNG/white-on-black.png"),
        ThemeName::Amber => include_bytes!("../assets/Presa/Segno/PNG/amber.png"),
        ThemeName::PhosphorGreen => include_bytes!("../assets/Presa/Segno/PNG/phosphor-green.png"),
        ThemeName::Norton => include_bytes!("../assets/Presa/Segno/PNG/norton.png"),
        ThemeName::Dracula => include_bytes!("../assets/Presa/Segno/PNG/dracula.png"),
        ThemeName::Nord => include_bytes!("../assets/Presa/Segno/PNG/nord.png"),
        ThemeName::HotDogStand => include_bytes!("../assets/Presa/Segno/PNG/hot-dog-stand.png"),
    };
    let master = image::load_from_memory(bytes)
        .expect("embedded Segno PNG")
        .into_rgba8();
    if platform == Platform::Ios {
        return image::imageops::resize(&master, size, size, FilterType::Lanczos3);
    }
    let inset = size / 16;
    let side = size - inset * 2;
    let mut plate = image::imageops::resize(&master, side, side, FilterType::Lanczos3);
    let radius = side as f64 * 0.22;
    for (x, y, pixel) in plate.enumerate_pixels_mut() {
        let edge = |v: u32| {
            ((v as f64 + 0.5 - side as f64 / 2.).abs() - side as f64 / 2. + radius).max(0.)
        };
        pixel[3] = (255. * (radius + 0.5 - edge(x).hypot(edge(y))).clamp(0., 1.)).round() as u8;
    }
    let mut icon = RgbaImage::new(size, size);
    image::imageops::replace(&mut icon, &plate, inset.into(), inset.into());
    icon
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn segno_mark_and_dots_survive_every_theme() {
        for &theme in ThemeName::all() {
            let icon = render(theme, Appearance::Light, 100, Platform::Ios);
            assert!(icon.pixels().all(|p| p[3] == 255));
            for point in [(21, 53), (79, 47), (50, 50), (17, 79), (83, 21)] {
                assert_ne!(icon[point], icon[(0, 0)], "{theme:?} {point:?}");
            }
        }
        let dark = render(ThemeName::System, Appearance::Dark, 100, Platform::MacOs);
        assert_eq!(dark[(0, 0)][3], 0);
        assert_ne!(
            dark[(50, 50)],
            render(ThemeName::System, Appearance::Light, 100, Platform::MacOs)[(50, 50)]
        );
    }
}
