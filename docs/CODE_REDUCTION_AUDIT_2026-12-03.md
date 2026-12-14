# Presa code reduction audit, December 3, 2026

The working tree contained 199,411 lines of first-party code when this audit began. It now contains 196,826, a net reduction of 2,585 lines (1.30%). A 25% reduction would require removing 49,853 lines. That leaves 47,268 lines beyond the changes verified here.

## What was measured

Both measurements used the same filesystem inventory, including uncommitted work, tests, examples, native clients and build scripts. The count uses physical lines in Rust, Swift, Kotlin, Gradle Kotlin, Objective-C, headers, shell, Python and batch files. It excludes vendored dependencies, ignored build output, lockfiles, documentation, assets and schemas.

A second pass looked for repeated runs of at least 12 consecutive source lines after trimming whitespace and skipping blank lines and lines beginning with `//` or `# `. It flagged 1,838 repeated lines before the changes and 1,302 afterward. This measurement misses equivalent logic written differently. Some flagged blocks are independent test fixtures or platform interface implementations.

The retired Plex OpenAPI schema accounted for another 30,969 lines and 1,279,206 bytes. A repository reference search found no consumer. The old assistant guidance also described a Plex module and search tabs. It now points to the current project instructions. Both removals are outside the application-code figure.

## Findings and fixes

| Area | Finding | Implemented change |
| --- | --- | --- |
| Library navigation | A retired right-hand panel still participated in input handling, state snapshots and selection logic after Miller columns replaced it. Artist, genre and playlist handlers also had separate versions of the same navigation decisions. | Removed the obsolete state and branches. Clicks, Enter and moving an existing selection now use a common destination calculation. Keyboard focus and playback actions retain their own semantics. |
| Inline filtering | Confirming an empty or pending search could open an unrelated row. The terminal keyboard and action dispatcher each implemented confirmation independently. | Both use one operation that verifies the filter, its column and its selected result before drilling. An empty or pending query stays editable. |
| Search and queue | Queueing from ranked search results could append tracks in a different order from their display. An invalid selection could resolve to an unrelated entry. | Search projection and activation share row resolution. Track tails follow display order. The TUI constructs labels and clickable artist regions for the visible rows. |
| Folder queueing | Queue code duplicated traversal and could act on partially resolved folder metadata. | Resolve the selection before modifying the queue and use a single lookup map when the catalog index is unavailable. |
| Waveforms and spectrograms | Requesting a spectrogram after waveform-only analysis started could leave the spectrogram waiting indefinitely. The analyses also duplicated disk-cache handling. | Each request gets a completion. Both analyses reuse available playback media and use the same atomic cache writer and scoped lookup rules. Invalid records can regenerate without a reader unlinking a newer writer's file. |
| Navidrome albums | A previously cached empty split-album listing could stay empty even though the server advertised tracks. | During recovery, query for tracks belonging to the actual album ID and validate completeness. Explicit artist refresh retains its separate server-authoritative behavior. |
| Terminal scrolling | Folder and catalog scrollbars duplicated hit testing. A stale offset after shrinking the list could move the thumb past the track. A zero-width bordered viewport could also underflow. | Unified the list scrollbar paths, clamped the thumb to its track, and guarded empty drawing areas. |
| Development checks | Several fixtures still targeted the palette-based View Options, whole-row artwork scrolling, retired native APIs or earlier radio eligibility rules. A catalog example failed to compile. | Exercised the dedicated window, line scrolling, current eligibility and restart flows through their actual entry points. Updated the catalog probe and made the audio smoke example report a failed resume. |

## Verification

| Check | Result |
| --- | --- |
| Default Rust suite, including integration tests and doctests | 937 passed, 12 ignored |
| Desktop-enabled library tests | 689 passed, 11 ignored |
| Mobile Rust session and projection tests, compiled without terminal UI | 48 passed, 1 ignored |
| Mac development bundle | Built and passed signature verification |
| iOS and iPadOS simulator target | Debug app built with its Rust core |
| Android ARM64 | Debug APK built with its Rust core. Gradle reused the passing results for 10 JVM tests. |
| Static checks | Rust formatting and Git diff whitespace checks passed. Scoped Clippy completed with 16 warnings, including control-flow simplifications, function argument counts and type complexity. |

The Rust configurations share tests, so the counts above overlap. Checks ran with isolated profiles. Physical-device playback, removable players and live external services were outside this verification. There was no installation.

## Remaining reduction opportunities

1. **Desktop command routing.** The desktop engine still interprets browser targets and manages focus around shared actions. Compare keyboard, pointer and command-palette activation for grouped downloads, playlists and stale targets before moving more dispatch into the core. An existing regression test caught a difference between opening a downloaded album and opening a playlist group during this audit.
2. **Terminal layout and input.** The large rendering and mouse-input modules still contain related calculations for row bounds, hit regions and scroll offsets. Consolidate one pane at a time using the geometry recorded at render time. Exercise filtered lists, partially visible artwork and resize while dragging.
3. **Mobile and desktop projections.** The mobile projection and desktop views expose overlapping library and playback data. Check for identical domain decisions with matched fixture IDs. Keep the per-host layout, access controls, native callbacks and incremental update contracts covered when extracting common code.
4. **Fixtures.** Some of the largest exact duplicates are test setup for similar Navidrome and AudioMuse sessions. Consolidation is worthwhile where the source identity, capabilities, expected calls and failure behavior really match.

These are candidates for redesign and measurement. The audit did not identify another 47,268 lines as safely removable. There is no evidence for a bug-free claim.
