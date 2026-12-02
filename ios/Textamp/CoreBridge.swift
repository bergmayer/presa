import AVFoundation
import Foundation
import OSLog
import UIKit

private final class UpdateSignal {
  let source: DispatchSourceUserDataAdd
  init(queue: DispatchQueue) {
    source = DispatchSource.makeUserDataAddSource(queue: queue)
  }
}

private func signalRustUpdate(_ context: UnsafeMutableRawPointer?) {
  guard let context else { return }
  Unmanaged<UpdateSignal>.fromOpaque(context).takeUnretainedValue().source.add(data: 1)
}

/// Every FFI call is serialized; shutdown cannot race a borrowed runtime handle.
final class CoreBridge: @unchecked Sendable {
  private let queue = DispatchQueue(label: "local.textamp.bridge", qos: .userInitiated)
  private var client: OpaquePointer?
  private var signal: UpdateSignal?
  private var lifecycle: UInt64 = 0
  private var visible = true
  private var playing = false
  private var drainScheduled = false
  private var lastDrain = DispatchTime(uptimeNanoseconds: 0)
  private let decoder = JSONDecoder()
  var onUpdate: (@Sendable (Update) -> Void)?
  var onFailure: (@Sendable (String) -> Void)?
  var onError: (@Sendable (String) -> Void)?

  func start() {
    queue.async { [self] in
      stop()
      awaitingFullModel = false
      lastDrain = DispatchTime(uptimeNanoseconds: 0)
      playing = false
      do { try configurePaths() } catch {
        onFailure?(error.localizedDescription)
        return
      }
      var error: UnsafeMutablePointer<CChar>?
      let options =
        ProcessInfo.processInfo.arguments.contains("--silent") ? "{\"silent\":true}" : "{}"
      let signal = UpdateSignal(queue: queue)
      signal.source.setEventHandler { [weak self] in self?.scheduleDrain() }
      signal.source.activate()
      self.signal = signal
      client = options.withCString { options in
        textamp_start(options, &error, { active in
          let session = AVAudioSession.sharedInstance()
          do {
            if active { try session.setCategory(.playback, mode: .default) }
            try session.setActive(active, options: active ? [] : .notifyOthersOnDeactivation)
            return true
          } catch {
            Logger(subsystem: "local.textamp.ios", category: "audio").error("Audio session activation=\(active) failed: \(error.localizedDescription, privacy: .public)")
            return false
          }
        }, Unmanaged.passUnretained(signal).toOpaque(), signalRustUpdate)
      }
      if let error {
        stop()
        onFailure?(String(cString: error))
        textamp_string_free(error)
        return
      }
    }
  }
  func send(_ command: [String: Any]) {
    guard let data = try? JSONSerialization.data(withJSONObject: command),
      let json = String(data: data, encoding: .utf8)
    else { return }
    queue.async { [self] in
      guard let client else { return }
      if let error = json.withCString({ textamp_send(client, $0) }) {
        onError?(String(cString: error))
        textamp_string_free(error)
      }
    }
  }
  func setVisible(_ visible: Bool) {
    queue.async { [self] in
      self.visible = visible
    }
  }
  func activityHistory() async -> String {
    await withCheckedContinuation { continuation in
      queue.async { [self] in
        let data = copy(textamp_activity_history()) ?? Data()
        continuation.resume(returning: String(decoding: data, as: UTF8.self))
      }
    }
  }
  func recordError(_ message: String) {
    queue.async { message.withCString { textamp_record_error($0) } }
  }
  func asset(_ id: String, completion: @escaping @Sendable (Data?) -> Void) {
    queue.async { [self] in
      guard let client else {
        completion(nil)
        return
      }
      let bytes = id.withCString { textamp_asset(client, $0) }
      completion(copy(bytes))
    }
  }
  func requestFullModel() {
    queue.async { [self] in requestFullModelOnQueue() }
  }
  private func requestFullModelOnQueue() {
    guard let client, !awaitingFullModel else { return }
    awaitingFullModel = true
    textamp_resync(client)
  }
  private var awaitingFullModel = false

  private func scheduleDrain() {
    guard client != nil, !drainScheduled else { return }
    let spacing: DispatchTimeInterval = .milliseconds(visible ? 80 : playing ? 500 : 0)
    let generation = lifecycle
    let deadline = lastDrain + spacing
    if deadline <= .now() {
      lastDrain = .now()
      poll()
      return
    }
    drainScheduled = true
    queue.asyncAfter(deadline: deadline) { [weak self] in
      guard let self, self.lifecycle == generation else { return }
      self.drainScheduled = false
      self.lastDrain = .now()
      self.poll()
    }
  }

  private func stop() {
    lifecycle &+= 1
    drainScheduled = false
    if let client { textamp_stop(client) }
    client = nil
    signal?.source.cancel()
    signal = nil
  }

  private func poll() {
    guard let client, let data = copy(textamp_drain(client)) else { return }
    do {
      let update = try decoder.decode(Update.self, from: data)
      if update.failed == true {
        stop()
        onFailure?(update.error ?? "Textamp stopped")
        return
      }
      if let player = update.player { playing = player.playing }
      if update.model != nil { awaitingFullModel = false }
      if update.modelRevision != nil || update.model != nil || update.player != nil || update.position != nil || update.lyrics != nil
        || update.visualization != nil || update.error != nil
        || update.searchEpoch != nil || update.externalSearch != nil || update.browserURL != nil
      {
        onUpdate?(update)
      }
    } catch {
      requestFullModelOnQueue()
      onError?("Could not read the library view: \(error.localizedDescription)")
    }
  }
  private func copy(_ bytes: TextampBytes) -> Data? {
    defer { textamp_bytes_free(bytes) }
    guard let data = bytes.data else { return nil }
    return Data(bytes: data, count: bytes.length)
  }
  private func configurePaths() throws {
    var support = try FileManager.default.url(
      for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
    var cache = try FileManager.default.url(
      for: .cachesDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
    if let argument = ProcessInfo.processInfo.arguments.first(where: {
      $0.hasPrefix("--test-profile=")
    }) {
      let name = String(argument.dropFirst("--test-profile=".count))
      guard !name.isEmpty,
        name.utf8.allSatisfy({
          (48...57).contains($0) || (65...90).contains($0)
            || (97...122).contains($0) || $0 == 45
        })
      else { throw CocoaError(.fileWriteInvalidFileName) }
      support = support.appendingPathComponent("Validation/\(name)")
      cache = cache.appendingPathComponent("Validation/\(name)")
    } else {
      // Validation profiles are disposable and separate from the normal library.
      for base in [support, cache] {
        let validation = base.appendingPathComponent("Validation", isDirectory: true)
        if FileManager.default.fileExists(atPath: validation.path) {
          do { try FileManager.default.removeItem(at: validation) } catch {
            Logger(subsystem: "local.textamp.ios", category: "validation")
              .error("Could not discard validation profile: \(error.localizedDescription)")
          }
        }
      }
    }
    for (key, url) in [
      ("XDG_CONFIG_HOME", support.appendingPathComponent("Config")),
      ("XDG_DATA_HOME", support.appendingPathComponent("Data")),
      ("XDG_STATE_HOME", support.appendingPathComponent("State")), ("XDG_CACHE_HOME", cache),
    ] {
      try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
      setenv(key, url.path, 1)
    }
  }
  deinit {
    stop()
  }
}
