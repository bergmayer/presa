# Textamp audit and implementation handoff

Reviewed the working tree based on `fe377d6` on November 28, 2026, including uncommitted changes. The first implementation should address offline downloads. Two successful installs from independent store handles left both audio files on disk and only one entry in the index.

## Implementation and verification

The download store serializes mutations across processes and keeps failed removals available for retry. Listening history writes, clears and reloads use an ordered worker. Saved plays carry library identity, and replay from another server folder requires membership in the current catalog. The player importer migrates legacy receipts to bounded segments and preserves pending submissions across reconnects.

Folder radio retains observed album credits per library. A directory scan removes observations only where enumeration proves the source path disappeared. Station headers and commands use the catalog eligibility result. Desktop artwork requests carry visible source indices and row keys. Terminal alphabet destinations are cached by column ordering and active filter. The iPad queue uses compact rows and a common dock transition, and an empty iPhone History displays its status. The mobile bridge skips idle serialization, patches changed rows, retains unchanged queue and history sections, and can reissue a full model after a decoding failure.

**Regression evidence**

- The download, history, player-sync, radio, source-cache and desktop/terminal interaction fixtures passed. Fixtures cover independent download handles, a retry after a failed delete, cross-folder history, a legacy receipt larger than 32 MiB, a repeated sync, and a confirmed deletion below the folder scan boundary's parent.
- The first-connection and queue interaction tests passed on the iPhone 18 Pro simulator. The 13-inch iPad Pro simulator passed the tablet pane test in both orientations. The portrait screenshot shows the complete title “A Track 1.02” with both docks open.
- The 50,000-album development fixture encoded a single changed artwork row in 1,192 bytes, compared with 354,306 bytes for the whole snapshot. Rust still projects the model before computing the difference. This measurement covers the bridge payload, not frame time.

Physical-device interruption, the 11-inch iPad layout, accessibility settings and frame pacing remain manual acceptance checks. The sections below preserve the original observations and acceptance criteria.

## Implementation order

| Order | Change | First acceptance check |
| --- | --- | --- |
| 1 | Recoverable download transactions | Two writers install different tracks. Both survive reopening. |
| 2 | Play history persistence and library identity | A transient write failure recovers once. A track from a sibling music folder cannot play through the wrong library. |
| 3 | Scrobble receipt storage | A large import survives disconnects and can be read on the next sync. |
| 4 | Folder radio evidence and station eligibility | A metadata-only scan preserves known WebDAV albums. Sparse libraries expose the same station choices at each entry point. |
| 5 | Desktop artwork and alphabet navigation | Scrolling requests covers for visible filtered results and performs work proportional to the viewport. |
| 6 | Mobile queue layout and navigation | A short track title fits in the iPad portrait queue. The queue opens and closes smoothly from either rail button. |
| 7 | Mobile idle traffic and snapshot size | An empty drain sends zero bytes. Receiving one cover leaves unrelated rows intact. |

Each numbered finding below can ship independently unless a dependency is stated. Keep core fixes in Rust and use frontend tests to verify that each presentation exposes the result.

## Persistence and library scope

### 1. Concurrent downloads can disappear from the index

**Reproduced.** Load two `Store` handles from the same empty directory. Install A with the first handle and B with the second. Both operations return success. Reopening finds one index entry and two audio directories. Atomic rename protects the JSON file from partial writes. Each writer still publishes its own earlier snapshot. The standalone terminal and Mac app can share this store. A separate failure occurs on deletion. Remove and Clear commit the index before removing audio. If removal fails or the process exits between those steps, a later Clear has lost the ID it needs to retry. The existing partial-clear test checks that other entries are removed but stops before retrying the failed one. [Store load and mutations](../src/services/downloads/mod.rs#L40) · [Application commands](../src/app/downloads.rs#L293) · [Partial-clear fixture](../src/services/downloads/mod.rs#L247)

**Implement.** Give each store directory one interprocess mutation lock. Under the lock, read the current durable index, apply the requested mutation, commit it and return the committed state to the actor. Stage transfers outside that lock. Persist pending deletion IDs or move owned audio to a recoverable staging directory. A failed deletion must remain addressable after restart. Restrict recovery to validated Textamp-owned paths.

**Accept.** Exercise two independently opened stores with interleaved install/install, install/remove and duplicate installs. Verify index entries and actual audio bytes after reopening. Induce a failed removal, restore access, retry and check disk usage. Preserve unrelated files, source audio and existing index compatibility.

### 2. A local history write blocks the event loop and a failure loses the play

**Source-traced.** The playback tick sets `play_recorded` before calling a synchronous function that locks a file, reads the history, serializes it, calls `sync_all` and replaces it. If saving fails, the flag suppresses another attempt for that play. The same flag also controls previous-track behavior. Clearing history performs synchronous persistence on the action path. An MP3 import can contend for the same file lock. [Playback tick](../src/app/handlers/events.rs#L440) · [History store](../src/app/listening_history.rs#L37) · [Queue navigation](../src/app/queue_edit.rs#L157) · [Clear History](../src/app/handlers/dispatch_queue.rs#L246)

**Implement.** Separate “playback began” from “this history entry was saved.” Generate one play ID and timestamp at first progress. Queue ordered local write and clear operations off the application event loop. Keep the file lock and atomic replacement. Retry transient failures with the same ID and bounded backoff. An older completion must never restore rows after a later Clear.

**Accept.** Hold the lock in a fixture while navigating and pausing. Input must continue. Fail the first save, release the failure, finish the track and reopen. Verify exactly one entry and its original timestamp. Cover Clear during a pending save, the next play of the same song, and Previous before and after the save settles.

### 3. History resolves at account scope while browsing operates at music-folder scope

**Reproduced.** With folder B active on a Navidrome account and a history track from folder A absent from B's catalog, `Play::resolve` returned the saved track. The resolver compares account IDs. The active library key includes the selected music folder. Playback accepts the account and uses the saved song ID. Mobile history also projects labels without an availability field and exposes Play and Details for unavailable entries. [Library selection](../src/app/sources/navidrome.rs#L784) · [History resolver](../src/app/listening_history.rs#L69) · [History command](../src/app/handlers/dispatch_queue.rs#L221) · [Mobile rows](../ios/Textamp/PlaybackScreens.swift#L721)

**Implement.** Keep history chronological across libraries. Store the canonical library key on new entries, including player imports. Resolve actions by current catalog membership when the saved scope differs or is missing. Account-wide and single-folder selections should continue to recognize valid tracks. Reuse the resolver for Play, Play Next and Details in each frontend. Distinguish a loading catalog from a known missing track. Use indexed membership for legacy rows.

**Accept.** Use one account with disjoint folders A and B, a server-wide selection and two identically named tracks with different IDs. Check saved plays, device imports, older JSON, local folders and unavailable entries. A foreign row may remain visible. Its actions must never play the wrong song.

### 4. The scrobble receipt file can outgrow its own reader

**Reproduced on a temporary mounted player with a loopback Navidrome server.** A valid 33,554,382-byte receipt map was readable. Importing one play succeeded and Textamp wrote 33,554,575 bytes. The very next sync failed with “The player sync index is too large.” The fixture placed the initial file 50 bytes below the limit to exercise the boundary.

Every newly matched listen rewrites the entire receipt map. A server submission rewrites it before the request and again after confirmation. The writer has no corresponding size limit. The importer and MTP snapshot both reject reads over 32 MiB. Starting from empty, importing N new server plays writes 2N whole maps, with cumulative bytes growing quadratically for similarly sized records. The next sync can fail on a receipt file the previous run successfully wrote. Unmatched entries also rescan the manifest and can repeat catalog lookups on subsequent syncs. [Import and receipt lookup](../src/services/player_sync/scrobbles.rs#L128) · [Receipt publication](../src/services/player_sync/scrobbles.rs#L255) · [MTP snapshot](../src/services/player_sync/mtp/session.rs#L377) · [MTP replacement](../src/services/player_sync/mtp/session.rs#L538)

**Implement.** Introduce versioned, bounded receipt segments for mounted and MTP targets. Keep already-confirmed segments immutable. Preserve a durable record of intent before each remote submission. On migration, read valid oversized legacy files incrementally and publish the new index only after all segments are durable. Preserve source and folder keys, legacy deduplication and ambiguous submissions. Build an index of managed listening tags once per import. Cache verified nonmatches only with a catalog revision that permits rechecking after a refresh.

**Accept.** Import from internal storage and SD card using a temporary mount and fake MTP transport. Test an oversized valid legacy map, a duplicate log on two stores, unrelated audiobooks, two libraries, same-title editions and interrupted migration. Drop the connection immediately before a request, after remote acceptance and before local confirmation. Verify pending records stay distinguishable, confirmed plays are never resubmitted and a stable second sync copies zero audio. Measure bytes written and lookup counts as the log doubles. No automatic resubmission after an ambiguous server response.

## Library discovery

### 5. A folder scan can erase radio eligibility learned during playback

**Source-traced.** Playing a tagged folder track records the album in memory. A WebDAV tree scan reads directory structure, samples no audio tags, and returns `Some` with an empty radio catalog. The completion handler replaces the active catalog with the scan result and recomputes the stations. Even a successful scan can therefore take a library from 20 known album artists to zero. Local scans randomly sample one file per enumerated directory. A directory containing a mix of tagged and untagged files can change the eligibility result without any library changes. [Folder scan](../src/library/tree.rs#L43) · [Playback observation](../src/app/sources/files.rs#L205) · [Cached scan result](../src/app/sources/cache.rs#L375) · [Replacement](../src/app/handlers/dispatch_settings.rs#L375)

**Implement.** Persist observed albums per library with their source paths. Represent the difference between an uninspected branch and a confirmed removal. Merge observations made during scans. Invalidate deleted or changed paths only where enumeration establishes that fact. Reuse cached tags or sample local files deterministically. Preserve WebDAV metadata-only scanning and the existing tree depth and concurrency bounds.

**Accept.** Start with 20 tagged albums by distinct artists, refresh, reopen and verify the same station IDs. Add a twentieth album while a scan is running. Remove one known album and confirm eligibility drops when deletion is established. Count remote audio GETs during the WebDAV scan and require zero. Include a partially tagged local directory and a deep branch.

### 6. An artist header can offer a station that the library cannot run

**Reproduced.** In a Navidrome fixture with zero eligible albums, the shared header controls included Artist Mix. The station browser checks library eligibility. The header checks provider support and online state. The eventual radio request applies a distinct-artist check, so the routes disagree before playback. [Header controls](../src/app/column_controls.rs#L29) · [Station browser](../src/app/sources/navidrome/radio.rs#L31) · [Request validation](../src/app/sources/navidrome/radio.rs#L338)

**Implement.** Use the same shared, cheap eligibility decision for the header, chooser, palette, shortcut and station browser. Reuse the cached catalog result for a definitely sparse library. When a selected seed needs provider recommendations, validate the actual candidate pool before replacing the current queue. Keep the final one-track-per-album check for refills.

**Accept.** Compare emitted actions and available controls at 19 and 20 distinct playable album artists across all four interfaces. Include a sufficiently large library with a sparse seed result, an unavailable recommendation provider and a refresh that changes eligibility. Failed station starts must preserve current playback.

## Browsing and performance

### 7. Mac artwork scrolling rebuilds every column and skips filtered viewport requests

**Measured and source-traced.** A viewport message calls `browser::columns(state)` just to validate one column identity. That rebuilds rows, actions and alphabet sections for the browser. In a development fixture with 25,000 artists, that projection alone took **8.50 ms median and 10.41 ms p95** across 15 samples. The GUI decoration returns before sending a viewport if filter results exist. The shared desktop tick can request artwork near the selection, which need not be in the portion the user scrolled to. [Viewport sender](../src/desktop/views.rs#L299) · [Actor](../src/desktop/engine.rs#L979) · [Column projection](../src/desktop/browser.rs#L467) · [Tick fallback](../src/app/handlers/events.rs#L671)

**Implement.** Validate generation, column ancestry and content revision without projecting rows. Translate the visible display range to underlying row identities through the existing filter mapping. Send a bounded visible batch and reuse indexed track lookup instead of walking the column's tracks for each visible track. Preserve header offsets, grid rows and deferred inspection. Keep discrete input ordered when coalescing viewport changes.

**Accept.** Filter a large grid to sparse, noncontiguous matches. Scroll several screens without clicking or changing the selected album. Verify visible keys are requested, unrelated keys are excluded and the detail pane and selection stay put. Exercise an obsolete viewport after reordering or switching libraries. Record zero full-column projections for a viewport-only update. [Existing measurement fixture](../src/desktop/responsiveness_tests.rs#L27)

### 8. TUI redraws regenerate the entire alphabet index

**Source-traced.** Each visible rail render calls `sections`, which checks the 128-row threshold and then visits every eligible displayed row to rebuild at most 29 destinations. Redrawing an unchanged list for playback repeats that work. The native mobile projection already distinguishes changes to content/order from scroll and artwork updates. [TUI draw](../src/ui/app.rs#L1918) · [Shared alphabet logic](../src/app/alphabet.rs#L38) · [Mobile comparison fixture](../src/mobile/projection.rs#L2417)

**Implement.** Cache owned section destinations by library, column contents, order and filter revision. Keep a single implementation of eligibility and bucket calculation. Consume the same ordered sections for rendering, hit testing and keyboard navigation. Keep second-letter navigation and scroll anchoring intact.

**Accept.** Count row visits across 100 redraws of a 50,000-row list. After the first draw, an unchanged rail should perform zero catalog-wide index walks. Rebuild on sort, filter, library or content changes. Test 127/128 eligible rows, folders, special leading rows, duplicate labels, non-Latin names and list/grid input in terminal and windowed text mode.

## Native mobile interface

### 9. The iPad queue loses label width and opens through a different animation path

**Visually observed and source-traced.** In the saved portrait fixture, even “A Track 1.02” truncates. The expanded dock can be 215 points wide including a 52-point rail. The remaining list has native insets, a 44-point Play button and a 10-point gap before the text. Tapping an active rail button closes through the animated dock binding. Tapping an inactive Next or History button opens through the history binding, bypassing the grid width transition. Also, an empty History shows a status only when docked, leaving the iPhone History tab blank. [iPad geometry and bindings](../ios/Textamp/TextampApp.swift#L196) · [Queue rows](../ios/Textamp/PlaybackScreens.swift#L721) · [Rail actions](../ios/Textamp/PlaybackScreens.swift#L857)

**Implement.** Apply a compact plain list style with explicit insets to docked rows and reserve the remaining width for the labels. Keep independently operable Play and Details targets. Route opening, switching and closing through one dock transition that handles both the requested tab and resulting width. Switching tabs in an open dock should leave the grid geometry alone. Show the same brief empty History status on the phone.

**Accept.** With both docks open, verify the full fixture title fits on 11- and 13-inch iPads in portrait at default text size. Check long titles, Dynamic Type, VoiceOver, landscape and narrow multitasking. Open Next, switch to History, close, then reopen from History while a grid is visible. Check selection, grid anchor and Reduce Motion. Verify empty and populated History on iPhone. [Existing iPad interaction fixture](../ios/TextampUITests/LibraryFlowTests.swift#L16)

### 10. The mobile bridge serializes empty updates and resends unrelated data

**Measured and source-traced.** The foreground timer drains every 80 ms. An empty Rust drain still constructs a nine-field JSON object, encodes it, copies it across the bridge and decodes it in Swift before the no-change check. For active browsing, the generated 50,000-album fixture projected **354,307 bytes on scroll** and **354,306 bytes for one cover update**. Those operations performed zero alphabet-index visits. They took 12.74 ms and 12.40 ms respectively to build the Rust projection, before Swift decoding or drawing. Full snapshots also materialize queue and history rows. [Rust drain](../src/mobile/mod.rs#L126) · [FFI encoding](../ios/core/src/lib.rs#L93) · [Swift polling](../ios/Textamp/CoreBridge.swift#L89) · [Projection](../src/mobile/projection.rs#L846)

**Implement in two steps.** First return an empty FFI buffer when every update field is absent. Preserve errors, outgoing URLs, positions and search epochs even when no model exists. Then instrument encoded bytes and decoding cost by section. Publish a versioned artwork or column update for ordinary cover arrivals and send queue/history only when their contents change. Keep a full snapshot for startup, source switches and resynchronization.

**Accept.** An idle poll produces zero serialized bytes and zero Swift decodes. A fresh cover updates the visible cell without resending the queue or resetting scroll. Verify missing versus explicitly cleared fields, duplicate queue entries, stale updates after a source switch, background playback and return to foreground. Measure in the same build profile. Treat the figures above as projection measurements, not frame times or battery measurements.

## Small cleanup

`WaveformCache::total_size` has no in-tree caller. A search of source, tests, native bridges, packaging and documentation found only its definition. It is a public Rust method. Check the package's API compatibility policy before removing it or including its removal in a release. There is no need to add a caller or a test just to retain this method. [Definition](../src/media/waveform.rs#L427)

## Verification and delivery

Use the existing Cargo runner for isolated data, cache, state and configuration. Run Cargo jobs sequentially. Use loopback providers, temporary storage and dummy audio. For behavior changes, add the failing acceptance case first and exercise the frontend that exposes it.

| Area | Starting point |
| --- | --- |
| Downloads and history | `cargo test --lib services::downloads`, `cargo test --lib listening_history`, then targeted queue-edit and history action fixtures |
| Player imports | `cargo test --test player_sync` plus the fake MTP recovery tests in the player-sync service |
| Radio | `cargo test --test folder_radio --test radio_lifecycle --test artist_radio_header` plus a scan completion racing a playback observation |
| Desktop browsing | `cargo test --test tui_desktop_parity` and the affected `cargo test --features desktop-tests --lib <filter>` interaction |
| Projection measurements | `cargo test --features desktop-tests --lib large_catalog_responsiveness -- --ignored --nocapture` and `cargo test --features mobile --lib profile_mobile_album_projection -- --ignored --nocapture` |
| Native mobile | Run the queue and tablet pane cases in `LibraryFlowTests` against the loopback fixture. Inspect readable text and hit targets as well as the accessibility tree. |

The audit exercised 18 player-sync integration tests, 42 TUI interaction tests and six focused Mac tests covering grid navigation, filter clearing, queue focus, mode switching and viewport command ordering. All 66 passed. Separate diagnostic fixtures reproduced the lost download update, cross-folder history resolution, sparse artist-header control and receipt-size failure. The desktop and mobile measurements above used generated catalogs in the development profile.

The 13-inch iPad Pro simulator passed the tablet pane navigation test. The iPhone 18 Pro simulator passed the queue-header test with a saved library. On the first run with an empty profile, the connection record was saved, but the setup helper timed out waiting for the library row or Albums button after Connect. The test reached the queue on relaunch. This leaves first-run navigation unverified. Give first-time setup its own regression test that captures the visible screen and accessibility hierarchy immediately after saving, then checks that the user can reach the library without relaunching. Keep the queue-controls test independently runnable using an already configured fixture. [Fixture connection helper](../ios/TextampUITests/LibraryFlowTests.swift#L3029) · [Queue interaction test](../ios/TextampUITests/LibraryFlowTests.swift#L293)

Existing screenshots cover four Mac themes and three iPad layouts. Physical MTP disconnects, live server behavior, physical-device frame pacing, assistive technology and energy consumption still require validation for changes that affect them.
