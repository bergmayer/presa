import SwiftUI

func timeLabel(_ milliseconds: Double) -> String {
  let seconds = max(0, Int(milliseconds / 1000))
  return seconds >= 3600
    ? String(format: "%d:%02d:%02d", seconds / 3600, (seconds / 60) % 60, seconds % 60)
    : String(format: "%d:%02d", seconds / 60, seconds % 60)
}
struct MiniPlayer: View {
  @Environment(AppModel.self) var model
  var body: some View {
    if let player = model.player {
      HStack(spacing: 12) {
        Button {
          model.selectTab("now_playing")
        } label: {
          HStack {
            Artwork(id: player.artwork).clipShape(RoundedRectangle(cornerRadius: 5))
              .playerBounds(.cover).frame(width: 40, height: 40)
            VStack(alignment: .leading) {
              Text(player.title).font(.subheadline.bold()).lineLimit(1).playerBounds(.title)
              if !player.artist.isEmpty {
                Text(player.artist).font(.caption).foregroundStyle(model.theme.muted).lineLimit(1).playerBounds(.artist)
              }
              if player.autoMix == true {
                Label("Auto-Mix", systemImage: "link").font(.caption).foregroundStyle(
                  model.theme.muted)
              }
              if let mode = model.snapshot?.queueMode, mode != "Manual Queue" {
                Label(mode, systemImage: "dot.radiowaves.left.and.right").font(.caption2).lineLimit(
                  1
                )
                .foregroundStyle(model.theme.muted)
              }
            }
            Spacer()
          }.contentShape(Rectangle())
        }.buttonStyle(.plain).accessibilityLabel("Now Playing, \(player.title)")
        Button {
          model.transport("play_pause")
        } label: {
          Image(systemName: player.playing ? "pause.fill" : "play.fill").font(.title3).playerBounds(.play).frame(
            width: 44, height: 44)
        }.accessibilityLabel(player.playing ? "Pause" : "Play").disabled(!model.canPlay)
        Button {
          model.transport("next")
        } label: {
          Image(systemName: "forward.end.fill").font(.title3).playerBounds(.next).frame(width: 44, height: 44)
        }.accessibilityLabel("Next Track").disabled(!model.canPlay)
      }.foregroundStyle(model.theme.text).padding(.horizontal, 12).padding(.vertical, 8)
        .background(
          model.theme.system ? AnyShapeStyle(.regularMaterial) : model.theme.playerCardFill,
          in: RoundedRectangle(cornerRadius: 22)
        )
        .overlay {
          RoundedRectangle(cornerRadius: 22).strokeBorder(
            model.theme.muted.opacity(0.16), lineWidth: 0.5)
        }
        .playerBounds(.surface)
        .padding(.horizontal, 12).padding(.vertical, 6)
        .accessibilityIdentifier("mini-player")

    }
  }
}
struct PlaybackSheetDetents: ViewModifier {
  @State private var height: PresentationDetent
  private let lowerHeight: PresentationDetent
  let dismiss: () -> Void
  @State private var startFrame: CGRect?

  init(startsHalfHeight: Bool = false, dismiss: @escaping () -> Void) {
    lowerHeight = startsHalfHeight ? .fraction(0.5) : .medium
    _height = State(initialValue: startsHalfHeight ? lowerHeight : .large)
    self.dismiss = dismiss
  }

  func body(content: Content) -> some View {
    GeometryReader { sheet in
      content.simultaneousGesture(
        DragGesture(minimumDistance: 16, coordinateSpace: .global)
          .onChanged { _ in
            if startFrame == nil { startFrame = sheet.frame(in: .global) }
          }
          .onEnded { drag in
            defer { startFrame = nil }
            guard let frame = startFrame,
                  drag.translation.height > abs(drag.translation.width) else { return }
            guard drag.startLocation.y < frame.minY + 80,
              drag.translation.height > frame.height * 0.64
                || drag.predictedEndTranslation.height > frame.height * 0.86 else { return }
            dismiss()
          })
    }
    .presentationDetents([lowerHeight, .large], selection: $height)
    .presentationContentInteraction(.resizes)
    .presentationDragIndicator(.visible)
  }
}

enum PlayerPart: Hashable {
  case surface, cover, title, artist, play, next, lowerControls
}

@Observable final class PlayerLayout {
  var frames: [PlayerPart: CGRect] = [:]
}

private extension EnvironmentValues {
  @Entry var playerExpansion: CGFloat = 1
  @Entry var lowerControlsTravel: CGFloat = 0
}

private struct EndpointInk: AnimatableModifier {
  var expansion: CGFloat
  var moving = false
  var animatableData: CGFloat {
    get { expansion }
    set { expansion = newValue }
  }
  func body(content: Content) -> some View {
    let endpoint = max(0, 1 - (1 - expansion) * 60)
    content.opacity(moving ? 1 - endpoint : endpoint)
  }
}

private struct MorphBackdrop: AnimatableModifier {
  var expansion: CGFloat
  var animatableData: CGFloat {
    get { expansion }
    set { expansion = newValue }
  }
  func body(content: Content) -> some View { content.opacity(min(1, (1 - expansion) * 4)) }
}

private struct PlayerBoundsReader: ViewModifier {
  let part: PlayerPart
  @Environment(\.playerExpansion) private var expansion
  @Environment(PlayerLayout.self) private var layout

  func body(content: Content) -> some View {
    content.modifier(EndpointInk(expansion: expansion)).onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { frame in
      if layout.frames[part] != frame { layout.frames[part] = frame }
    }
  }
}

private extension View {
  func playerBounds(_ part: PlayerPart) -> some View {
    modifier(PlayerBoundsReader(part: part))
  }
}

/// The sheet sheds its header space as its shared content moves into the transport.
struct TransportSurface: Shape {
  var expansion: CGFloat
  let destination: CGRect
  let bar: CGRect
  let compactContentTop: CGFloat?
  let expandedContentTop: CGFloat?

  var animatableData: CGFloat {
    get { expansion }
    set { expansion = newValue }
  }

  func path(in _: CGRect) -> Path {
    let bounds = destination
    let p = min(1, max(0, expansion))
    func mix(_ compact: CGFloat, _ expanded: CGFloat) -> CGFloat {
      compact + p * (expanded - compact)
    }
    var top = mix(bar.minY, bounds.minY)
    if let compactContentTop, let expandedContentTop {
      let compactInset = max(0, compactContentTop - bar.minY)
      let expandedInset = max(0, expandedContentTop - bounds.minY)
      // Keep the compact padding throughout the drag. Restore the extra header
      // space only near the expanded endpoint.
      top += max(0, expandedInset - compactInset) * (p - pow(p, 10))
    }
    let rect = CGRect(x: mix(bar.minX, bounds.minX), y: top,
                      width: mix(bar.width, bounds.width), height: max(0, mix(bar.maxY, bounds.maxY) - top))
    return RoundedRectangle(cornerRadius: 22).path(in: rect)
  }
}

private struct PlayerScrolled: PreferenceKey {
  static let defaultValue = false
  static func reduce(value: inout Bool, nextValue: () -> Bool) { value = value || nextValue() }
}

// Both finger input and automatic motion write the displayed fraction. This
// keeps nonlinear masks and label blends on the same path for either gesture.
@MainActor @Observable private final class TransportMotion {
  private(set) var progress: CGFloat = 0
  @ObservationIgnored private var link: CADisplayLink?
  @ObservationIgnored private var start: CFTimeInterval = 0
  @ObservationIgnored private var duration: CFTimeInterval = 0
  @ObservationIgnored private var from: CGFloat = 0
  @ObservationIgnored private var target: CGFloat = 0
  @ObservationIgnored private var completion: (() -> Void)?

  func cancel() {
    link?.invalidate()
    link = nil
    completion = nil
  }

  func drag(to value: CGFloat) {
    cancel()
    progress = min(1, max(0, value))
  }

  func settle(to value: CGFloat, reduced: Bool, completion: @escaping () -> Void) {
    if link != nil && target == value { return }
    cancel()
    guard progress != value else { completion(); return }
    from = progress
    target = value
    let fullDuration = value == 0 || from == 0 ? 0.28 : 0.55
    duration = reduced ? 0.15 : max(0.12, fullDuration * abs(value - from))
    start = CACurrentMediaTime()
    self.completion = completion
    let link = CADisplayLink(target: self, selector: #selector(tick(_:)))
    self.link = link
    link.add(to: .main, forMode: .common)
  }

  @objc private func tick(_ link: CADisplayLink) {
    let t = min(1, max(0, (link.targetTimestamp - start) / duration))
    progress = from + (target - from) * t * t * (3 - 2 * t)
    if t == 1 {
      progress = target
      let finished = completion
      cancel()
      finished?()
    }
  }
}

struct TransportPresentation: View {
  let expanded: Bool
  let lift: CGFloat
  @Binding var presenting: Bool
  let transport: [PlayerPart: CGRect]
  let size: CGSize
  let origin: CGPoint
  let destination: CGRect
  var inWorkspace = false
  let dismiss: () -> Void
  @State private var fullLayout = PlayerLayout()
  @Environment(AppModel.self) private var model
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State private var motion = TransportMotion()
  private var expansion: CGFloat { motion.progress }
  @State private var playerScrolled = false
  @State private var mayMinimize: Bool?
  @GestureState private var dragging = false

  private func settle(open: Bool) {
    if open { presenting = true }
    motion.settle(to: open ? 1 : 0, reduced: reduceMotion) {
      if !open && expansion == 0 && model.tab != "now_playing" {
        presenting = false
        fullLayout.frames.removeAll()
      }
    }
  }

  var body: some View {
    ZStack {
      if expanded || presenting {
        let full = fullLayout.frames.mapValues { $0.offsetBy(dx: -origin.x, dy: -origin.y) }
        VStack(spacing: 0) {
          if !inWorkspace {
            Button(action: dismiss) {
              Capsule().fill(model.theme.muted).frame(width: 36, height: 5)
                .frame(maxWidth: .infinity).frame(height: 24).contentShape(Rectangle())
            }
            .buttonStyle(.plain).accessibilityLabel("Minimize Now Playing")
          }
          NowPlayingNavigation(inWorkspace: inWorkspace, dismiss: dismiss)
        }
        .frame(width: destination.width, height: destination.height)
        .background(model.theme.baseFill)
        .environment(\.playerExpansion, reduceMotion ? 1 : expansion)
        .environment(\.lowerControlsTravel,
          max(0, (transport[.surface]?.maxY ?? 0) - (full[.lowerControls]?.minY ?? 0)))
        .environment(fullLayout)
        .position(x: destination.midX, y: destination.midY)
        .overlay {
          if let player = model.player {
            PlayerMorph(expansion: expansion, compact: transport,
              full: full,
              size: size, player: player, reduceMotion: reduceMotion)
              .allowsHitTesting(false).accessibilityHidden(true)
          }
        }
        .mask {
          if let bar = transport[.surface], !reduceMotion {
            let movingParts: [PlayerPart] = [.cover, .title, .artist, .play, .next]
            let measured = movingParts.filter { transport[$0] != nil && full[$0] != nil }
            TransportSurface(expansion: expansion, destination: destination, bar: bar,
              compactContentTop: measured.compactMap { transport[$0]?.minY }.min(),
              expandedContentTop: measured.compactMap { full[$0]?.minY }.min())
          } else { Rectangle() }
        }
        .opacity(reduceMotion ? expansion : 1)
        .onPreferenceChange(PlayerScrolled.self) { playerScrolled = $0 }
        .contentShape(Path(destination))
        .simultaneousGesture(
          DragGesture(minimumDistance: 16, coordinateSpace: .global)
            .updating($dragging) { _, active, _ in active = true }
            .onChanged { value in
              if mayMinimize == nil { mayMinimize = !playerScrolled || value.startLocation.y < origin.y + 64 }
              guard mayMinimize == true, value.translation.height > abs(value.translation.width) else { return }
              motion.drag(to: 1 - value.translation.height / max(1, size.height))
            }
            .onEnded { value in
              defer { mayMinimize = nil }
              guard mayMinimize == true else { return }
              let down = value.translation.height
              if down > abs(value.translation.width), down > 40,
                 down > size.height * 0.35 || value.velocity.height > 520 {
                dismiss()
              } else { settle(open: true) }
            })
        .accessibilityAddTraits(inWorkspace ? [] : .isModal)
        .accessibilityAction(.escape, dismiss)
      }
    }
    .onDisappear { motion.cancel() }
    .onChange(of: lift) { _, distance in
      guard !expanded else { return }
      if distance > 0, let bar = transport[.surface] {
        presenting = true
        motion.drag(to: distance / max(1, bar.minY))
      } else if presenting {
        settle(open: model.tab == "now_playing")
      }
    }
    // Lay out the destination before starting the interpolation on a tap.
    .onChange(of: expanded && (reduceMotion || model.player == nil || (fullLayout.frames[.cover] != nil && fullLayout.frames[.lowerControls] != nil)),
              initial: true) { _, ready in
      if ready || !expanded { settle(open: ready) }
    }
    .onChange(of: dragging) { _, active in
      if !active && model.tab == "now_playing" && expansion < 1 { settle(open: true) }
    }
  }
}

/// The moving cover, labels and controls use their actual bounds in both layouts.
private struct PlayerMorph: View {
  var expansion: CGFloat
  let compact: [PlayerPart: CGRect]
  let full: [PlayerPart: CGRect]
  let size: CGSize
  let player: Player
  let reduceMotion: Bool
  @Environment(AppModel.self) private var model

  @ScaledMetric(relativeTo: .subheadline) private var subheadlineSize: CGFloat = 15
  @ScaledMetric(relativeTo: .title2) private var titleSize: CGFloat = 22
  @ScaledMetric(relativeTo: .caption) private var captionSize: CGFloat = 12

  private func rect(_ part: PlayerPart) -> CGRect? {
    guard let a = compact[part], let b = full[part] else { return nil }
    func mix(_ x: CGFloat, _ y: CGFloat) -> CGFloat { x + expansion * (y - x) }
    return CGRect(x: mix(a.minX, b.minX), y: mix(a.minY, b.minY),
      width: mix(a.width, b.width), height: mix(a.height, b.height))
  }

  var body: some View {
    if !reduceMotion {
      ZStack(alignment: .topLeading) {
        model.theme.card.overlay { Rectangle().fill(model.theme.baseFill).opacity(expansion) }
          .modifier(MorphBackdrop(expansion: expansion))
          .mask(alignment: .top) {
            if let top = full[.lowerControls]?.minY, let bottom = compact[.surface]?.maxY {
              Rectangle().frame(height: max(0, top + (1 - expansion) * max(0, bottom - top)))
            } else { Rectangle() }
          }
        Group {
          if let cover = rect(.cover), let end = full[.cover], end.width > 0 {
            Artwork(id: player.artwork).frame(width: end.width, height: end.height)
              .clipShape(RoundedRectangle(cornerRadius: 14))
              .scaleEffect(cover.width / end.width)
              .position(x: cover.midX, y: cover.midY)
          }
          movingLabel(.title, text: player.title)
          movingLabel(.artist, text: player.artist)
          ForEach([PlayerPart.play, .next], id: \.self) { part in
            if let frame = rect(part), let end = full[part], end.height > 0 {
              Image(systemName: part == .next ? "forward.end.fill" : player.playing ? "pause.fill" : "play.fill")
                .font(.system(size: max(1, end.height * 0.83)))
                .scaleEffect(frame.height / end.height)
                .foregroundStyle(model.theme.text)
                .position(x: frame.midX, y: frame.midY)
            }
          }
        }
        .modifier(EndpointInk(expansion: expansion, moving: true))
      }
      .frame(width: size.width, height: size.height)
    }
  }

  // Keep each label typeset at its endpoint width so the animation cannot change its line breaks.
  @ViewBuilder private func movingLabel(_ part: PlayerPart, text: String) -> some View {
    if !text.isEmpty, let start = compact[part], let end = full[part], let frame = rect(part) {
      let isTitle = part == .title
      let small = isTitle ? subheadlineSize : captionSize
      let large = isTitle ? titleSize : subheadlineSize
      let pointSize = small + expansion * (large - small)
      let blend = min(1, max(0, (expansion - 0.35) / 0.3))
      ZStack {
        Text(text)
          .font(isTitle ? .subheadline.bold() : .caption)
          .lineLimit(1)
          .frame(width: start.width + 1)
          .scaleEffect(pointSize / small)
          .opacity(1 - blend)
        Text(text)
          .font(isTitle ? .title2.bold() : .subheadline)
          .multilineTextAlignment(.center)
          .frame(width: end.width + 1, height: end.height + 1)
          .scaleEffect(pointSize / large)
          .opacity(blend)
      }
      .foregroundStyle(isTitle ? model.theme.text : model.theme.muted)
      .position(x: frame.midX, y: frame.midY)
    }
  }

}

struct NowPlayingNavigation: View {
  @Environment(AppModel.self) var model
  var inWorkspace = false
  var dismiss: (() -> Void)? = nil
  var body: some View {
    NavigationStack {
      NowPlayingScreen(inWorkspace: inWorkspace).toolbar {
        SheetDismissToolbarItem(label: "Close Now Playing") {
          if let dismiss { dismiss() } else { model.dismissNowPlaying() }
        }
      }
    }
  }
}
struct NowPlayingScreen: View {
  @Environment(AppModel.self) var model
  @Environment(\.dynamicTypeSize) private var dynamicTypeSize
  @Environment(\.playerExpansion) private var expansion
  @Environment(\.lowerControlsTravel) private var lowerControlsTravel
  @Environment(PlayerLayout.self) private var layout
  var inWorkspace = false
  var body: some View {
    Group {
      if let player = model.player {
        GeometryReader { content in
          let available = max(0, content.size.width - 48)
          let horizontal =
            !dynamicTypeSize.isAccessibilitySize
            && ((inWorkspace && available >= 720)
              || (available >= 500 && content.size.width > content.size.height * 1.3))
          ScrollView {
            VStack(spacing: 0) {
              PlayerArrangement(
                availableHeight: max(0, content.size.height - 16), horizontal: horizontal
              ) {
                Color.clear.aspectRatio(1, contentMode: .fit)
                  .overlay {
                    Artwork(id: player.artwork).clipShape(RoundedRectangle(cornerRadius: 14))
                      .playerBounds(.cover)
                  }
                  .accessibilityElement(children: .ignore).accessibilityLabel("Album artwork")
                  .accessibilityIdentifier("now-playing-artwork")
                  .shadow(color: .black.opacity(0.12), radius: 12, y: 5)
                controls(player, horizontal: horizontal)
              }
              .clipped()
              .padding(.horizontal, 16).padding(.vertical, 8)
              .frame(maxWidth: horizontal ? 1200 : 720)
              .frame(maxWidth: .infinity)
              .frame(minHeight: content.size.height, alignment: .top)
              .background(GeometryReader { section in
                Color.clear.preference(key: PlayerScrolled.self,
                  value: section.frame(in: .named("playing-scroll")).minY < -2)
              })
              ActivityStatus()
            }
          }
          .accessibilityIdentifier("playing-scroll")
          .coordinateSpace(name: "playing-scroll")
        }
      } else {
        ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
      }
    }.background(model.theme.baseFill)
      .navigationTitle("Now Playing").navigationBarTitleDisplayMode(
        .inline
      )
  }
  private func controls(_ player: Player, horizontal: Bool) -> some View {
    VStack(spacing: horizontal ? 4 : 12) {
      VStack(spacing: 0) {
        Button {
          model.send("metadata", ["target": "track"])
        } label: {
          Text(player.title).font(.title2.bold()).multilineTextAlignment(.center).playerBounds(.title).frame(
            minHeight: 44)
        }.foregroundStyle(model.theme.text).disabled(player.key == nil)
        let layout =
          dynamicTypeSize.isAccessibilitySize
          ? AnyLayout(VStackLayout(spacing: 0)) : AnyLayout(HStackLayout(spacing: 8))
        layout {
          Button {
            model.send("metadata", ["target": "artist"])
          } label: {
            Text(player.artist).lineLimit(dynamicTypeSize.isAccessibilitySize ? nil : 1).playerBounds(.artist)
              .frame(minHeight: 44)
          }
          if !dynamicTypeSize.isAccessibilitySize && player.key != nil {
            Text("·").accessibilityHidden(true)
          }
          Button {
            model.send("metadata", ["target": "album"])
          } label: {
            Text(player.album).lineLimit(dynamicTypeSize.isAccessibilitySize ? nil : 1).frame(
              minHeight: 44)
          }
        }.font(.subheadline).foregroundStyle(model.theme.muted)
        if let artist = player.albumArtist {
          Text("Album Artist: \(artist)").font(.subheadline).foregroundStyle(model.theme.muted)
        }
      }
      PlaybackTransportControls(player: player, horizontal: horizontal)
      VStack(spacing: horizontal ? 4 : 12) {
        playbackMode(player)
        PlaybackWaveform(player: player, height: horizontal ? 44 : 64)
        playerTools(player)
      }
      .offset(y: (1 - expansion) * lowerControlsTravel)
      // Measure the stationary layout slot, outside the moving content.
      .background {
        Color.clear.onGeometryChange(for: CGRect.self) { $0.frame(in: .global) } action: { frame in
          layout.frames[.lowerControls] = frame
        }
      }
    }
  }
  @ViewBuilder private func playbackMode(_ player: Player) -> some View {
    if player.autoMix == true {
      Label("Auto-Mix", systemImage: "link").font(.caption)
        .foregroundStyle(model.theme.muted)
    }
    if let mode = model.snapshot?.queueMode, mode != "Manual Queue" {
      Label(mode, systemImage: "dot.radiowaves.left.and.right").font(.caption)
        .foregroundStyle(model.theme.muted)
    }
  }
  private func playerTools(_ player: Player) -> some View {
    HStack(spacing: 8) {
      Button {
        model.open("lyrics")
      } label: {
        ActionIcon(Image(systemName: "quote.bubble"), targetSize: 44)
      }
      .accessibilityLabel("Lyrics").disabled(!(player.lyricsAvailable ?? (player.key != nil)))
      Button {
        if let id = player.mediaId, let favorite = player.favorite {
          model.send("favorite_playing", ["media_id": id, "starred": !favorite])
        }
      } label: {
        ActionIcon(Image(systemName: player.favorite == true ? "heart.fill" : "heart"), targetSize: 44)
      }
      .accessibilityLabel(player.favorite == true ? "Unfavorite Track" : "Favorite Track")
      .disabled(player.favorite == nil || player.favoriteBusy == true)
      Button {
        model.showsVisualizer = true
      } label: {
        ActionIcon(Image(systemName: "waveform.path.ecg"), targetSize: 44)
      }.accessibilityLabel("Visualizer").disabled(player.key == nil)
      Button { model.open("track_info") } label: {
        ActionIcon(Image(systemName: "info.circle"), targetSize: 44)
      }.accessibilityLabel("Track Info").disabled(player.key == nil)
      Button { model.open("related") } label: {
        ActionIcon(Image("SimilarTracks"), targetSize: 44)
      }.accessibilityLabel("Similar Tracks").disabled(player.key == nil)
    }.foregroundStyle(model.theme.muted)
  }
}
private struct VisualizerOrientation: UIViewRepresentable {
  final class Host: UIView {
    weak var presentingWindow: UIWindow?
    var previous: UIInterfaceOrientation = .unknown

    override func didMoveToWindow() {
      super.didMoveToWindow()
      guard let window, presentingWindow == nil, let scene = window.windowScene else { return }
      presentingWindow = window
      if #available(iOS 26, *) { previous = scene.effectiveGeometry.interfaceOrientation }
      else { previous = scene.interfaceOrientation }
      HomeActionDelegate.visualizerWindow = window
      request(.landscape, in: window)
    }

    func restore() {
      guard let window = presentingWindow, HomeActionDelegate.visualizerWindow === window else { return }
      HomeActionDelegate.visualizerWindow = nil
      if previous != .unknown { request(UIInterfaceOrientationMask(rawValue: 1 << previous.rawValue), in: window) }
    }

    private func request(_ orientations: UIInterfaceOrientationMask, in window: UIWindow) {
      var controller = window.rootViewController
      while let current = controller {
        current.setNeedsUpdateOfSupportedInterfaceOrientations()
        controller = current.presentedViewController
      }
      // Windowed iPad scenes can keep their geometry. The visualizer also fits those windows below.
      window.windowScene?.requestGeometryUpdate(.iOS(interfaceOrientations: orientations)) { _ in }
    }
  }
  func makeUIView(context: Context) -> Host {
    let view = Host()
    view.isUserInteractionEnabled = false
    return view
  }
  func updateUIView(_ view: Host, context: Context) {}
  static func dismantleUIView(_ view: Host, coordinator: ()) { view.restore() }
}

struct PlaybackVisualizer: View {
  @Environment(AppModel.self) var model
  @Environment(\.scenePhase) private var phase
  @Environment(\.dismiss) private var dismiss
  @State private var mode = "Waveform"

  var body: some View {
    GeometryReader { space in
      let size = space.size
      let rotate = size.height > size.width
      controls.frame(width: rotate ? size.height : size.width, height: rotate ? size.width : size.height)
        .rotationEffect(.degrees(rotate ? 90 : 0))
        .position(x: size.width / 2, y: size.height / 2)
    }.background(VisualizerOrientation()).background(model.theme.bg)
  }

  private var controls: some View {
    NavigationStack {
      VStack {
        if let frame = model.visualization {
          Menu {
            Picker("Visualization", selection: $mode) {
              ForEach(frame.choices, id: \.self) { choice in Text(choice).tag(choice).disabled(frame.unavailable.contains(choice)) }
            }
          } label: {
            Label(mode, systemImage: "chevron.down").labelStyle(.titleAndIcon)
              .lineLimit(1).fixedSize().frame(minHeight: 44)
          }.fixedSize().layoutPriority(1).accessibilityIdentifier("Visualization")
          if frame.mode == mode, let message = frame.message {
            Spacer()
            Text(message).foregroundStyle(model.theme.muted)
            Spacer()
          } else if frame.mode == mode {
            Canvas { context, size in
              draw(frame, context: context, size: size)
            }.background(Color.black).accessibilityElement(children: .ignore).accessibilityLabel(mode).accessibilityIdentifier("visualizer-\(mode)")
          } else { ProgressView() }
        } else { ProgressView() }
      }.frame(maxWidth: .infinity, maxHeight: .infinity).padding()
        .background(model.theme.bg).navigationTitle("Visualizer")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { Button("Done") { dismiss() } }
        .onChange(of: mode, initial: true) { _, _ in update() }
        .onChange(of: phase) { _, _ in update() }
        .onDisappear { model.send("visualizer") }
    }
  }

  private func update() {
    model.send("visualizer", phase == .active ? ["mode": mode] : [:])
  }

  // The desktop spectral display uses HSL with hue and lightness driven by intensity.
  private static let spectral = (0...255).map { bin -> Color in
    let level = Double(bin) / 255
    let lightness = 0.04 + level * 0.6
    let brightness = lightness + 0.8 * min(lightness, 1 - lightness)
    return Color(hue: 0.7 * (1 - level), saturation: 2 * (1 - lightness / brightness), brightness: brightness)
  }

  private func draw(_ frame: VisualizationFrame, context: GraphicsContext, size: CGSize) {
    let width = size.width, height = size.height
    let blue = Color(red: 0, green: 122 / 255, blue: 1)
    let green = Color(red: 52 / 255, green: 199 / 255, blue: 89 / 255)
    func bars(_ values: [Double], centered: Bool) {
      let step = width / CGFloat(max(1, values.count))
      let progress = centered ? (model.player?.position ?? 0) / max(1, model.player?.duration ?? 0) : 0
      for (i, value) in values.enumerated() {
        let h = max(1, CGFloat(value) * height)
        let rect = CGRect(x: CGFloat(i) * step, y: centered ? (height - h) / 2 : height - h,
          width: max(1, step - 1), height: h)
        let color = centered
          ? (Double(i) <= progress * Double(values.count) ? blue : Color(red: 142 / 255, green: 142 / 255, blue: 147 / 255))
          : Self.spectral[Int((value * 255).rounded())]
        context.fill(Path(rect), with: .color(color))
      }
    }
    switch frame.mode {
    case "Waveform": bars(frame.waveform ?? [], centered: true)
    case "Spectrum": bars((frame.spectra?.first ?? []).map { Double($0) / 255 }, centered: false)
    case "Spectrogram":
      let frames = frame.spectra ?? []
      let dx = width / CGFloat(max(1, frames.count))
      for (x, bins) in frames.enumerated() {
        let dy = height / CGFloat(max(1, bins.count))
        for (y, bin) in bins.enumerated() where bin > 0 {
          let rect = CGRect(x: CGFloat(x) * dx, y: height - CGFloat(y + 1) * dy, width: dx + 0.5, height: dy + 0.5)
          context.fill(Path(rect), with: .color(Self.spectral[Int(bin)]))
        }
      }
    case "Landscape":
      let frames = frame.spectra ?? []
      for (row, bins) in frames.enumerated() {
        var path = Path()
        for (bin, value) in bins.enumerated() {
          let point = CGPoint(x: CGFloat(bin) * width / CGFloat(max(1, bins.count - 1)),
            y: height * (0.25 + 0.75 * CGFloat(row) / CGFloat(max(1, frames.count - 1)) - 0.25 * CGFloat(value) / 255))
          if bin == 0 { path.move(to: point) } else { path.addLine(to: point) }
        }
        context.stroke(path, with: .color(Self.spectral[80 + row * 150 / max(1, frames.count)]), lineWidth: 1)
      }
    case "Vectorscope":
      let side = min(width, height)
      var path = Path()
      for (i, pair) in (frame.points ?? []).enumerated() where pair.count == 2 {
        let point = CGPoint(x: width / 2 + CGFloat(pair[1]) * side / 2,
          y: height / 2 - CGFloat(pair[0]) * side / 2)
        if i == 0 { path.move(to: point) } else { path.addLine(to: point) }
      }
      context.stroke(path, with: .color(green), lineWidth: 1)
    case "Meters":
      for (channel, amplitude) in (frame.rms ?? []).enumerated() {
        let y = height * CGFloat(channel + 1) / 3
        func x(_ amplitude: Double) -> CGFloat {
          width * CGFloat(max(0, min(1, (20 * log10(max(amplitude, 0.001)) + 60) / 60)))
        }
        let end = x(amplitude)
        for (start, limit, color) in [(0.0, 0.8, green), (0.8, 0.95, Color(red: 1, green: 0.8, blue: 0)), (0.95, 1.0, Color(red: 1, green: 69 / 255, blue: 58 / 255))] {
          let left = width * start, right = min(end, width * limit)
          if right > left {
            context.fill(Path(CGRect(x: left, y: y, width: right - left, height: 12)), with: .color(color))
          }
        }
        if let peaks = frame.peak, peaks.indices.contains(channel) {
          context.fill(Path(CGRect(x: min(width - 2, x(peaks[channel])), y: y, width: 2, height: 12)), with: .color(.white))
        }
        context.draw(Text(channel == 0 ? "L" : "R").foregroundStyle(.white), at: CGPoint(x: 0, y: y - 12), anchor: .leading)
      }
    default: break
    }
  }
}

/// Give spare height to the cover. With very tall controls, keep the cover visible and let the page scroll.
private struct PlayerArrangement: Layout {
  let availableHeight: CGFloat
  let horizontal: Bool
  private func dimensions(_ width: CGFloat, _ subviews: Subviews) -> (CGFloat, CGSize, CGFloat) {
    let gap: CGFloat = horizontal ? 32 : 12
    let wideSide = min(availableHeight, width * 0.52, max(0, width - gap - 264))
    let controls = subviews[1].sizeThatFits(
      .init(width: horizontal ? max(0, width - wideSide - gap) : width, height: nil))
    let side = horizontal ? wideSide : min(width, max(availableHeight * 0.48, availableHeight - controls.height - gap))
    return (side, controls, side > 0 ? gap : 0)
  }
  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    let width = proposal.width ?? 0
    let (side, controls, gap) = dimensions(width, subviews)
    return CGSize(
      width: width, height: horizontal ? max(side, controls.height) : side + gap + controls.height)
  }
  func placeSubviews(
    in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
  ) {
    let (side, controls, gap) = dimensions(bounds.width, subviews)
    subviews[0].place(
      at: CGPoint(x: horizontal ? bounds.minX + side / 2 : bounds.midX, y: bounds.minY),
      anchor: .top,
      proposal: .init(width: side, height: side))
    subviews[1].place(
      at: CGPoint(
        x: horizontal ? bounds.minX + side + gap : bounds.minX,
        y: horizontal ? bounds.minY : bounds.minY + side + gap),
      proposal: .init(width: horizontal ? controls.width : bounds.width, height: controls.height))
  }
}

private struct PlaybackTransportControls: View {
  @Environment(AppModel.self) var model
  let player: Player
  let horizontal: Bool
  var body: some View {
    HStack(spacing: 48) {
      Button {
        model.transport("previous")
      } label: {
        Image(systemName: "backward.end.fill").font(.system(size: 28)).frame(
          width: 52, height: horizontal ? 48 : 52)
      }.accessibilityLabel("Previous Track")
      Button {
        model.transport("play_pause")
      } label: {
        Image(systemName: player.playing ? "pause.fill" : "play.fill").font(
          .system(size: 42)
        )
        .playerBounds(.play).frame(width: 64, height: horizontal ? 48 : 64)
      }.accessibilityLabel(player.playing ? "Pause" : "Play")
        .accessibilityIdentifier("now-playing-toggle")
      Button {
        model.transport("next")
      } label: {
        Image(systemName: "forward.end.fill").font(.system(size: 28)).playerBounds(.next).frame(
          width: 52, height: horizontal ? 48 : 52)
      }.accessibilityLabel("Next Track")
    }.foregroundStyle(model.theme.text).disabled(!model.canPlay)
  }
}

struct QueueScreen: View {
  @Environment(AppModel.self) var model
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State private var editMode = EditMode.inactive
  var dockVisible: Binding<Bool>? = nil
  var dockHistory: Binding<Bool>? = nil
  private var docked: Bool { dockVisible != nil }
  private var historySelection: Binding<Bool> {
    dockHistory ?? Binding(get: { model.snapshot?.dockedQueue == "history" },
      set: { model.send("dock_queue", ["history": $0]) })
  }
  private var history: Bool { historySelection.wrappedValue }
  var rows: [MusicRow] { model.snapshot?.queue ?? [] }
  var body: some View {
    Group {
      if let dockVisible {
        HStack(spacing: 0) {
          if dockVisible.wrappedValue {
            VStack(spacing: 0) {
              HStack {
                if editMode.isEditing && !history {
                  Button("Done", action: toggleEditing)
                    .accessibilityIdentifier("tablet-queue-done")
                }
                Spacer()
                Text(history ? "History" : "Next").font(.headline)
                  .accessibilityAddTraits(.isHeader)
              }.padding(.horizontal, 12).frame(height: 44)
                .background(model.theme.columnHeader)
              Rectangle().fill(model.theme.columnDivider).frame(height: 1)
              entries.listStyle(.plain)
            }.accessibilityElement(children: .contain)
              .accessibilityIdentifier("tablet-queue-panel")
          }
          queueRail(dockVisible)
        }
      } else {
        phoneQueue
      }
    }
    .background(model.theme.baseFill)
    .animation(reduceMotion ? nil : .easeInOut(duration: 0.2), value: rows.map(\.id))
    .onChange(of: rows.isEmpty) { _, empty in if empty { editMode = .inactive } }
  }

  @ViewBuilder private var entries: some View {
      if history {
        List(model.snapshot?.history ?? []) { entry in
          HStack(spacing: docked ? 4 : 10) {
            Button {
              model.send("history_track", ["id": entry.id, "operation": "play"])
            } label: {
              Image(systemName: "play.fill").frame(width: 44, height: 44)
            }.buttonStyle(.borderless).accessibilityLabel("Play \(entry.title)")
            Button {
              model.send("history_track", ["id": entry.id, "operation": "details"])
            } label: {
              VStack(alignment: .leading, spacing: 5) {
                Text(entry.title).foregroundStyle(model.theme.text)
                Text("\(entry.artist) · \(entry.album)").font(.subheadline).foregroundStyle(model.theme.muted)
              }.frame(maxWidth: .infinity, alignment: .leading)
            }.buttonStyle(.plain)
          }.listRowInsets(docked ? EdgeInsets(top: 2, leading: 2, bottom: 2, trailing: 4) : nil).listRowBackground(model.theme.libraryRowBackground(0))
            .contextMenu {
              Button("Play Next", systemImage: "text.insert") {
                model.send("history_track", ["id": entry.id, "operation": "next"])
              }
            }
            .disabled(entry.available == false)
        }.scrollContentBackground(.hidden)
          .overlay {
            if model.snapshot?.history?.isEmpty == true {
              ContentUnavailableView("History is empty", systemImage: "clock.arrow.circlepath")
            }
          }
      } else {
      List {
          ForEach(rows) { row in
            HStack(spacing: docked ? 4 : 10) {
              Button {
                model.send("queue_play", ["index": row.index, "key": row.key])
              } label: {
                Image(
                  systemName: row.selected && model.player?.playing == true
                    ? "speaker.wave.2.fill" : "play.fill"
                ).frame(width: 44, height: 44)
              }.buttonStyle(.borderless).accessibilityLabel("Play \(row.title)")
                .accessibilityValue(row.selected ? "Now Playing" : "")
              Button {
                if let details = row.details { model.invoke(details.token) }
              } label: {
                VStack(alignment: .leading, spacing: 5) {
                  Text(row.title).lineLimit(2).foregroundStyle(model.theme.text)
                  Text(row.subtitle).font(.subheadline).lineLimit(2).foregroundStyle(model.theme.muted)
                }.frame(maxWidth: .infinity, alignment: .leading)
              }.buttonStyle(.plain)
            }.padding(.vertical, 6).listRowInsets(docked ? EdgeInsets(top: 2, leading: 2, bottom: 2, trailing: 4) : nil).listRowBackground(
              row.selected ? model.theme.tint.opacity(0.16) : model.theme.libraryRowBackground(0)
            )
            .swipeActions {
              Button(role: .destructive) {
                model.send("queue_remove", ["index": row.index, "key": row.key])
              } label: {
                Label("Remove", systemImage: "trash")
              }
            }
            .contextMenu {
              Button("Play", systemImage: "play") {
                model.send("queue_play", ["index": row.index, "key": row.key])
              }
              if let details = row.details {
                Button("Track Details", systemImage: "info.circle") { model.invoke(details.token) }
              }
              if row.details != nil { Divider() }
              if row.index > 0 {
                Button("Remove Above", systemImage: "arrow.up", role: .destructive) {
                  model.send("queue_remove_side", ["index": row.index, "key": row.key, "above": true])
                }
              }
              if row.index + 1 < (model.snapshot?.queue.count ?? 0) {
                Button("Remove Below", systemImage: "arrow.down", role: .destructive) {
                  model.send("queue_remove_side", ["index": row.index, "key": row.key, "above": false])
                }
              }
              Button("Remove", systemImage: "trash", role: .destructive) {
                model.send("queue_remove", ["index": row.index, "key": row.key])
              }
            }
          }
          .onMove { offsets, to in
            guard let from = offsets.first else { return }
            move(from: from, to: to)
          }
          .onDelete { offsets in
            for index in offsets.sorted(by: >) {
              let row = rows[index]
              model.send("queue_remove", ["index": index, "key": row.key])
            }
          }
        }.environment(\.editMode, $editMode).scrollContentBackground(.hidden).background(model.theme.baseFill)
          .overlay {
            if rows.isEmpty {
              ContentUnavailableView("Queue is empty", systemImage: "music.note.list")
            }
          }
      }
  }

  private var phoneQueue: some View {
    VStack(spacing: 0) {
      Picker("Queue", selection: historySelection) {
        Text("Next").tag(false)
        Text("History").tag(true)
      }.pickerStyle(.segmented).padding(.horizontal)
      entries
    }
      .navigationTitle("Play Queue").navigationBarTitleDisplayMode(.large)
      .toolbar {
        if !history {
          ToolbarItem(placement: .topBarLeading) {
            Button(editMode.isEditing ? "Done" : "Edit Queue",
                   systemImage: editMode.isEditing ? "checkmark" : "pencil", action: toggleEditing)
              .labelStyle(.iconOnly)
              .disabled(rows.isEmpty)
          }
        }
        ToolbarItemGroup(placement: .topBarTrailing) {
          if history {
            Button("Clear History", role: .destructive) { model.send("clear_history") }
              .disabled(model.snapshot?.history?.isEmpty != false)
          } else {
            queueType
            QueueToolsMenu(
              tools: model.snapshot?.tools ?? [], invoke: model.invoke,
              edit: nil,
              canEdit: !rows.isEmpty
            ).equatable()
          }
        }
      }
  }

  private func queueRail(_ visible: Binding<Bool>) -> some View {
    let open = visible.wrappedValue
    let clear = model.snapshot?.tools.first(where: { $0.controlId == "queue-tool:ClearQueue" })
    return VStack(spacing: 0) {
      ForEach([false, true], id: \.self) { tab in
        let selected = open && history == tab
        TabletRailButton(
          label: tab ? "Listening History" : "Playing Next",
          glyph: .pane((tab ? "PaneHistory" : "PaneQueue") + (selected ? "Open" : "Closed")),
          selected: selected
        ) {
          if selected { visible.wrappedValue = false } else { dockHistory?.wrappedValue = tab }
        }.accessibilityIdentifier(tab ? "tablet-queue-history" : "tablet-queue-next")
      }
      Divider().padding(.horizontal, 12).padding(.vertical, 4)
      TabletRailButton(label: "Settings", glyph: .system("gearshape")) { model.open("settings") }
      TabletRailButton(label: "Search", glyph: .system("magnifyingglass")) { model.search() }
      TabletRailButton(label: "Command Palette", glyph: .system("command")) { model.open("palette") }
      TabletRailButton(label: "Switch Library", glyph: .system("books.vertical")) {
        model.open("library_picker")
      }
      LibraryRadioButton(compact: true)
      Spacer(minLength: 0)
      queueType
      QueueToolsMenu(
        tools: model.snapshot?.tools ?? [], invoke: model.invoke,
        edit: editMode.isEditing ? nil : {
          dockHistory?.wrappedValue = false
          toggleEditing()
        },
        canEdit: !rows.isEmpty,
        rail: true
      )
      if open {
        TabletRailButton(label: history ? "Clear History" : "Clear Queue", glyph: .system("trash")) {
          if history { model.send("clear_history") }
          else if let clear { model.invoke(clear.token) }
        }
        .disabled(history ? model.snapshot?.history?.isEmpty != false : clear == nil || clear?.disabled != nil)
      }
    }
    .foregroundStyle(model.theme.text)
    .frame(width: tabletRailWidth)
    .background(model.theme.baseFill)
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("tablet-queue-rail")
  }

  private func toggleEditing() {
    withAnimation(reduceMotion ? nil : .default) {
      editMode = editMode.isEditing ? .inactive : .active
    }
  }
  private var queueType: some View {
    Menu {
      ForEach(["Queue type", "Playback"], id: \.self) { group in
        Section(group) {
          ForEach((model.snapshot?.queueModes ?? []).filter { $0.group == group }) { choice in
            Button {
              if choice.active != true { model.invoke(choice.token) }
            } label: {
              if choice.active == true {
                Label(choice.label, systemImage: "checkmark")
              } else {
                Text(choice.label)
              }
            }.disabled(choice.disabled != nil)
          }
        }
      }
    } label: {
      let icon = Image(systemName: "list.bullet.rectangle").overlay(alignment: .topTrailing) {
        if let mode = model.snapshot?.queueMode, mode != "Manual Queue" {
          Circle().fill(model.theme.tint).frame(width: 6, height: 6).offset(x: 6, y: -4)
        }
      }
      if docked { icon.frame(width: 44, height: 44).contentShape(Rectangle()) }
      else { icon }
    }
      .menuIndicator(.hidden)
      .accessibilityLabel("Queue Type")
      .accessibilityValue(model.snapshot?.queueMode ?? "Manual Queue")
  }
  private func move(from: Int, to: Int) {
    model.send("queue_move", ["from": from, "to": to, "keys": rows.map(\.key)])
  }
}
private struct QueueToolsMenu: View, Equatable {
  let tools: [CommandButton]
  let invoke: (UInt64) -> Void
  let edit: (() -> Void)?
  let canEdit: Bool
  var rail = false
  static func == (lhs: Self, rhs: Self) -> Bool {
    lhs.tools == rhs.tools && lhs.canEdit == rhs.canEdit && lhs.rail == rhs.rail
      && (lhs.edit == nil) == (rhs.edit == nil)
  }
  var body: some View {
    Menu {
      if let edit {
        Button("Edit Queue", systemImage: "pencil", action: edit)
          .disabled(!canEdit)
        Divider()
      }
      let groups = tools.menuSections
      ForEach(groups.indices, id: \.self) { index in
        Section {
          ForEach(groups[index]) { tool in
        Button(role: tool.controlId == "queue-tool:ClearQueue" ? .destructive : nil) {
          invoke(tool.token)
        } label: {
          Label {
            Text(tool.label)
          } icon: {
            if tool.active == true {
              Image(systemName: "checkmark")
            } else {
              toolIcon(tool.controlId)
            }
          }
        }.disabled(tool.disabled != nil).accessibilityHint(tool.description ?? "")
          .accessibilityValue(tool.active == true ? "On" : "")
          }
        }
      }
    } label: {
      let icon = Image(systemName: "pencil.and.list.clipboard")
      if rail { icon.frame(width: 44, height: 44).contentShape(Rectangle()) }
      else { icon }
    }
    .menuIndicator(.hidden)
    .accessibilityLabel("Queue Tools")
  }
}
private func toolIcon(_ identity: String?) -> Image {
  switch identity {
  case "queue-tool:Shuffle": return Image(systemName: "shuffle")
  case "queue-tool:Repeat": return Image(systemName: "repeat")
  case "queue-tool:Twins": return Image(systemName: "person.2")
  case "queue-tool:Twofer": return Image(systemName: "2.circle")
  case "queue-tool:Stretch": return Image(systemName: "arrow.left.and.right")
  case "queue-tool:Doppelganger": return Image(systemName: "theatermasks")
  case "queue-tool:OppositeDay": return Image("QueueOppositeDay")
  case "queue-tool:Enemies": return Image("QueueEnemies")
  case "queue-tool:ClearQueue": return Image(systemName: "trash")
  case "queue-tool:Save": return Image(systemName: "square.and.arrow.down")
  case "queue-tool:Undo": return Image(systemName: "arrow.uturn.backward")
  case "queue-tool:AutoMix": return Image(systemName: "link")
  default: return Image(systemName: "music.note.list")
  }
}

/// Track across the whole waveform, including a drag that starts away from the thumb.
private final class WaveformSlider: UISlider {
  private func move(to touch: UITouch) {
    let track = trackRect(forBounds: bounds)
    let start = thumbRect(forBounds: bounds, trackRect: track, value: minimumValue).midX
    let end = thumbRect(forBounds: bounds, trackRect: track, value: maximumValue).midX
    guard end != start else { return }
    let next = Float(max(0, min(1, (touch.location(in: self).x - start) / (end - start))))
    guard next != value else { return }
    value = next
    sendActions(for: .valueChanged)
  }

  override func beginTracking(_ touch: UITouch, with event: UIEvent?) -> Bool {
    move(to: touch)
    return true
  }

  override func continueTracking(_ touch: UITouch, with event: UIEvent?) -> Bool {
    move(to: touch)
    return true
  }

  override func endTracking(_ touch: UITouch?, with event: UIEvent?) {
    if let touch { move(to: touch) }
    super.endTracking(touch, with: event)
  }
}

/// Keep the native tracking control mounted while waveform samples arrive behind it.
private struct PlaybackPositionSlider: UIViewRepresentable {
  @Environment(AppModel.self) var model
  let player: Player
  func makeCoordinator() -> Coordinator { Coordinator() }

  func makeUIView(context: Context) -> UISlider {
    let slider = WaveformSlider()
    let thumb = UIGraphicsImageRenderer(size: CGSize(width: 12, height: 12)).image { context in
      UIColor.white.setFill()
      context.cgContext.fillEllipse(in: CGRect(x: 1, y: 1, width: 10, height: 10))
    }.withRenderingMode(.alwaysTemplate)
    slider.setThumbImage(thumb, for: .normal)
    slider.setThumbImage(thumb, for: .highlighted)
    slider.addTarget(context.coordinator, action: #selector(Coordinator.beginSeek), for: .touchDown)
    slider.addTarget(
      context.coordinator, action: #selector(Coordinator.seek(_:)), for: .valueChanged)
    slider.addTarget(context.coordinator, action: #selector(Coordinator.endSeek),
      for: [.touchUpInside, .touchUpOutside, .touchCancel])
    return slider
  }

  func updateUIView(_ slider: UISlider, context: Context) {
    slider.isEnabled = player.key != nil && player.duration > 0
    slider.accessibilityLabel = "Waveform Position"
    slider.accessibilityIdentifier = "waveform-position"
    slider.thumbTintColor = UIColor(model.theme.tint)
    let hasWaveform = player.waveform?.isEmpty == false
    slider.minimumTrackTintColor = hasWaveform ? .clear : UIColor(model.theme.tint)
    slider.maximumTrackTintColor = hasWaveform ? .clear : UIColor(model.theme.muted.opacity(0.35))
    if !slider.isTracking {
      slider.value = Float(max(0, min(1, player.position / max(1, player.duration))))
    }
    context.coordinator.commit = { fraction in
      guard player.key != nil, let mediaId = player.mediaId else { return }
      model.send("seek", ["media_id": mediaId, "milliseconds": UInt64(max(0, min(1, fraction)) * player.duration)])
    }
  }

  final class Coordinator: NSObject {
    var commit: (Double) -> Void = { _ in }
    private var trackingCommit: ((Double) -> Void)?
    @objc func beginSeek() { trackingCommit = commit }
    @objc func endSeek() { trackingCommit = nil }
    @objc func seek(_ slider: UISlider) { (trackingCommit ?? commit)(Double(slider.value)) }
  }
}

private struct PlaybackTimeLabels: View {
  @Environment(AppModel.self) var model
  let player: Player
  var body: some View {
    HStack {
      Text(timeLabel(min(player.position, player.duration)))
      Spacer()
      Text("−" + timeLabel(max(0, player.duration - player.position)))
    }.foregroundStyle(model.theme.muted)
  }
}

struct PlaybackWaveform: View {
  @Environment(AppModel.self) var model
  let player: Player
  var height: CGFloat = 64
  var body: some View {
    VStack(spacing: 2) {
      GeometryReader { geometry in
        ZStack {
          Canvas { context, size in
            let bins = player.waveform ?? []
            for (index, amplitude) in bins.enumerated() {
              let x = CGFloat(index) / CGFloat(max(1, bins.count)) * size.width
              let height = max(1, CGFloat(amplitude) * size.height)
              let rect = CGRect(
                x: x, y: (size.height - height) / 2,
                width: max(1, size.width / CGFloat(max(1, bins.count)) - 1), height: height)
              context.fill(
                Path(rect),
                with: .color(
                  Double(index) / Double(max(1, bins.count)) <= player.position
                    / max(1, player.duration) ? model.theme.tint : model.theme.muted))
            }
          }.accessibilityElement(children: .ignore)
            .accessibilityIdentifier("playback-waveform")
            .accessibilityLabel("Waveform").accessibilityValue(
              player.waveformMessage ?? timeLabel(player.position)
            )
            .accessibilityAdjustableAction { direction in
              let delta: Double = direction == .increment ? 5000 : -5000
              guard let mediaId = player.mediaId else { return }
              model.send(
                "seek",
                ["media_id": mediaId, "milliseconds": UInt64(max(0, min(player.duration, player.position + delta)))])
            }
          PlaybackPositionSlider(player: player)
        }.contentShape(Rectangle())
      }.frame(height: height)
      PlaybackTimeLabels(player: player).font(.caption2.monospacedDigit())
    }
  }


}
