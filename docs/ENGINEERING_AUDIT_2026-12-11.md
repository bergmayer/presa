# Presa engineering audit and implementation handoff

December 11, 2026 · Working tree based on `2ebb485` · Shared Rust core, terminal, desktop, iOS, iPadOS and Android

## Architectural Verdict

Presa shares most behavior through a single Rust application state, typed actions and source-specific effects. The main correctness problems arise when a successful transport or file operation is taken as proof that a usable result exists, and when several fields or UI strings jointly determine the next action. Move the decisions about completeness, validity and recovery into small functions that take plain data, leaving request ownership and I/O with the existing workers.

## Priorities and evidence

| Order | Work | Evidence | Consequence |
| --- | --- | --- | --- |
| P0 | [A. Catalog completeness](#a-catalog-completeness) | Loopback refresh | A usable saved catalog became empty without an error |
| P0 | [B. Album recovery](#b-album-recovery) | Loopback album fetch | A valid saved track list was overwritten |
| P0 | [C. WebDAV errors](#c-webdav-errors) | Loopback provider calls | Access denial looked like an empty folder. Downstream sync risk needs a fixture |
| P1 | [D. Publication](#d-publication) and [E. Cancellation](#e-cancellation) | Controlled store invalidation and normal Settings dispatch | Unnecessary second refresh or navigation waiting indefinitely |
| P1 | [F. Analysis scope](#f-analysis-scope) | Constructed preview and real cache load | Partial analysis stayed current after catalog completion |
| P1 | [G. Settings persistence](#g-settings-persistence) | Concurrent isolated writers | A valid save can fail or lose ordering |
| P1 | [H. Shuffle](#h-shuffle) | Both production shuffle actions | Wrong duplicate resumes and new queue entries disappear |
| P1 | [I. Playback commands](#i-playback-commands) and [J. Search](#j-search) | Payload counts, dispatch timings and result checks | Large avoidable copies, UI stalls and incorrect artist matching |
| P2 | [K. Presentation](#k-presentation) and [L. Mobile media](#l-mobile-media) | Source tracing | Misrouted retries, fragile controls and stale resume risk |
| P2 | [Scheduling](#async-and-hot-path-review) and [cleanup](#dead-code-tests-and-comments) | Call graph, syntax scans and Clippy | Serial work, unreachable variants and misleading tests |

P0 protects stored data and the inputs to synchronization. P1 addresses demonstrated wrong behavior, workload or ordering. P2 includes changes that need an interaction or concurrency fixture before implementation. See the [assignment sequence](#implementation-sequence) for dependencies and stopping points.

## High-Leverage Findings

### A. Catalog completeness

[Client::visit_pages](../src/navidrome/mod.rs#L461) → [streaming::refresh](../src/app/sources/navidrome/catalog/streaming.rs#L37) → [catalog::start](../src/app/sources/navidrome/catalog.rs#L494).

**Reproduction.** Use [the Navidrome fixture](../tests/navidrome.rs#L1645) and [App::catalog](../tests/navidrome.rs#L2417). Load its three songs. On the next refresh return HTTP 200 with `{"searchResult3":{"song":null}}` inside the normal success envelope, leaving the album's `songCount` at 3. Memory and the decompressed `catalog` both contained zero tracks, the album still advertised 3, state was `Ready` and there was no error. This demonstrates a client failure mode. It does not identify what a particular production server returned.

**Before.** An omitted field, null and an empty array become the same vector. Any short page ends the listing. The writer correctly rejects an interrupted stream, but receives the normal end marker here. The ordinary 500-row path also lacks the retry path's size check, blank string IDs are accepted and `1..2000` leaves no terminal probe after 2,000 full pages.

**Change.** At the endpoint boundary retain the distinction between rows, omitted field, explicit null and invalid shape. Pass requested size, offset and scoped metadata evidence to a pure page decision. Reject malformed sizes, blank or duplicate IDs and contradictory empty results before sending the commit marker. For ambiguous empties use a bounded confirmation for the same account and folder or fail recoverably. Accept a confirmed empty library and a legitimate empty last page. Album counts can lag, so a sum of counts is unsuitable as an exact total. Keep the same bounded stream for all library sizes.

**Ordering.** Let the metadata branch release its evidence before waiting on the writer. Allow the cold first page to render. The downloader must consult that evidence before the terminal send. Waiting for the writer to finish before sending the terminal message deadlocks the one-page channel. On rejection close the sender, retain the last usable index and timestamp, and expose a scoped retry. Test with a stalled metadata branch, too.

**Acceptance.** Assert exact IDs in memory and after reopening the cache. Cover first and later null pages, missing optional fields, genuinely empty, 500 plus an empty terminator, repeated IDs, oversized pages, cancellation and recovery. Exercise the page bound with a small injected limit. Keep [the existing streamed refresh test](../tests/navidrome.rs#L2978). A valid short array without contradictory evidence can still be indistinguishable from a complete response.

### B. Album recovery

[Client::album_with_listing](../src/navidrome/mod.rs#L375) and [Session::fetch_album_detail](../src/app/sources/navidrome.rs#L209).

**Reproduction.** Call `fetch_album_tracks` for the fixture album, then change only `getAlbum` to return the same album with `songCount: 3` and `song: []`. The second call returned `Ok(0 tracks)` and `album-tracks:{key}` contained zero rows. The fixture still had all three songs available for recovery.

**Before.** `has_listing` is true for an explicit array. Direct fetch and browse pass `retry_empty = false`. Another path enables recovery, but the final mismatch check exempts an explicit empty array. The caller determines whether the same response is considered complete.

**Change.** Remove the flag. Let one decision over album ID, count and listing shape choose `Use`, `Recover` or `Reject`. A missing or empty list with a positive count requires recovery. Reuse the scoped song search, matching directory and prior valid cache in that order. Verify parent IDs, track IDs and duplicates. Preserve useful nonempty listings when counts lag. If recovery fails, retain the saved listing without advancing its age or recording an empty observation. A confirmed removal and a valid zero-song album have separate outcomes.

**Acceptance.** Exercise direct fetch, browse, artist refresh and enqueue. Test absent, null, empty, mismatched parent, repeated song, stale count and unavailable recovery. Assert returned order, persisted IDs and the number of fallback calls. Extend [the directory and split-album cases](../tests/navidrome.rs#L5278).

### C. WebDAV errors

[list_request and parse_listing](../src/library/webdav.rs#L139) → [scan_observed](../src/library/tree.rs#L59) and [selected_files](../src/services/player_sync/webdav.rs#L136).

**Reproduction.** Serve HTTP 207 for `/music/` with this body for both credential check and listing.

```xml
<d:multistatus xmlns:d="DAV:">
  <d:response>
    <d:href>/music/</d:href>
    <d:status>HTTP/1.1 403 Forbidden</d:status>
  </d:response>
</d:multistatus>
```

`check_webdav` returned success and `source.list("")` returned an empty vector. The parser skips the requested resource before checking its outcome. An empty tree can replace saved metadata, and [sync review](../src/services/player_sync/webdav.rs#L305) adds missing paths to the removal report. The [app requests review](../src/app/player_sync.rs#L715) before applying WebDAV changes. No device deletion was exercised.

**Change.** Parse the per-resource status and property outcomes before omitting the self entry. Fail the whole listing on an explicit resource failure or unavailable required resource type. Allow missing optional metadata when required properties succeeded. Support successful empty collections and servers that omit the self entry.

**Acceptance.** Table-test self 403, failed child among successful siblings, failed required property, optional 404 with successful type and valid empty. With a temporary tree and player manifest, require a failed scan to preserve existing entries and prevent any removal proposal or mutation. Run through the shared provider, without platform-specific parsing.

### D. Publication

[Ticket::write_at](../src/library/cache.rs#L333), [streaming::refresh](../src/app/sources/navidrome/catalog/streaming.rs#L77), [reload_saved](../src/app/sources/navidrome/catalog.rs#L254), [rescan](../src/app/sources/cache.rs#L405).

**Reproduction.** Start `navidrome::reload` on the loopback fixture. On a current-thread Tokio runtime call `store.clear()` before yielding. At the first `ReloadSavedCatalog` the ticket read found no file. A second reload followed with a file present. This deliberately forces a low-level interleaving by bypassing Settings cancellation. E below uses the public Settings route.

**Before.** A superseded ticket returns `Ok(())` without persisting. Conversely, cleanup or trimming can return an error after the atomic replacement. The refresh caller treats success as publication, compacts observations and releases large indexes before reading the replacement. A rescan creates its browse ticket after network work, so a stale request can acquire a newer revision for its preview.

**Change.** Give authoritative writes a result that separates `Published`, `Invalidated` and failures before replacement. Surface post-commit cleanup warnings separately. Best-effort callers can keep their existing API by explicitly discarding the disposition. Acquire related tickets together before work starts. Compact and issue a reload only after publication for the current owner. If invalidated, settle the matching operation without releasing the usable index. A saved-only reload that cannot read its input must terminate with recovery available instead of silently launching another full scan. Preserve the single-index memory budget.

**Acceptance.** Use barriers around commit. Interleave older and newer writers, Clear, late preview and failure after persist. Assert final revision, exact IDs, preservation of newer observations, zero reloads for invalidated work and bounded network call counts. Recheck the inactive rescan and small-cache paths. Also cover an old folder scan writing radio observations via [update_radio](../src/app/sources/cache.rs#L445).

### E. Cancellation

[cache::clear](../src/app/sources/cache.rs#L269), [catalog_loading::defer, complete and failed](../src/app/catalog_loading.rs#L35), [catalog completion](../src/app/sources/navidrome.rs#L1121).

**Reproduction.** Set fixture `session.client.folder = None`, call `navidrome::open`, then dispatch `SettingsAction::ClearSourceCache` before completion. Drain until Clear completes. Dispatch `LoadAllLibraryTracksForMiller { replace_child: false }`. Observed `Browsing { pending: Some(...) }`, navigation loading, no listing worker, library loading false and automatic maintenance paused. There is no owner left to resume that request.

**Before.** Clear calls `cancel` twice and resets several loading flags without leaving `Browsing`. Pending navigation stores its own identity. Preview and completion duplicate the current-selection predicate. The failure path already clears part of this state.

**Change.** First fix Clear using the existing `catalog_loading::failed` transition when browsing and remove the duplicate cancellation. Then centralize settlement for matching owners. Keep availability separate from the refresh job because a complete library supports browsing during refresh. Derive the spinner from the relevant live job or its owned pending action. Reuse one pure pending-target predicate.

| Event | Required transition |
| --- | --- |
| Cold load or usable preview | Browsing can defer only while the matching worker exists |
| Warm refresh | Keep ready data usable. Mark the refresh in progress independently |
| Current completion | Install once. Replay at most one still-current intent, otherwise release its spinner |
| Current failure, Clear, cancellation or panic | Drop owned pending work. Preserve usable Ready data, otherwise become Incomplete with an explicit recovery route |
| Superseded result or changed focus | Ignore stale work. Leave a newer worker and its spinner alone |

**Acceptance.** Exercise Clear before and after preview, Clear while Ready, failure with warm cache, switching source, a popup opened during deferred navigation, and a manual retry. Assert ownership, visible rows and follow-up actions. Run [the first-page release test](../src/app/catalog_loading.rs#L137).

### F. Analysis scope

[AudioMuse open, check_staleness and start_sync](../src/app/sources/audiomuse.rs#L324), [load completion](../src/app/sources/audiomuse.rs#L850), [catalog installation](../src/app/sources/navidrome.rs#L1205).

**Reproduction.** Save fresh analysis for two scoped song IDs. Construct `Browsing` with only ID one visible and `library_loading = true`. Open Tempo, drain the sync slot, install both tracks, call `catalog_loading::complete` and `check_staleness`. The snapshot had one row both times. The disk snapshot still had two. This is a controlled state transition, independent of device timing.

**Before.** Only an empty allowed-ID set prevents a sync. A nonempty preview is used to filter the whole snapshot. Its fresh timestamp then suppresses reloading. A full ID set is built synchronously on the event loop.

**Change.** Derive eligibility from complete catalog availability and the installed catalog revision. Pass a shared immutable catalog handle to the worker for ID extraction. A preview can display provisional information but cannot authorize pruning or mark a sync complete. On installation, reevaluate the active feature once, using cached analysis first. Reject an older revision's result even within the same account. Keep freshness separate from coverage.

**Acceptance.** Extend [the cold-open test](../tests/audiomuse_loading.rs#L473) with 1 of 2 visible, genuinely empty Ready, switching folders, late results and a warm replacement. Require both valid IDs after installation, no unrelated IDs, no write of a subset and no network request for a valid complete cache.

### G. Settings persistence

[save_config_in_background](../src/app/handlers/dispatch_settings.rs#L16), [desktop station preference](../src/desktop/engine.rs#L1127), [ClearSyncHistory](../src/app/player_sync.rs#L948), [sync completion](../src/app/player_sync.rs#L1751), [save_config](../src/config/mod.rs#L229).

**Reproduction.** With isolated XDG paths, synchronize two writer threads at a barrier before each of 40 rounds. Save configs with volumes 0.3 and 0.7 to the same path. **40 of 80 calls returned errors** in the measured run. The exact number is scheduler dependent. This tests the primitive directly. Personal settings and an actual GUI collision were outside the test.

**Before.** Background saves use a process-global lock and revision. Direct calls bypass both, block their caller and share `config.toml.tmp`. A worker can block sending an error while holding the lock. Random temporary names alone would leave stale snapshot ordering unresolved.

**Change.** Assign revisions at submission on the shared application owner. Route every runtime writer through one ordered blocking writer. Serialize a snapshot to a unique same-directory temporary file and atomically persist. Release synchronization before delivering completion. Carry the revision and operation through success or failure. For Clear, roll back only the affected history if the failed request still owns it. Do not undo unrelated newer settings. Drain on [shutdown](../src/app/runtime.rs#L109). Keep initial config creation simple when no workers exist.

**Acceptance.** Gate old and new saves deterministically. Delay the old one, inject a failed Clear, fill the event channel and shut down. Assert parseable complete TOML, newest accepted revision on disk, correct history and exactly one relevant failure notification. Never assert the diagnostic failure count.

### H. Shuffle

[ToggleQueueShuffle](../src/app/handlers/dispatch_queue.rs#L248), [RemixShuffle and RemixUndoShuffle](../src/app/handlers/dispatch_queue.rs#L556), [EnqueueTrack](../src/app/handlers/dispatch_queue.rs#L90), [queue_edit](../src/app/queue_edit.rs#L65).

**Reproduction.** Seed `[A, B, A]` with the current index at 2. Dispatch each shuffle and its restore action. Both returned index 0. Repeat with `EnqueueTrack(C)` before restoring. Both went from four entries to three and lost C. The shuffle function itself [keeps the current occurrence at the head](../src/services/playback_service.rs#L7).

**Before.** Restoration searches for the first matching rating key, which identifies a song, not its occurrence. Two snapshots and separate flags represent possible restores. Single-track append bypasses invalidation performed by other edits.

**Change.** Record one reversible permutation with the queue or radio owner and order revision. Map the actual shuffled position back to the original occurrence, including after playback advances. Keep ordinary edit undo separate. Preserve the semantics of nested remix and queue shuffle by composing their order mappings or explicitly disallowing incompatible restores. Use the existing bulk-edit policy consistently for incompatible edits by invalidating old shuffle restore and updating availability. A stale restore must never delete a subsequent append or resurrect removed entries. Build the random permutation in the effect or a small RNG-taking helper. Test application and inversion with fixed data.

**Acceptance.** For both action pairs assert exact occurrence, subsequent track, remaining selection and no restart. Repeat with append, insert next, remove, reorder, playback advance, empty, radio switch and stale undo. Test through [queue controls](../src/app/queue_controls.rs#L205) and the command palette as well as direct actions.

### I. Playback commands

[BrowseColumn::ready_tracks_from](../src/app/state.rs#L1362), [playback_controls](../src/app/playback_controls.rs#L135), [details](../src/app/details.rs#L639), [mobile projection](../src/mobile/projection.rs#L923), [desktop browser](../src/desktop/browser.rs#L633).

**Measurement.** Construct one 50,000-track `BrowseColumn` with unique string IDs and titles. Time only `for_column` with `PlayAllRow::AllTracks`. It retained three 50,000-element vectors. At 472 bytes per `Track` on this host that is **70,800,000 bytes (67.5 MiB)** of inline elements, excluding strings, capacity, the original column and intermediate clones. The call took 39–41 ms in two development runs. This is an allocation lower bound for this header type, not a device memory measurement or a claim about every Tracks view. See [actual column builders](../src/app/handlers/dispatch_miller.rs#L439).

**Before.** The shared control builder copies eligible rows, then builds three owned commands in advance. `Arc<Vec<Action>>` shares a completed command but cannot undo the earlier copies. [Track controls](../src/app/playback_controls.rs#L67) repeat this for Following. [track_action](../src/app/playback_controls.rs#L213) computes the tail even for Single. The detail view takes raw slices, while other paths filter pending downloads. [Mobile bindings](../src/mobile/projection.rs#L284) and [desktop menus](../src/desktop/views.rs#L135) can copy payloads again.

**Change.** First short-circuit Single. Then represent each command by placement and a shared, guarded selection. For a stable column use its existing immutable track storage and a range or ordered eligible indices. For live views, resolve the source, owner, order revision and occurrence on activation. Materialize a vector only for the chosen action. Avoid keeping obsolete catalogs alive in retained bindings. Use one eligibility rule for grouped rows, pending downloads and duplicates. Preserve ID-based album and playlist semantics.

**Acceptance.** Count deep copies or inspect backing allocation identity for headers with 0, 1 and 50,000 rows. Require zero full track-vector copies while constructing inactive controls, one ordered selection on activation, and rejection after a source or order change. Check keyboard, menu, pointer, mobile and detail variants. Test no-op, reordered, grouped, duplicate and pending rows by observing the queue.

### J. Search

[normalize_query and fuzzy_matches](../src/app/handlers/dispatch_search.rs#L75), [ArtistRadioPickerSearch](../src/app/handlers/dispatch_search.rs#L654), [adventure_launcher_search](../src/app/handlers/dispatch_search.rs#L1031).

**Correctness.** Put artist `!!!` after 60 ordinary names and search for `!!!` in Artist Mix. The picker returned 50 unrelated entries and excluded the literal artist. Removing punctuation produces an empty string, and every string contains it. The Journey lookup on this fixture returned the one matching artist.

**Change J1.** Reuse [the existing search normalization](../src/services/list_filter_service.rs#L311) where semantics agree. Parse input once into blank or nonempty literal plus optional nonempty normalized text. Use normalized matching only when meaningful. Test literal punctuation, whitespace, accented titles, aliases and mixed punctuation. Keep intentionally blank picker behavior. Check the [TUI](../src/ui/screens/artist_radio_picker.rs#L110), [desktop](../src/desktop/surface.rs#L1041) and [mobile](../src/mobile/commands.rs#L656) adapters against identical results.

**Responsiveness.** In desktop mode dispatch `OpenAdventureLauncher` and time `AdventureLauncherSetQuery("sample")` on generated matching titles. Dispatch took about 0.08 ms at zero tracks, 4.7–4.9 ms at 10,000 and 43–44 ms at 100,000 across two development runs. Results are capped but synchronous title scans still traverse the collection. Alias extras are appended after the artist cap. The measured operation excludes native rendering.

**Change J2.** Extract a pure ranked picker over shared inputs. Reuse [the search worker limit and cancellation pattern](../src/app/handlers/dispatch_search.rs#L166), checking inside long scans. Preserve Journey's title-only track semantics when considering [catalog search](../src/services/catalog_search.rs#L253). Bound merged results after deduplication. Let `Idle | Searching(request) | Ready(results) | Failed(error)` own search progress separately from Journey generation. Clear, drill, close and source change invalidate the request.

**Acceptance.** Gate an older search behind a newer one. Assert newest results, correct drill level, capped aliases and no post-close publication. Confirm a separate input event is processed while the scan is stalled. Measure CPU and dispatch separately. Use a controlled gate instead of an absolute timing assertion.

### K. Presentation

**Error identity.** [Desktop empty view](../src/desktop/views.rs#L2019) offers a generic Refresh for any stored error when libraries exist. [The footer](../src/desktop/views.rs#L2273) may show the same error again and dispatch an Artists refresh. [Projection](../src/desktop/engine.rs#L194) compares rendered text with the original message after replacing a keyboard shortcut. An unrelated error can offer the wrong action or formatting can suppress a valid one.

**Change K1.** Pair the error with its typed recovery target and owner in [Notifications](../src/app/state.rs#L1806). Resolve one current notification before formatting. For an empty failed view show it once in the body. With usable content show it in the footer. Keep unrelated notifications distinct. An unsupported recovery action gets no Retry button. Preserve existing Kit controls. Extend [both desktop retry tests](../src/desktop/frame_tests.rs#L3213) with unrelated error, changed shortcut text, cached content, stale source, exact command and a count of visible retries. Check shared target behavior in terminal and [mobile projections](../src/mobile/projection.rs#L2054).

**Action identity.** [Command::TrackContext](../src/desktop/engine.rs#L1113) branches on English strings and finds entries by label. [compact_controls](../src/desktop/catalog.rs#L45) assumes the second control is Next based on list length. On mobile, [actions](../src/mobile/projection.rs#L273) uses owner and label for the token identity. [Adapter::bind](../src/mobile/commands.rs#L357) replaces the binding for an existing token. Two same-label actions under one owner can therefore resolve to the last binding. Test this with distinct artist IDs sharing a display name.

**Change K2.** Send the existing semantic context kind or a typed queue-side command with the guarded target. Recheck current policy by kind, including any payload that distinguishes same-kind entries. Select Next by placement. Give mobile bindings the action kind, target and occurrence, while preserving stable identifiers consumed by native accessibility tests. Keep labels for rendering. Test equal labels with different targets, stale row, reordered controls and disabled operations. Preserve accessibility names, tooltips and independently navigable Artist and Album Artist values even when their text happens to match.

### L. Mobile media

**Interruption ownership.** [SystemMediaSession](../ios/Presa/SystemMediaSession.swift#L57) tracks resume with a Boolean invalidated on a changed song key. Replacing playback with another occurrence of the same key may leave it eligible. [Android](../android/app/src/main/java/org/presa/mobile/PhoneRuntime.kt#L187) already compares `mediaId`. [The shared projection](../src/mobile/projection.rs#L1741) exposes that identity. This risk needs an interruption test.

**Change L1.** Represent automatic resume as `None | Eligible(mediaId)`. A matching transient end consumes eligibility at most once. Manual pause, output loss, replacement and reset invalidate it. Recheck the ID at [shared command dispatch](../src/mobile/commands.rs#L1051), since queued host updates can be stale. Test both adapters with same-key replacement, duplicate end, explicit pause, route loss and normal recovery. Preserve an ordinary manual Play command.

**Artwork.** [iOS ArtworkCache.image](../ios/Presa/Artwork.swift#L17) checks the cache before fetching. Identical misses can each schedule a bridge read and decode. Limiting preparation to two operations bounds concurrency but leaves duplicate work queued. [Android ArtworkRequests](../android/app/src/main/java/org/presa/mobile/ArtworkRequests.kt#L15) already shares an in-flight result.

**Change L2.** Measure concurrent identical misses first. Share one pending load per asset identity and mode on iOS, with a cache recheck and removal on failure or completion. Keep the existing decode bound. One disappearing view must not cancel another consumer. Check both hosts for one decode, retry after a miss, correct mode separation and protection against stale images.

## Async and hot path review

Start with the first four rows. For each change, delay one operation with a barrier, confirm the independent one starts, release both and compare ordered results with the original behavior. Test cancellation halfway through and count total and peak in-flight requests. Keep concurrency within a per-source budget, including nested page requests. Use owned tasks or scoped joins. Do not hold a lock across unrelated work.

| ID and location | Existing dependency | Proposed work and proof |
| --- | --- | --- |
| S1 [refresh_artist](../src/app/sources/navidrome/observations.rs#L308) | Credit-matched song pages finish before the independent unscoped artist lookup starts | Join song matching with an optional artist-record future. Keep ID resolution followed by full artist lookup inside that branch. Union keys before the existing four-way detail fetch. Skip the artist branch entirely with folder scope. Gate both endpoints and assert deduplicated album calls |
| S2 [load_album](../src/app/sources/navidrome/effects/browse.rs#L105) | Reads cached fallback before a required online refresh even with usable indexed rows | Skip fallback disk read if indexed rows suffice for failure. Otherwise overlap a required refresh with its fallback read, returning promptly on live success. Capture the correct fallback version. Keep offline and fresh-cache paths free of speculative HTTP. Test with blocked disk and failed HTTP |
| S3 [load_collection](../src/app/sources/navidrome/commands.rs#L247) | Saving observations precedes a separate destination-cache write | Join the two independent blocking jobs after tickets are issued. Preserve best-effort warnings and observation visibility before reconciliation. Avoid a third album clone. Test failure of either write independently and the order of visible albums |
| S4 [streaming refresh](../src/app/sources/navidrome/catalog/streaming.rs#L53) and [catalog completion](../src/app/sources/navidrome/catalog.rs#L501) | Synchronous playlist snapshot read, observation compaction and failure-ticket write run in async tasks | Move compressed file and lock work into existing blocking stages. [fetch_playlists](../src/app/sources/navidrome/catalog.rs#L964) already writes its result. Reconcile only a newer playlist revision, preserving concurrent edits if a save loses the race. Test slow disk with a single Tokio worker, a concurrent playlist edit and a failed write |
| S5 [playlist_edit::save](../src/app/sources/navidrome/playlist_edit.rs#L477) | A pre-write conflict is detected from a complete read, then the same playlist is fetched again despite no mutation | Keep the complete preflight response on the conflict branch. Assert one read and zero writes there. Retain the post-write verification read for every real mutation, preserving duplicate order and the per-playlist gate |
| S6 [AudioMuse start_sync](../src/app/sources/audiomuse.rs#L431) | Forced refresh loads the old snapshot then signs in | After F, overlap mandatory sign-in with the blocking cache read as in [inactive rescan](../src/app/sources/cache.rs#L515). Share the allowed IDs. Preserve cached rows and warning policy on authentication failure. A fresh automatic hit must make zero sign-ins |
| S7 [rescan](../src/app/sources/cache.rs#L405) | Folder snapshot and observed-radio reads are independent. Inactive catalog preparation clones albums and playlists before warming | Combine small same-store reads in one blocking job or join if measurements favor it. Move or share prepared metadata before optional warming. Preserve Clear fences and the existing bounded analysis and playlist work. Compare peak resident memory as well as elapsed time |
| S8 [same_contents](../src/services/player_sync/mod.rs#L404) and [inventory](../src/services/player_sync/mod.rs#L687) | Two exact reads per 128 KiB chunk and per-entry existence checks are serial | Benchmark pairwise `try_join!` with the same two buffers. For directly mounted volumes only, try a small bounded stream across independent files. Keep per-path validation ordered and revalidate before mutation. Check early mismatch, unplug and a slow single disk. Keep serial if it wins |
| S9 [listen import](../src/services/player_sync/scrobbles.rs#L210) | Within one listen, matching already overlaps. Each subsequent read-only lookup waits for the preceding receipt and submission | Only if measured lookup latency dominates, prefetch a bounded window of distinct unresolved server matches. Dedupe by scoped receipt before scheduling and recheck on consumption. Preserve ordered durable pending receipt, submission, confirmation and final receipt. Test duplicate listens and interrupted submission using loopback only |
| S10 [QueueProjection::project](../src/mobile/projection.rs#L29) and [Client::drain](../src/mobile/mod.rs#L176) | Even a reused queue scans artwork keys. Shared row mutation may copy the whole JSON array and publication compares values | Count rows visited and bytes cloned on a clock tick, one artwork update and one reorder. If significant, skip unchanged asset revisions and update affected occurrences only. Preserve coalescing, token validity and complete resync on source change |

### Keep these dependencies

- [Catalog metadata](../src/app/sources/navidrome/catalog.rs#L566) already joins artists, albums and playlists. [Page fetching](../src/navidrome/mod.rs#L521) overlaps up to four pages after the first and consumes in order. Keep the one-page writer queue and warm-load sequencing until server saturation and memory are measured. Avoid an extra full in-memory catalog.
- [Playlist warming](../src/app/sources/navidrome/playlists.rs#L265), [artwork batches and mosaics](../src/app/sources/navidrome/effects/media.rs#L263), [tree scans](../src/library/tree.rs#L59), [downloads](../src/app/downloads.rs#L676), [analysis publication](../src/app/handlers/dispatch_system.rs#L58) and [biography images](../src/services/biography.rs#L640) already overlap work. Preserve cache rechecks after acquiring a per-key gate and artist identity checks before fallback lookups.
- [Audio transfer](../src/audio/player.rs#L1372) must publish only written bytes in order. Profile tiny-chunk flush overhead separately before considering coalescing. Preserve first-byte latency, progressive reads, seek cancellation and completion flush. Keep cursor pagination, retry backoff, playlist writes, device transport sessions and playback command delivery ordered.
- Native bridge updates are order-sensitive. Guard stale results at the consumer. Parallelizing delivery can reintroduce a stale selection or an obsolete media session.

## Dead code, tests and comments

### Removal candidates

These are source-reachability findings. Confirm each with a repository-wide identifier search, including generated dispatch tables, conditional features, serialized names, macro expansion and external users of public Rust APIs. Remove the entire orphaned branch with its tests only after preserving live behavior.

| Candidate | Evidence and disposition |
| --- | --- |
| [PAGE_SIZE](../src/app/handlers/helpers/mod.rs#L18) and [NavigationService::page_navigate](../src/services/navigation_service.rs#L154) | Constant has no reference. Pagination helper has documentation and test calls only. Remove if the public API is internal to the app. Keep real page-key coverage |
| [LibrarySubMode](../src/app/state.rs#L5189) | Default mode is saved and restored in [events](../src/app/handlers/events.rs#L18), with no active setter found. [Presentation](../src/app/presentation.rs#L140) checks for a non-default value. Remove field, cycle macro, preservation, predicate and stale shortcut claims together after checking alternate entry points |
| [RelatedSource](../src/app/state.rs#L2235) | [Discovery](../src/app/sources/navidrome/effects/discovery.rs#L114) constructs Navidrome. Alias and SimilarTag survive as [TUI suffixes](../src/ui/screens/related.rs#L101). Verify persisted models, then remove unproducible variants and simplify a single-valued field |
| [AdventureLauncherSearch](../src/app/action.rs#L488) | Found a test producer in [reliability](../tests/reliability.rs#L29). Migrate it to `AdventureLauncherSetQuery` and test the actual edit and resulting matches before deleting the redundant action |
| [MoveQueueTrack](../src/app/action.rs#L434) | Direct producer in [followup](../tests/followup.rs#L230). Real drag uses `ReorderSelection`. Compare destination semantics before migrating tests. Preserve move-up and move-down keyboard actions |
| [Following and NextFollowing resolution](../src/app/playback_controls.rs#L43) | Variant arms have no construction sites found. Several frontends consume alternate actions directly. Remove unreachable storage or route live variants through one resolver. Verify explicit Following and modifier menus before deletion |
| [Feature::Analyzed](../src/audiomuse.rs#L810) | Check persisted feature names and backward compatibility before changing this variant. Absence from the displayed feature list is insufficient evidence for deletion |

Avoid false positives from JNI exports, Swift C symbols, default enum construction, callback registration, platform-specific MTP modules and Serde compatibility. Avoid speculative public traits or blanket lint suppression.

### Tests and redundant presentation

- [Eight queue tests](../src/app/handlers/dispatch_queue.rs#L1123) mutate local vectors, swap rows and adjust their own indices. Production removal or movement can break while these tests pass. Replace them with real dispatch or [queue_edit::remove and reorder](../src/app/queue_edit.rs#L80) calls. Assert externally visible order, playing occurrence, selection, undo and emitted playback effect, including ignored boundary moves. Use fixed expected sequences, independent of the algorithm. Remove the orphan test heading at line 1285.
- [testThemeChangesTheApplicationIcon](../ios/PresaUITests/LibraryFlowTests.swift#L2436) checks selection and takes a screenshot. The icon could remain unchanged. Observe the applied alternate icon via an appropriate test host or narrow the test name and separately test icon selection, failure and restoration. Keep corresponding Android icon behavior covered.
- A syntactic scan found no simple identical-operand Rust assertions. That misses simulations and self-derived expected values. Review repeated checks by their intervening events. Do not remove identical checks that prove a state survived a real transition.
- K1 removes redundant visible error output. K2 separates action identity from display names. Preserve assistive labels and distinct metadata roles. Validate user-visible effects instead of testing only that a component repeats its input label.

### Comment hygiene

No clear block of disabled executable code was confirmed by the comment scan. Documentation examples, FFI safety contracts, serialization constraints and order invariants belong in the source. Concrete edits for touched modules follow.

- [events.rs](../src/app/handlers/events.rs#L549) can state simply that artwork requests cover visible rows in every artwork-enabled column and have a shared concurrency limit.
- [action.rs](../src/app/action.rs#L478) describes track-count entry, while [the handler](../src/app/handlers/dispatch_search.rs#L517) focuses the end track. Describe the current end-track transition once.
- Remove the obsolete Alt+S cycling descriptions with the unreachable mode. Update [the crate overview](../src/lib.rs#L1) to describe the shared core and feature-gated frontends. Remove comments that only restate a push, swap, assignment or branch.
- Review isolated Clippy suggestions individually. Examples include [redundant cloning](../src/ui/app.rs#L856) and [deprecated `fetch_update` on the observation counter](../src/app/sources/navidrome/observations.rs#L20). Keep unrelated formatting changes out of behavior fixes.

## What's Working Well

- [TaskLease and TaskSession](../src/app/tasks.rs#L44) provide a common cancellation and worker-failure mechanism. The core can reject stale source and operation IDs without polling a native view. Build on that ownership model.
- [refresh_due(timestamp, current)](../src/library/cache.rs#L18) is a useful pure policy. [Observations::merge](../src/app/sources/navidrome/observations.rs#L42) separates reconciliation from persistence. Both can be exercised with ordinary data.
- [JourneyStage](../src/app/state.rs#L5480), [RadioRefill](../src/app/state.rs#L2906) and [download Phase](../src/app/downloads.rs#L124) encode mutually exclusive phases explicitly. [Queue removal](../src/app/queue_edit.rs#L130) already reports the playback consequence to its caller.
- The stream writer, same-directory replacement, read limits, duplicate-page detection, source scoping and first-page preview solve distinct problems. Preserve these safeguards when strengthening the final publication decision.

## Pragmatic Trade-offs

| Design question | Recommendation |
| --- | --- |
| Single responsibility and factoring | [catalog::start](../src/app/sources/navidrome/catalog.rs#L288) combines cache policy, fallback, scheduling and delivery. Extract a pure choice over availability, timestamps, manual intent and prior failure. Leave ticket reads, time acquisition and event delivery in the worker. Split large dispatch arms only where a rule can be named and independently tested |
| Interfaces and dependency inversion | Accept parsed page evidence, IDs, explicit time and permutations as plain data. Keep concrete HTTP clients, storage and native APIs at boundaries. An extra trait around each file, clock or Tokio task adds no useful extension point. Use the existing provider and audio boundaries |
| Duplicate logic | Share A/B response-shape parsing, E's target predicate, H's order mapping and I's eligibility rule. Each provider still owns the meaning of absence. Avoid a universal empty-result rule, generic state framework or macro for unrelated dialogs |
| Hidden effects | [runtime::reduce](../src/app/runtime.rs#L121) invokes lyrics reconciliation and player polling. Treat it as the event-loop adapter. Pass timestamps to policy functions. Keep I/O and task creation observable there. Move synchronous saves and large scans out of input handlers first |
| State modeling | Mutually exclusive phases deserve enums with their payload. Independent facts such as manual offline mode and network reachability can both be true. Keep them independent. Retain explicit request IDs even when cancellation is available |
| Performance | One shared bounded refresh works for small and large libraries. A cache hit can still avoid a request. Use concurrency only where prerequisites are independent and measured memory stays bounded. A fast failing request must never publish stale or partial data |

## Implementation sequence

Assign a single ID per implementation pass. Start with A and its `integrity_null_page_keeps_complete_catalog` regression. Read only that finding, the linked functions and the closest fixture before editing. First demonstrate the failure or the redundant work, then implement the smallest shared change, then repeat that test and one adjacent success case. Keep each result reviewable independently. For each handoff, return the changed paths, the demonstrated failure, the passing regression and any remaining dependency. Keep scheduling changes separate.

| Step | Assignment | Deliverable and exit condition |
| --- | --- | --- |
| 1 | A, then B, then C in separate changes | Start with the [runnable regressions](#regression-seeds). For each add the valid-empty control and persistence checks. C also needs the downstream non-removal case |
| 2 | E's Clear transition, then D's publication result, then remaining E transitions | Implement the immediate hang fix independently. Integrate publication ownership before refactoring shared settlement. Verify [ticket invalidation and cleanup](../src/library/cache.rs#L556), delayed completions and bounded retries |
| 3 | F after E | Use a complete catalog revision for analysis. Prove the partial preview case, no extra sign-in and no stale result |
| 4 | G and H separately | G needs deterministic revision tests. H needs both restore paths and real dispatch coverage. Replace the eight simulated tests in H |
| 5 | J1, then I's Single fast path and shared command representation, then J2 | Preserve results across frontends. Record allocation counts, cancellation behavior and measurements using the same profile and dataset sizes |
| 6 | S1–S5 individually after the relevant A–E changes, then S6 after F | Require gates, bounded counts and identical successful result order. Reject any change that adds network work to fresh or offline paths |
| 7 | K1 after E, K2 after I, then L1 and L2 separately | Use deterministic desktop interaction tests and native equivalents. Verify Android and iOS together. Check iPad and phone layouts where visible components change |
| 8 | S7–S10 as measured, then remaining removal candidates | Retain only measured improvements. For each deletion document the production entry-point search and the test covering the surviving path. Keep compatibility readers intact |

### Verification guide

Run Cargo jobs sequentially in the existing target directory. Use the isolated Cargo test runner, local fixtures and silent audio. Select commands by the touched behavior. Filters must actually select a test. These examples are for implementation work.

```sh
cargo test --test navidrome integrity_ -- --test-threads=1
cargo test --test navidrome streamed_refresh_commits_only_complete_pages_and_reopens_in_album_order
cargo test --test navidrome missing_album_listing_recovers_from_its_directory
cargo test --test folder_libraries webdav_
cargo test --lib library::cache::tests::clearing_one_library
cargo test --lib catalog_loading
cargo test --test audiomuse_loading analysis_opened_before_a_cold_catalog
cargo test --test followup queue_moves_preserve
cargo test --lib dispatch_queue
cargo test --lib dispatch_search
cargo test --features desktop-tests --lib retry
cargo test --no-default-features --features mobile --lib library_failure_exposes_a_scoped_retry
```

When moving the WebDAV seed to [folder_libraries](../tests/folder_libraries.rs#L417), use that test target and its imports. Add focused filters for newly introduced cases. For Rust changes run formatting checks on affected files, scoped Clippy and the affected frontend compilation. Keep native tests in simulators, emulators or dedicated test app identities. Report exact checks, outstanding risks and any measured regression. Do not change personal libraries, settings or installed builds during fixture work.

### Scope and verification limits

The inventory covered 330 Rust files, 15 Swift files and 48 Kotlin files, about 196,000 lines including tests and examples. It covered first-party source and mobile bridges. Vendored dependencies, build tooling outside the source inventory, resource files and generated output were excluded. A Rust syntax scan located 874 await expressions outside identified tests and examples. Macro bodies and native async entry points were also searched textually. Conditional compilation, macro expansion and native callbacks limit purely static reachability conclusions.

Three host `cargo clippy --locked --offline --lib` runs completed with the default terminal features, `--features desktop` and `--no-default-features --features mobile`. Checks included dead code, locks held across awaits and redundant clones. Warnings remain, including a nonfatal local `rust-objcopy` stripping failure. The mobile feature run covers shared Rust code only.

Eleven temporary diagnostics exercised the loopback and controlled-state cases, measured payloads and timing, and checked isolated storage behavior. They recorded observations. The three separate regression seeds below were then compiled and run against the unmodified implementation and all failed at the indicated behavioral assertions. A separate process could bypass an in-memory cache revision in a direct store experiment. [ProcessLock](../src/util/lockfile.rs#L45) normally excludes another app instance sharing the state directory, so that experiment alone does not establish a production race.

This is a source audit with focused diagnostics. No full suite, optimized benchmarks, native UI runs, deployment, live server changes or on-device memory measurements were performed. The inventory cannot establish that every public path is live or every error has been found.

## Regression seeds

The following tests use the imports and fixture helpers in [tests/navidrome.rs](../tests/navidrome.rs#L1). Place them in that module for the first run. Use only the `integrity_` filter with one test thread. Each test should fail before its corresponding fix. A and B returned `[]` instead of the three expected IDs. C returned `Ok(())` and `Ok([])`. Preserve the assertions when moving the tests to their permanent modules.

```rust
#[tokio::test]
async fn integrity_null_page_keeps_complete_catalog() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let broken = Arc::new(AtomicBool::new(false));
    let flag = broken.clone();
    let (url, _, server) = server(move |method, params| {
        let body = if method == "search3" && flag.load(Ordering::SeqCst) {
            json!({"searchResult3":{"song":null}})
        } else {
            fixture(method, params)
        };
        (200, envelope(body))
    }).await;
    let session = session(url);
    let ticket = session.cache_store().unwrap().ticket("catalog");
    let mut app = App::new(session);
    app.catalog().await;
    let ids = |app: &App| app.state.library.all_tracks.iter()
        .map(|t| t.rating_key.clone()).collect::<Vec<_>>();
    let saved = || ticket.read::<Value>(Duration::from_secs(60))
        .unwrap().unwrap().value["tracks"].clone();
    let before = (ids(&app), saved());
    assert_eq!(before.0.len(), 3);
    assert_eq!(before.1.as_array().unwrap().len(), 3);
    broken.store(true, Ordering::SeqCst);
    app.catalog().await;
    server.abort();
    assert_eq!(ids(&app), before.0);
    assert_eq!(saved(), before.1);
}

#[tokio::test]
async fn integrity_album_recovers_empty_positive_count() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let broken = Arc::new(AtomicBool::new(false));
    let flag = broken.clone();
    let (url, _, server) = server(move |method, params| {
        let mut body = fixture(method, params);
        if method == "getAlbum" && flag.load(Ordering::SeqCst) {
            body["album"]["song"] = json!([]);
        }
        (200, envelope(body))
    }).await;
    let session = session(url);
    let key = session.key("album");
    let ticket = session.cache_store().unwrap().ticket(&format!("album-tracks:{key}"));
    let fetch = || session.fetch_album_tracks(&key);
    let ids = |rows: Vec<presa::library::models::Track>| rows.into_iter()
        .map(|t| t.rating_key).collect::<Vec<_>>();
    let before = ids(fetch().await.unwrap());
    assert_eq!(before.len(), 3);
    broken.store(true, Ordering::SeqCst);
    let after = ids(fetch().await.unwrap());
    server.abort();
    let disk = ticket.read::<Vec<presa::library::models::Track>>(Duration::from_secs(60))
        .unwrap().unwrap().value;
    assert_eq!(after, before);
    assert_eq!(ids(disk), before);
}

#[tokio::test]
async fn integrity_webdav_denied_self_is_not_empty() {
    use presa::library::{FolderLocation, FolderSource};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let source = FolderSource {
        id: "webdav".into(), name: "fixture".into(),
        location: FolderLocation::Webdav {
            url: format!("http://{}/music/", listener.local_addr().unwrap()),
            username: None, password_env: None,
        },
    };
    let task = tokio::spawn(async move {
        for _ in 0..2 {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            while !request.windows(4).any(|s| s == b"\r\n\r\n") {
                let mut bytes = [0; 4096];
                let n = socket.read(&mut bytes).await.unwrap();
                assert!(n > 0);
                request.extend_from_slice(&bytes[..n]);
            }
            let xml = r#"<d:multistatus xmlns:d="DAV:"><d:response><d:href>/music/</d:href><d:status>HTTP/1.1 403 Forbidden</d:status></d:response></d:multistatus>"#;
            let response = format!("HTTP/1.1 207 Multi-Status\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{xml}", xml.len());
            socket.write_all(response.as_bytes()).await.unwrap();
        }
    });
    let check = presa::library::check_webdav(&source, "").await;
    let listing = source.list("").await;
    task.await.unwrap();
    assert!(check.is_err() && listing.is_err(), "{check:?}, {listing:?}");
}
```
