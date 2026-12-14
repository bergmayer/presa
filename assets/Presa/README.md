# Presa

Open [Preview.png](Preview.png) to compare **Four dots** (※), **Dotted S** (·S·) and **Segno** (𝄋). Each design has the same set of themes. The first three banners in the preview show sample colors. You can use any design with any palette.

## Terminal art

Run these commands from this folder in a UTF-8 terminal with truecolor support.

```sh
cat "Four dots/ANSI/solarized-dark.ansi"
cat "Dotted S/ANSI/dracula.ansi"
cat "Segno/ANSI/amber.ansi"
cat "Compact ANSI/nord.ansi"
```

The full banners use 79 columns and 10 lines. The compact wordmark uses 31 columns and 4 lines. The files contain literal ANSI foreground and background sequences, Unicode block characters and a reset at the end of each line. The PNG preview was rendered from the saved terminal art.

Each design includes two additional files in its ANSI folder.

- **tintable.ansi** uses grayscale on black for the Presa logo renderer, which maps intensity to the current theme.
- **Presa-DOS.ans** uses CP437 block characters, classic ANSI colors and CRLF. Open it in a DOS ANSI viewer or run `iconv -f CP437 -t UTF-8 "Segno/ANSI/Presa-DOS.ans"` in a modern terminal.

## Icons

Each design includes editable SVGs and opaque 1024 × 1024 PNGs. The filenames use the app's theme keys. The System theme has light and dark artwork. Northern uses the key `nord`. [Themes.json](Themes.json) lists colors and resource names.

Each **Platform icons.zip** holds a complete set for one design. Choose one design when integrating, as all three use the same platform resource names.

- **iOS** contains the primary AppIcon set, 13 alternate sets with iPhone and iPad sizes, and IconAssets.xcconfig. The names match the existing theme switcher. Merge only the app icon sets into the app's asset catalog and keep unrelated assets.
- **Android** contains adaptive layers, backgrounds and five legacy launcher densities, including System night resources. The presa resource names match the existing launcher aliases.
- **macOS** contains one multi-resolution ICNS file per appearance.

Presa uses **Segno**. Four dots and Dotted S remain here for reference. See the [icon export instructions](../icons/README.md).
