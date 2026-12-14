# Presa icons

The selected design is [Segno](../Presa/Segno). The SVG files contain the editable shapes. Each opaque 1024-pixel PNG is a theme master. System has separate light and dark masters.

The desktop app uses these PNGs to render the Dock and Finder icons. On macOS, run `cargo run --example app_icons` to export the iPhone and iPad catalogs, macOS ICNS and inset PNG files. Android uses the corresponding adaptive resources from the Segno platform archive. Keep launcher aliases and icon names synchronized with [Themes.json](../Presa/Themes.json).

The shared, tintable wordmark is [presa_clean.ansi](../artwork/presa_clean.ansi). The terminal also has a [compact wordmark](../../simplelogo.txt).
