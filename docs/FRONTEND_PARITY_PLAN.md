# Textamp core and frontend parity review

This review covers the working tree based on `fe377d6`, including local changes. The four interfaces are the iPhone app, iPad app, Mac GUI and TUI. The Mac app also embeds the TUI, so terminal drawing and embedded image compositing need separate checks.

## Implementation and verification

The Rust core owns alphabet targets, view preferences, docked queue transitions and mobile visualization data. The iOS target builds without the terminal renderer and input dependencies. Mac Settings, Now Playing and the queue use the main application window. The Mac can display the graphical or text interface in that window.

The desktop command port preserves the order of playlist mutations and library changes while coalescing adjacent viewport updates. Mobile external searches validate the request and library before opening a result. Cached downloads use a library-scoped lookup. Offline Artist navigation opens the artist destination and retains its return path.

With a 50,000-album fixture, debug scroll projection went from 41.0 to 29.2 ms and a cover update went from 73.7 to 30.1 ms. The cover update hashed one image, down from 247. Neither operation rebuilt the column index. For 100 lookups among 5,000 downloads, elapsed time went from 14.65 to 0.43 ms. These figures measure projection and lookup work on the development machine.

The desktop-enabled library suite passed 658 tests with 10 opt-in cases skipped. The playback-switch case also passed separately with muted native output and the loopback catalog. It verified track playback identity, terminal keyboard navigation and the restored GUI columns. All 42 TUI parity tests, 38 album/lyric/radio/source integration tests and 38 mobile Rust tests passed. The standalone terminal folder fixture covered track details, Back, Settings and terminal restoration. The iPad simulator verified artist list size across relaunch, grid rotation, docked queue additions and switching the active visualization. The iPhone simulator verified that enqueue preserves the compact browse screen, Spectrum survives background and foreground transitions, and the touch index reaches a selectable Z track. Native Music search results, haptic strength and battery consumption require device checks.

The following sections preserve the original findings and acceptance criteria. Test results in the baseline table predate implementation.

## Evidence and test baseline

| Check run on macOS | Result | What it establishes |
|---|---:|---|
| `cargo test --test tui_desktop_parity` | 35 passed, 7 failed | Failures cover column overflow, Now Playing artist links, queue toggle, queue focus, queue tools and labels, keyboard traversal and alphabet focus. |
| `cargo test --features desktop-tests --lib desktop::frame_tests` | 75 passed, 6 failed | Failures cover narrow logo bounds, artist biography/grid width, column sizing, Settings dismissal, transport click routing and Up Next bounds. |
| `cargo test --features mobile --lib mobile::` | 33 passed, 2 failed | The alphabet fixture uses 270/271 as its boundary. A playlist artwork test repurposes an album column and assumes playlist row covers are enabled. |
| Two focused Rust regressions, named below | Both failed | A windowed TUI image overlaps a dialog. An offline artist detail assertion reads the previous album title. |
| `cargo test --test radio_lifecycle --test source_lifecycle --test album_details --test lyrics` | 38 passed | These provide working regression coverage for shared behavior worth preserving. |
| `cargo check -p textamp-ios --target aarch64-apple-ios-sim`, then simulator static library build | Passed | Rust builds for the real simulator target. Two macOS MTP members produce target-specific dead-code warnings. |
| Xcode Debug simulator `build-for-testing` | Failed | `ios/TextampTests/AppearanceTests.swift:15` subtracts the function `gutterWidth` from a number. The current API takes `hasAlphabet:`. The native tests could not run. |

The 17 Rust failures are observations across the selected suites. Some assertions encode superseded behavior. Each needs a fixture with an explicit starting state and an assertion on the user-visible outcome. The review did not exercise installed apps, a personal library, a physical player or an Apple Music handoff. Performance findings below come from call paths and algorithms. Timing and visual comparisons remain implementation tasks.

## Implementation order

Each numbered item has its own completion test. Items 1–5 can land individually. Finish the affected interaction tests before moving crate boundaries.

| First patch to assign | Scope | Dependency |
|---|---|---|
| Fix the Swift gutter test and run that test | Small, one XCTest | None |
| Repair artist-only grid bounds and test tile activation | Small, Rust projection plus a native fixture case | Swift test build for native verification |
| Connect mobile artwork sizing | Medium, Rust action through Swift layout | Working grid |
| Unify alphabet eligibility and jump targets | Medium, one pure calculation followed by one adapter at a time | Correct boundary fixtures |
| Complete Reset View, then align the docked queue | Two independent medium patches | Persisted preference fixture for reset, docked navigation fixture for queue |
| Fix offline artist details and text-mode image clipping | Two independent investigations | Each has a single failing test below |
| Separate renderer dependencies and optimize hot paths | Larger, incremental | Green focused behavior checks, measured baseline for optimization |

### 1. Restore native test compilation and correct stale fixtures

- In `ios/TextampTests/AppearanceTests.swift`, measure the table with an empty rail, with letters and after clearing the letters. Assert that the extra space belongs to the visible control, the hidden state recovers it and accessibility increment jumps to the requested section. Calling the method with a boolean fixes compilation but leaves the old equality assertion wrong.
- In `src/mobile/projection.rs`, exercise real album and playlist navigation. Check album detail tracks have no redundant covers, a playlist list starts with artwork off, and explicitly enabling artwork displays it. Test the index boundary with 127 and 128 items.
- In `tests/tui_desktop_parity.rs`, open the queue explicitly for tests about an open pane. Use a real enqueue for the launch/reveal test. Populate a long list before trying to focus its alphabet rail. In `src/desktop/frame_tests.rs`, run each of the six failures by its name, settle the frame, then inspect actual hit targets and bounds. For the transport test, click both blank background and an enabled playback control and assert their distinct effects. Preserve meaningful assertions about clipping, input ownership and dismissal.
- **Done when** the focused Rust cases distinguish fixture repairs from changes to shipping behavior, Xcode builds the tests, and the gutter test passes on an iPhone simulator. Then run the affected pane and grid cases on iPad.

### 2. Make mobile artist grids and artwork size work

- `src/mobile/projection.rs` computes `gridStart` using `app::view_options::grid_item` (artists and albums) but computes `gridEnd` using albums alone. `ios/Textamp/ColumnList.swift` needs both bounds. An artist-only column therefore takes the list path after Grid is selected.
- Use the same eligibility predicate on both ends. Handle pinned rows, trailing rows, filtering, and any non-tile rows between tile groups. Project the saved artwork size into `ios/Textamp/Models.swift`. Use it for grid geometry and list thumbnail/row sizing in `ColumnList.swift`. Wire the native View Options control through the existing size action. Keep option visibility, grouping and ordering in `src/app/view_options.rs`. Inspect the mobile option dispatcher in `src/mobile/commands.rs` before adding any action.
- **Done when** iPhone and wide iPad show multiple artist tiles, and tapping a tile opens that artist. Test first/last tile, a pinned All row, art off/on, min/max size, saved per-column preferences after relaunch, and the selected album after a grid resize. Verify Mac GUI and TUI still size both lists and grids. Use the existing iPad grid reflow test as the native starting point.

### 3. Give alphabet navigation one definition

- `src/app/state.rs::alphabet_strip_visible` only considers the Library root. `src/app/handlers/helpers/mod.rs::alphabet_target_index` explicitly excludes Folders and always searches the first column. The Mac GUI checks the raw row count in `src/desktop/views.rs`, uses its own 28-letter table and sends a selection through `src/desktop/engine.rs`. TUI has 29 buckets and pins scroll. Mobile builds sections from displayed rows in `src/mobile/projection.rs`. A shared numeric constant cannot reconcile these differences.
- Compute eligibility and section targets for the **displayed column** after filtering and sorting. Count list or grid items, independent of the number of visual grid rows. Return stable row identity and display position. Give Folders the same route. Preserve special leading rows outside title buckets. Define digit, punctuation and non-Latin handling once. Have all input methods scroll to the target while retaining the highlighted item, the open child and playback.
- **Done when** the rail appears at 128 eligible items, disappears at 127 after filtering, and reaches a non-Latin folder and an album several rows into a grid. Exercise ascending and descending order, a pinned row and a shuffled list. Tap, click and keyboard jumps must leave an open album detail intact. Verify the hidden rail leaves no vacant mobile gutter and a visible rail never covers a tile. Verify one haptic per changed section on a device.

### 4. Finish Reset View and align queue navigation

- **Reset.** The only production entry found is the Mac menu action in `src/desktop/menu_catalog.rs`. It goes through `ResetDesktopPanels` to `SettingsAction::ResetViewPreferences`. The latter clears column sizes, layout and playlist grouping, but misses persisted visual preferences including artwork rendering and hidden sidebar sections. Inventory `UiConfig`, per-library view settings, live columns and native scene storage. Use their normal defaults through one shared reset command exposed in the palette, TUI and mobile settings as well as the Mac menu. Keep native window geometry handling at its host. Update the reset scope in `README.md`.
- **Reset acceptance.** Seed two libraries with different view settings and a nondefault theme. Change layout, sort, grouping, artwork mode/visibility/size, compilation artist visibility and sidebar settings. Invoke Reset from each interface and relaunch. Compare with a fresh profile using that theme. Assert that library identity, credentials, queue, playback, history, downloaded media and audio settings survive. Include Recently Played’s default date order.
- **Queue.** `src/app/dispatch.rs::reveal_growing_queue` infers intent from queue length before and after a dispatch on macOS. `src/app/state.rs` initializes visibility from the target OS. Wide iPad independently starts `queueVisible` at true in `ios/Textamp/TextampApp.swift` and keeps its own History flag. Model docked pane state explicitly as closed, Next or History. Route user navigation and successful queue additions through shared transitions. Keep narrow-screen presentation in Swift. Specify the outcomes for replacement, undo and automatic radio refill as separate cases so incidental length changes cannot choose a pane.
- **Queue acceptance.** In Mac GUI, Mac TUI and wide iPad, start with the queue collapsed, enqueue from browse, check Next and its contents, switch to History, close it, then raise and dismiss Now Playing. Check browse focus, selected row and sidebar widths at each step. On iPhone and narrow iPad, adding from browse should preserve the current browsing screen. Rotate an iPad with a selected history entry. Run the pure terminal keyboard path as well.

### 5. Resolve two reproduced detail and rendering regressions

| Reproducer (`cargo test --features desktop-tests --lib <name>`) | Investigation and acceptance |
|---|---|
| `downloads_grouping_preserves_local_tracks_and_offline_details` | `src/app/downloads.rs::open_saved_details` opens an artist biography popup for the artist branch and leaves the prior album detail underneath. The test projects the underlying detail. Trace the actual topmost surface in each frontend. Distinguish the Artist destination from the explicit Biography command, then assert the visible artist, Back destination and zero network requests while offline. In `offline_artist`, scope both ID and name matching by source. Use two fixture libraries with colliding IDs and a compilation track whose artist differs from the album artist. |
| `view_options_preserves_images_and_occludes_their_covered_cells` | `src/text_mode/backend.rs` reports an image placement at (33,14), 44 cells wide, overlapping the dialog starting at (46,14). Trace the Kitty placement, clipping and VT compositor in `src/text_mode/vt.rs` and `vt.c`. Retain visible fragments outside the dialog, cover every intersecting cell, then restore art on dismissal. Test moving/resizing the dialog and an artwork completion while it is open. Check the embedded TUI and a pure-terminal render independently. |

### 6. Fix lost and stale commands at frontend boundaries

- The GUI engine uses a bounded 256-command channel. Several callbacks discard the result of `try_send`, including the playlist drop handler in `src/desktop/views.rs`. A saturated channel can lose a user mutation. Coalesce replaceable viewport/drag updates. Deliver discrete commands in order, preserving generation and target identity. Handle a disconnected engine explicitly. Avoid blocking the UI thread. **Test** a full channel, one album drop, repeated viewport updates and a library switch. The intended playlist receives the album exactly once or the UI reports failure.
- In `src/mobile/mod.rs`, concurrent external searches publish into a single pending destination without a request identity. A slow earlier lookup can replace a newer one. Reuse the existing generation/cancellation pattern and check identity when publishing. **Test** two searches completed in reverse order and a source switch before completion. Only the latest valid request may open Music. Keep the populated-query requirement and app-only link handling. A mocked URL opener proves which URL was sent. Verify the resulting search in the installed Music app separately.

### 7. Remove unreachable paths in small patches

| Finding | Disposition and verification |
|---|---|
| No in-tree waveform callers found for `WaveformCache::prune_expired` or `WaveformCache::prune_to_size` in `src/media/waveform.rs`. The active playlist warming call is for the artwork cache. | Check the public API and intended retention policy. Remove unused helpers if no contract requires them. If retention is required, wire one maintenance operation to the actual cache format and verify expiration/limits with a temporary cache. Keep active artwork eviction. |
| The iOS target warns about MTP `session::scan` and storage name/capacity/available fields. macOS uses them for device discovery. | Narrow conditional compilation around the Mac-specific discovery path. Check both targets and existing MTP protocol tests. Preserve mounted-volume syncing and shared scrobble parsing. |
| Four Finder `.DS_Store` files and a Python fixture `.pyc` are tracked. `.gitignore` already covers Finder files. | Untrack generated files without deleting working copies, ignore `__pycache__/`, and verify the fixture server still runs from source. Keep `tests/fixtures/desktop_catalog.py`. |
| `ios/build.sh` rejects any running process named `cargo`, even in unrelated repositories. | Scope the check to contention for this checkout’s target directory. Verify unrelated Cargo work can coexist and a build sharing this target observes the project’s serial build rule. |

A missing textual caller alone is insufficient evidence for deleting public, Serde-, FFI-, command- or feature-selected code. Check the default TUI, desktop and actual iOS target graphs. Keep meaningful tests of legacy persisted input.

### 8. Separate terminal input from the core

- `src/app/event.rs` imports Crossterm input types, `src/app/presentation.rs` uses Ratatui geometry, and `src/app/queue_pointer.rs` and `src/app/tui_navigation.rs` place host input semantics in the application layer. Mobile also reaches into `handlers::key_input` for view-option operations. The iOS crate enables mobile on a library that unconditionally compiles terminal modules and dependencies.
- First extract only the semantic operations needed by both callers. Make a mouse, key, touch or native command produce the same existing action. Move terminal coordinate conversion and key decoding to the TUI adapter. Keep focus rings, animation, native menus, responsive breakpoints and terminal cell rounding local. Keep radio eligibility, source identity, playlist mutations and queue order in Rust.
- A small first extraction is applying a View Options choice. The mobile binding independently dispatches sort, direction, grouping and artwork into terminal key-handler helpers. Put that operation next to `view_options::choices`. A second is the repeated mapping from filtered display positions to underlying indices in the catalog and folder projections. Test a filtered list with duplicate titles and distinct item keys. Introduce typed mobile column fields for grid bounds and size as they change so a Rust-to-Swift decoding test can catch missing fields.
- Next make terminal rendering an optional dependency enabled by the CLI and Mac embedded TUI. The iOS bridge should consume the shared session and artwork utilities. Preserve the `textamp_character_art` FFI entry and its encodings when separating image rendering dependencies. Avoid introducing a provider trait or splitting crates without another concrete consumer.
- **Done when** a default terminal build works, Mac can switch GUI/TUI during playback, and the simulator-target core builds with the intended dependency graph. Inspect `cargo tree -e features -p textamp-ios --target aarch64-apple-ios-sim`. Re-run the shared source, radio, lyric and album tests, plus the native character-art case. Land input migration and Cargo changes separately.

### 9. Measure the hot paths before changing concurrency

| Path | Measurement and change if confirmed |
|---|---|
| `src/mobile/projection.rs::model` scans all displayed items for alphabet sections and grid ends on a dirty projection, even when projecting a small row window. Artwork revision changes invalidate the artwork ID table. | Count rows visited, images rehashed, snapshot bytes and time for one scroll, cover arrival, filter and source switch in a 50,000-album fixture. Cache section/tile indexes by column identity, contents, order and filter. Invalidate only changed artwork. Preserve the existing cheap playback-position update. |
| `src/services/downloads/mod.rs::Store::find` scans all downloads by origin and track key. `src/app/downloads.rs` calls it while projecting available row commands. | Compare work for 100 visible rows with 100 and 5,000 downloads. Use the existing stable ID when the source library is known. If a secondary lookup is needed, test index rebuild after load, download and removal and test colliding provider keys. |
| `src/app/dispatch.rs::restore_column_artwork` revisits open columns as follow-up actions run. | Count walks and requests during enqueue, an artwork completion and a column change. Reconcile once per relevant state change if repeated walks are observed. Keep independent cache reads bounded and publish covers as each becomes ready. |

The Navidrome catalog already concurrently fetches independent datasets, pages requests in order, and warms playlists and artwork concurrently. Folder scans and WebDAV sync also already use bounded parallelism. Preserve ordering for mutations, transfer receipts and scrobble acknowledgments. Compare the same fixture before and after each change and record elapsed time and work counts. Leave an unconfirmed optimization out of the patch.

## Four-interface acceptance matrix

Use one loopback catalog and the same scripted user intentions. Check the selected item, visible destination, available actions, enabled state and resulting domain state on each interface. Source capability and the current library's contents determine availability.

Keep this comparison inexpensive. Start from the existing command definitions in `src/app/command_catalog.rs` and menu coverage test in `src/desktop/commands.rs`. For each basic action, record its stable command identity, required source capability and actual entry point on each interface. Mark a gap when a reducer exists but the user cannot reach it. Test availability against a fixture with the capability, one without it and a stale selection after switching libraries. Use zero, one and many selected tracks for selection-dependent commands. Compare results across frontends without maintaining a second command registry.

| Feature | Mac GUI and TUI | iPhone and iPad |
|---|---|---|
| Library, playlists and collections | Run list/grid, sort, filter, artist-scoped compilations, album/detail preview, Back, Reset View and a long Folders jump in both renderers. Verify delayed preview after arrowing and identity after filtering. | Run the same destinations on phone, regular-width iPad and narrow iPad. Include grid size, art defaults, full-width list without index, and Add to Playlist through touch. |
| Queue, history and playback | Operate Next, History, clear, undo, play-next, seek, lyrics and transport through keyboard and pointer. A disabled command has consistent appearance and behavior. | Exercise the same actions with compact navigation and the iPad dock. Reordering or switching panes preserves playback. Check lyrics and waveform on real playback through fixture audio. |
| Discovery, search and sources | Compare palette, native menu where applicable, sidebar and context menu actions. Check station eligibility at 19/20 distinct eligible album artists, after a scan and after switching libraries. Use Navidrome and folder/WebDAV fixtures. | Assert the same station IDs and action results. Cover downloads, offline details, cache refresh, unavailable similarity, configured analysis and switching source with a request in flight. |
| Editing and library maintenance | Add a track and album to a playlist, reorder, remove and undo where supported. Check rating/favorite changes, downloaded membership and play history after refresh. Use a duplicate title in two libraries and verify which record changes. | Repeat via touch and iPad keyboard. Check the same edited playlist from the GUI or TUI against the same fixture. Validate scrobble import with a simulated device log and read back Recently Played in each frontend that opens that library. |
| Appearance and navigation | Capture GUI and embedded TUI side by side in light, dark, brushed aluminum and a high-contrast theme. Compare header baselines within renderer precision, pane order and widths, empty queue border, button state, selection contrast, list banding only on listings and artwork clipping. Tab/Shift-Tab cycles panes. Arrows and Enter operate every enabled control, including Back and the right rail. Also test a narrow pure terminal. | Check the shared palettes, banding, controls and selected-item visibility at two widths and with larger type. iPad sidebars follow docked behavior at regular width. Verify compact presentation after resizing, Reduce Motion and accessibility of the alphabet control. |
| Host-specific features | The Mac mini-player and MTP transport need a native host. Keep terminal access to the underlying playback and queue operations. | Mobile originally exposed only the playback waveform. Verify the native selector for the shared analysis modes, audio continuity, foreground/background transitions and physical-device power use. Record physical-device sync separately by available transport and OS permissions. |

Use `tests/fixtures/desktop_ui_server.py`, isolated XDG paths and dummy audio for automated desktop runs. Use a simulator fixture for Swift. Existing native cases include `testTabletLibraryPanes`, `testTabletAlbumGridReflowsAndKeepsAlbumsTappable` and `testLongTrackListIndex`. Build the simulator library through `ios/build.sh simulator Debug`, then run Xcode's `test` with a chosen simulator destination and `-only-testing:` for the affected class or method. Run Cargo commands sequentially and use the existing development target. For each patch, record the failing scenario, the focused command and its result. Reserve the four-interface walkthrough for changes to shared behavior and the final integration pass.
