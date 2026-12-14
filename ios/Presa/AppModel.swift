import Network
import OSLog
import Observation
import SwiftUI

@MainActor
@Observable
final class AppModel {
  var snapshot: Snapshot?
  var visualization: VisualizationFrame?
  var player: Player?
  var sessionFailed = false
  var error: String? {
    didSet {
      if let error { bridge.recordError(error) }
    }
  }
  var tab = "library"
  var libraryTab = "library"
  var sheet: String?
  var searchKeyboardRequested = false
  var settings = false
  var showsVisualizer = false
  var path: [String] = []
  // NavigationStack still draws the departing page during a pop animation.
  private var departingColumns: [Column] = []
  @ObservationIgnored var listOffsets: [String: (filter: String, offset: CGFloat)] = [:]

  func column(for id: String) -> Column? {
    snapshot?.columns.first { $0.id == id } ?? departingColumns.first { $0.id == id }
  }
  // UIKit can discard a NavigationStack push while its sheet is dismissing.
  private var librarySheetPresented = false
  let bridge = CoreBridge()
  private let network = NWPathMonitor()
  private var mediaSession: SystemMediaSession?
  private var iconTask: Task<Void, Never>?
  private var searchHandoff: Task<Void, Never>?
  private var modelRevision: UInt64?
  private var downloadTime: UIBackgroundTaskIdentifier = .invalid
  private var requestedDownloadTime = false

  init() {
    bridge.onUpdate = { [weak self] update in DispatchQueue.main.async { self?.apply(update) } }
    bridge.onFailure = { [weak self] message in
      DispatchQueue.main.async {
        guard let self else { return }
        self.updateDownloadTime(active: false)
        self.sessionFailed = true
        self.snapshot = nil
        self.modelRevision = nil
        self.error = message
      }
    }
    bridge.onError = { [weak self] error in DispatchQueue.main.async { self?.error = error } }
    mediaSession = SystemMediaSession(
      send: { [weak self] operation in self?.send("transport", ["operation": operation]) },
      seek: { [weak self] milliseconds in
        guard let self, let mediaId = player?.mediaId else { return }
        send("seek", ["milliseconds": milliseconds, "media_id": mediaId])
      },
      loadArtwork: { [bridge] id in
        await ArtworkCache.shared.image(id: id, mode: "auto", bridge: bridge)
      })
    bridge.start()
    network.pathUpdateHandler = { [weak self] path in
      Task { @MainActor in self?.send("connectivity", ["available": path.status == .satisfied]) }
    }
    network.start(queue: DispatchQueue(label: "presa.connectivity"))
  }
  var theme: AppTheme { snapshot?.theme ?? AppTheme() }
  var artworkMode: String { snapshot?.artworkMode ?? "auto" }
  var canPlay: Bool { player?.key != nil || snapshot?.queue.isEmpty == false }
  func retrySession() {
    error = nil
    sessionFailed = false
    bridge.start()
    send("host_visibility", ["foreground": UIApplication.shared.applicationState == .active])
  }
  private func endDownloadTime() {
    guard downloadTime != .invalid else { return }
    UIApplication.shared.endBackgroundTask(downloadTime)
    downloadTime = .invalid
  }
  private func updateDownloadTime(active: Bool) {
    guard active else {
      endDownloadTime()
      requestedDownloadTime = false
      return
    }
    guard !requestedDownloadTime else { return }
    requestedDownloadTime = true
    downloadTime = UIApplication.shared.beginBackgroundTask(withName: "Finish music downloads") { [weak self] in
      self?.endDownloadTime()
    }
  }
  func setActive(_ active: Bool) {
    if active && downloadTime == .invalid {
      requestedDownloadTime = false
      updateDownloadTime(active: snapshot?.downloadsActive == true)
    }
    bridge.setVisible(active)
    send("host_visibility", ["foreground": active])
    if ProcessInfo.processInfo.arguments.contains(where: { $0.hasPrefix("--test-profile=") }) {
      UIApplication.shared.isIdleTimerDisabled = active
    }
    if active, let snapshot {
      updateIcon(for: snapshot.theme.name)
    } else {
      iconTask?.cancel()
    }
  }
  func send(_ type: String, _ fields: [String: Any] = [:]) {
    bridge.send(fields.merging(["type": type]) { _, new in new })
  }
  func invoke(_ token: UInt64) { send("invoke", ["token": token]) }
  func search(showKeyboard: Bool = false) {
    searchKeyboardRequested = showKeyboard
    open("search")
  }
  func open(_ sheet: String) {
    send("sheet", ["sheet": sheet])
  }
  func utilitySheetDismissed() {
    // UIKit dismisses a document picker before its delegate delivers the selected URL.
    if sheet == "input", snapshot?.input?.fileMode != nil { return }
    if sheet != nil { closeSheet() }
  }
  func librarySheetAppeared() { librarySheetPresented = true }
  func librarySheetDidDismiss() {
    librarySheetPresented = false
    if let snapshot { updatePath(from: snapshot, animate: false) }
  }
  func closeSheet() {
    guard let destination = sheet ?? (settings ? "settings" : nil) else { return }
    var fields: [String: Any] = ["sheet": destination]
    if destination == "confirm" {
      fields["instance"] = snapshot?.confirmation?.instance
    } else if destination == "input" || destination == "save_playlist" {
      fields["instance"] = snapshot?.input?.instance
    }
    send("dismiss", fields)
  }
  func selectTab(_ tab: String) {
    if tab == "search" {
      search()
      return
    }
    if tab != "now_playing" { libraryTab = tab }
    self.tab = tab
    send("tab", ["tab": tab])
  }
  func dismissNowPlaying() { selectTab(libraryTab) }
  func setPath(_ next: [String]) {
    guard next.count < path.count, let owner = snapshot?.navigationOwner else { return }
    send("pop", ["depth": next.count, "owner": owner])
  }
  func popLibraryLevel(from rendered: [String], owner: String?, native: Bool = false) {
    guard !librarySheetPresented, !settings, sheet == nil, tab == "library", path == rendered,
      let owner, owner == snapshot?.navigationOwner,
      !rendered.isEmpty
    else { return }
    let next = Array(rendered.dropLast())
    // A completed UIKit pop has already changed the visible stack.
    if native { path = next }
    send("pop", ["depth": next.count, "owner": owner])
  }
  func transport(_ operation: String) { mediaSession?.perform(operation) }
  private func apply(_ update: Update) {
    if let frame = update.visualization { visualization = frame }
    if let error = update.error { self.error = error }
    if let url = update.browserURL {
      UIApplication.shared.open(url) { [weak self] opened in
        if !opened { Task { @MainActor in self?.error = "Could not open the browser." } }
      }
    }
    if update.searchEpoch != nil { searchHandoff?.cancel() }
    if let request = update.externalSearch {
      searchHandoff?.cancel()
      searchHandoff = Task { @MainActor in
        let opened = await request.open { url, appOnly in
          guard !Task.isCancelled else { return false }
          return await UIApplication.shared.open(url, options: appOnly ? [.universalLinksOnly: true] : [:])
        }
        if !Task.isCancelled && !opened { error = "Could not open \(request.label)." }
      }
    }
    let baseMatches = update.baseRevision == nil || update.baseRevision == modelRevision
    if !baseMatches {
      modelRevision = nil
      bridge.requestFullModel()
    }
    var incoming = baseMatches ? update.model : nil
    if let retained = update.retainedSections, !retained.isEmpty {
      if let snapshot, incoming?.libraryGeneration == snapshot.libraryGeneration,
        retained.allSatisfy({ $0 == "queue" || $0 == "history" })
      {
        if retained.contains("queue") {
          var queue = snapshot.queue
          for patch in update.queueUpdates ?? [] {
            guard queue.indices.contains(patch.offset), queue[patch.offset].id == patch.row.id else {
              modelRevision = nil
              bridge.requestFullModel()
              return
            }
            queue[patch.offset] = patch.row
          }
          incoming?.queue = queue
        }
        if retained.contains("history") { incoming?.history = snapshot.history }
      } else {
        incoming = nil
        modelRevision = nil
        bridge.requestFullModel()
      }
    }
    if incoming != nil { modelRevision = update.modelRevision }
    if let model = incoming, model != snapshot {
      let sameNavigationRoot = snapshot?.libraryNavigationId == model.libraryNavigationId
      if snapshot?.theme.name != model.theme.name {
        updateIcon(for: model.theme.name)
      }
      let oldColumns = snapshot?.columns ?? []
      let columnsChanged = oldColumns.map(\.id) != model.columns.map(\.id)
      let destinationChanged = columnsChanged || snapshot?.navigationOwner != model.navigationOwner
        || snapshot?.trackDetail != model.trackDetail
        || (model.trackDetail && snapshot?.detail?.id != model.detail?.id)
      if columnsChanged {
        let ids = Set(model.columns.map(\.id))
        departingColumns = snapshot?.libraryGeneration == model.libraryGeneration
          ? oldColumns.filter { !ids.contains($0.id) } : []
        listOffsets = listOffsets.filter { ids.contains($0.key) }
      }
      if !sameNavigationRoot { listOffsets.removeAll() }
      snapshot = model
      updateDownloadTime(active: model.downloadsActive == true)
      tab = model.tab
      if model.tab != "now_playing" { libraryTab = model.tab }
      settings = model.settingsOpen
      sheet = model.sheet == "settings" ? nil : model.sheet
      if !librarySheetPresented && destinationChanged {
        updatePath(from: model, animate: sameNavigationRoot || path.isEmpty)
      }
    }
    if baseMatches, let patches = update.columnUpdates {
      if var current = snapshot, Self.apply(patches, to: &current) {
        if !patches.isEmpty { snapshot = current }
        modelRevision = update.modelRevision
      } else {
        modelRevision = nil
        bridge.requestFullModel()
      }
    }
    if let lyrics = update.lyrics { snapshot?.lyricsView = lyrics }
    if let player = update.player, player != self.player {
      self.player = player
      mediaSession?.update(player)
    } else if let position = update.position, player != nil {
      player?.position = position
      mediaSession?.updatePosition(position)
    }
  }
  private func updatePath(from model: Snapshot, animate: Bool) {
    var next = model.columns.map(\.id)
    if model.trackDetail, let detail = model.detail { next.append("track:\(detail.id)") }
    if next != path {
      withAnimation(animate && !UIAccessibility.isReduceMotionEnabled ? .default : nil) {
        path = next
      }
    }
  }
  private static func apply(_ patches: [ColumnUpdate], to snapshot: inout Snapshot) -> Bool {
    for patch in patches {
      guard let index = snapshot.columns.firstIndex(where: { $0.id == patch.id }) else { return false }
      if let column = patch.column {
        guard column.id == patch.id else { return false }
        snapshot.columns[index] = column
      } else {
        guard let rows = patch.rows else { return false }
        for change in rows {
          guard snapshot.columns[index].rows.indices.contains(change.offset),
            snapshot.columns[index].rows[change.offset].id == change.row.id
          else { return false }
          snapshot.columns[index].rows[change.offset] = change.row
        }
      }
    }
    return true
  }
  private func updateIcon(for theme: String) {
    iconTask?.cancel()
    let name = theme == "system" ? nil : "AppIcon-\(theme)"
    iconTask = Task { @MainActor in
      do { try await Task.sleep(for: .milliseconds(500)) } catch { return }
      let app = UIApplication.shared
      guard app.applicationState == .active, app.supportsAlternateIcons,
        app.alternateIconName != name
      else { return }
      do { try await app.setAlternateIconName(name) } catch {
        Logger(subsystem: "local.textamp.ios", category: "appearance")
          .error("Could not update the app icon: \(error.localizedDescription)")
      }
    }
  }
}
