import SwiftUI
import UIKit
import XCTest

@testable import Presa

@MainActor
final class AppearanceTests: XCTestCase {
  func testColumnGutterTracksAlphabetAvailability() throws {
    let table = UITableView()
    let column = ColumnListContainer(table: table)
    column.frame = CGRect(x: 0, y: 0, width: 400, height: 300)
    column.layoutIfNeeded()
    let initial = table.frame
    XCTAssertEqual(initial.width, 400 - ColumnListContainer.gutterWidth(hasAlphabet: false))
    for height in [460, 440, 460] {
      table.contentSize.height = CGFloat(height)
      column.setNeedsLayout()
      column.layoutIfNeeded()
      XCTAssertEqual(table.frame, initial)
    }
    column.setAlphabetTitles(["A", "B", "C"])
    column.setNeedsLayout()
    column.layoutIfNeeded()
    let rail = try XCTUnwrap(column.subviews.first { $0.accessibilityIdentifier == "alphabet-jump" })
    XCTAssertFalse(rail.isHidden)
    XCTAssertEqual(table.frame.width, 400 - ColumnListContainer.gutterWidth(hasAlphabet: true))
    XCTAssertEqual(initial.width - table.frame.width, rail.frame.width)
    XCTAssertEqual(rail.frame.minX, table.frame.maxX)
    var jumps = [Int]()
    column.onAlphabetJump = { jumps.append($0) }
    rail.accessibilityIncrement()
    rail.accessibilityDecrement()
    rail.accessibilityIncrement()
    rail.accessibilityIncrement()
    rail.accessibilityIncrement()
    XCTAssertEqual(jumps, [0, 1, 2])
    column.setAlphabetTitles([])
    column.layoutIfNeeded()
    XCTAssertTrue(rail.isHidden)
    XCTAssertEqual(table.frame, initial)
  }

  func testCharacterArtworkRendersBothRustEncodings() throws {
    let data = UIGraphicsImageRenderer(size: CGSize(width: 32, height: 32)).pngData { context in
      UIColor.black.setFill()
      context.fill(CGRect(x: 0, y: 0, width: 32, height: 32))
      UIColor.white.setFill()
      context.cgContext.fillEllipse(in: CGRect(x: 3, y: 3, width: 26, height: 26))
    }
    let blocks = try XCTUnwrap(CharacterArtwork.render(data, mode: "halfblocks"))
    let dots = try XCTUnwrap(CharacterArtwork.render(data, mode: "braille"))
    XCTAssertGreaterThan(blocks.size.width, 0)
    XCTAssertGreaterThan(dots.size.height, 0)
    XCTAssertNotEqual(blocks.pngData(), dots.pngData())
  }

  func testProjectedArtistGridAndArtworkSize() throws {
    let payload = #"{"id":"artists","title":"Artists","rows":[],"count":5,"detail":false,"filter":"","options":[],"gridRanges":[{"start":1,"end":3},{"start":4,"end":5}],"artworkSize":0}"#
    var column = try JSONDecoder().decode(Column.self, from: Data(payload.utf8))
    XCTAssertEqual(column.gridRanges, [GridRange(start: 1, end: 3), GridRange(start: 4, end: 5)])
    XCTAssertEqual(column.gridColumns(in: 390), 3)
    let small = column.thumbnailSize
    column.artworkSize = 8
    XCTAssertEqual(column.gridColumns(in: 390), 1)
    XCTAssertGreaterThan(column.thumbnailSize, small)
    XCTAssertEqual(column.gridColumns(in: 1_024), 3)
  }

  func testNamedHeadingUsesCompactFontBeforeTruncating() throws {
    let title = "Songs in the Key of Life"
    func width(_ font: Font) -> CGFloat {
      UIHostingController(rootView: Text(title).font(font).fixedSize())
        .sizeThatFits(in: CGSize(width: 1000, height: 80)).width
    }
    func pixels(_ view: some View, width: CGFloat) throws -> Data {
      let renderer = ImageRenderer(content: view.frame(width: width, height: 44, alignment: .leading))
      return try XCTUnwrap(renderer.uiImage?.pngData())
    }
    let compact = Font.subheadline.weight(.semibold)
    let fullWidth = width(.headline)
    let compactWidth = width(compact)
    XCTAssertLessThan(compactWidth + 1, fullWidth)
    let heading = ColumnHeading(title: title, namedDestination: true)
    for (space, font) in [(fullWidth + 8, Font.headline), (compactWidth + 1, compact), (compactWidth / 2, compact)] {
      let expected = Text(title).font(font).lineLimit(1).truncationMode(.middle)
      XCTAssertEqual(try pixels(heading, width: space), try pixels(expected, width: space))
    }
  }

  func testOnlyOverflowingColumnHeadingsScrollAfterTheDelay() async throws {
    try XCTSkipIf(UIAccessibility.isReduceMotionEnabled, "The marquee respects Reduce Motion")
    let scene = try XCTUnwrap(
      UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
    let window = UIWindow(windowScene: scene)
    let headings = VStack(spacing: 0) {
      ColumnHeading(title: "A playlist with a title that extends well beyond the column", namedDestination: true)
        .frame(height: 40)
      ColumnHeading(title: "Albums", namedDestination: false).frame(height: 40)
    }.frame(width: 140, height: 80)
    let host = UIHostingController(rootView: headings)
    host.safeAreaRegions = []
    window.frame = CGRect(x: 0, y: 0, width: 140, height: 80)
    window.rootViewController = host
    window.isHidden = false
    defer { window.isHidden = true }
    host.view.layoutIfNeeded()

    func pixels(in rect: CGRect) throws -> Data {
      let image = UIGraphicsImageRenderer(size: rect.size).image { context in
        context.cgContext.translateBy(x: -rect.minX, y: -rect.minY)
        host.view.drawHierarchy(in: host.view.bounds, afterScreenUpdates: true)
      }
      return try XCTUnwrap(image.pngData())
    }

    let center = CGPoint(x: host.view.bounds.midX, y: host.view.bounds.midY)
    let first = CGRect(x: center.x - 70, y: center.y - 40, width: 140, height: 40)
    let second = first.offsetBy(dx: 0, dy: 40)
    try await Task.sleep(for: .milliseconds(250))
    let truncated = try pixels(in: first)
    let short = try pixels(in: second)
    try await Task.sleep(for: .seconds(1))
    XCTAssertEqual(try pixels(in: first), truncated)
    try await Task.sleep(for: .seconds(10))
    XCTAssertNotEqual(try pixels(in: first), truncated)
    XCTAssertEqual(try pixels(in: second), short)
  }

  func testAppleMusicHandsOffOnlyToTheInstalledApp() async throws {
    let search = try XCTUnwrap(URL(string: "https://music.apple.com/us/search?term=FEAR%20-%20The%20Record"))
    let localSearch = try XCTUnwrap(URL(string: "music://music.apple.com/search?term=FEAR%20-%20The%20Record"))
    let album = try XCTUnwrap(URL(string: "https://music.apple.com/us/album/the-record/1886918793"))
    let exact = ExternalSearchRequest(label: "Apple Music", url: album, webURL: search, requiresApp: true)
    var attempts: [URL] = []
    let opened = await exact.open { url, appOnly in
      XCTAssertTrue(appOnly)
      attempts.append(url)
      return true
    }
    XCTAssertTrue(opened)
    XCTAssertEqual(attempts, [album])

    for (url, expected) in [(album, [album, localSearch, search]), (search, [localSearch, search])] {
      let request = ExternalSearchRequest(label: "Apple Music", url: url, webURL: search, requiresApp: true)
      attempts.removeAll()
      let opened = await request.open { url, appOnly in
        XCTAssertEqual(appOnly, url.scheme == "https")
        attempts.append(url)
        return false
      }
      XCTAssertFalse(opened)
      XCTAssertEqual(attempts, expected)
    }
  }

  func testHomeShortcutAcceptsOnlyRegisteredAction() {
    let actions = HomeActions.shared
    defer { actions.pending = nil }
    XCTAssertFalse(
      actions.accept(UIApplicationShortcutItem(type: "unknown", localizedTitle: "Unknown")))
    XCTAssertNil(actions.pending)
    XCTAssertTrue(
      actions.accept(
        UIApplicationShortcutItem(
          type: "local.textamp.ios.random-album-radio", localizedTitle: "Play Random Albums")))
    XCTAssertEqual(actions.pending, .randomAlbumRadio)
    XCTAssertTrue(actions.accept(UIApplicationShortcutItem(type: "local.textamp.ios.search", localizedTitle: "Search")))
    XCTAssertEqual(actions.pending, .search)
    let shortcuts =
      Bundle.main.object(forInfoDictionaryKey: "UIApplicationShortcutItems") as? [[String: Any]]
    XCTAssertTrue(shortcuts?.contains { ($0["UIApplicationShortcutItemType"] as? String) == "local.textamp.ios.search" } == true)
    XCTAssertTrue(
      shortcuts?.contains {
        ($0["UIApplicationShortcutItemType"] as? String) == "local.textamp.ios.random-album-radio"
      } == true)
  }

  func testSystemTextResolvesLegiblyInLightDarkAndIncreasedContrast() {
    let theme = AppTheme()
    XCTAssertNil(theme.colorScheme)
    func rgba(_ color: UIColor, _ traits: UITraitCollection) -> [Double] {
      var r: CGFloat = 0
      var g: CGFloat = 0
      var b: CGFloat = 0
      var a: CGFloat = 0
      XCTAssertTrue(color.resolvedColor(with: traits).getRed(&r, green: &g, blue: &b, alpha: &a))
      return [Double(r), Double(g), Double(b), Double(a)]
    }
    func light(_ rgb: [Double]) -> Double {
      let linear = rgb.prefix(3).map { $0 <= 0.04045 ? $0 / 12.92 : pow(($0 + 0.055) / 1.055, 2.4) }
      return linear[0] * 0.2126 + linear[1] * 0.7152 + linear[2] * 0.0722
    }
    for style in [UIUserInterfaceStyle.light, .dark] {
      for contrast in [UIAccessibilityContrast.normal, .high] {
        let traits = UITraitCollection(traitsFrom: [
          UITraitCollection(userInterfaceStyle: style),
          UITraitCollection(accessibilityContrast: contrast),
        ])
        for ink in [theme.text, theme.muted] {
          let foreground = rgba(UIColor(ink), traits)
          for surface in [theme.bg, theme.card] {
            let background = rgba(UIColor(surface), traits)
            let mixed = (0..<3).map {
              foreground[$0] * foreground[3] + background[$0] * (1 - foreground[3])
            }
            let a = light(mixed)
            let b = light(background)
            XCTAssertGreaterThanOrEqual((max(a, b) + 0.05) / (min(a, b) + 0.05), 4.5)
          }
        }
      }
    }
  }

  func testNamedThemesApplyTheirTextToEveryNavigationAppearanceAndSystemRestoresDefaults() {
    let bar = UINavigationBar()
    let font = UIFont.systemFont(ofSize: 21, weight: .semibold)
    let appearance = UINavigationBarAppearance()
    appearance.configureWithTransparentBackground()
    appearance.titleTextAttributes = [.font: font]
    appearance.largeTitleTextAttributes = [.font: font]
    bar.standardAppearance = appearance
    bar.scrollEdgeAppearance = appearance
    bar.compactAppearance = appearance
    bar.compactScrollEdgeAppearance = appearance
    for (name, text, expected) in [
      ("nord", "#D8DEE9", [216, 222, 233]),
      ("platinum", "#000000", [0, 0, 0]),
      ("amber", "#FFB000", [255, 176, 0]),
    ] {
      WindowAppearance.apply(AppTheme(name: name, foreground: text), to: bar)
      for configuration in [
        bar.standardAppearance, bar.scrollEdgeAppearance!,
        bar.compactAppearance!, bar.compactScrollEdgeAppearance!,
      ] {
        for attributes in [
          configuration.titleTextAttributes, configuration.largeTitleTextAttributes,
        ] {
          guard let ink = attributes[.foregroundColor] as? UIColor else {
            XCTFail("Missing named navigation foreground for \(name)")
            continue
          }
          var red: CGFloat = 0
          var green: CGFloat = 0
          var blue: CGFloat = 0
          var alpha: CGFloat = 0
          XCTAssertTrue(ink.getRed(&red, green: &green, blue: &blue, alpha: &alpha))
          XCTAssertEqual([red, green, blue].map { Int(($0 * 255).rounded()) }, expected)
          XCTAssertEqual(alpha, 1)
          XCTAssertEqual(attributes[.font] as? UIFont, font)
        }
      }
    }
    WindowAppearance.apply(AppTheme(), to: bar)
    for configuration in [
      bar.standardAppearance, bar.scrollEdgeAppearance!,
      bar.compactAppearance!, bar.compactScrollEdgeAppearance!,
    ] {
      for attributes in [configuration.titleTextAttributes, configuration.largeTitleTextAttributes]
      {
        let ink = attributes[.foregroundColor] as? UIColor ?? .label
        for style in [UIUserInterfaceStyle.light, .dark] {
          let traits = UITraitCollection(userInterfaceStyle: style)
          XCTAssertEqual(ink.resolvedColor(with: traits), UIColor.label.resolvedColor(with: traits))
        }
      }
      XCTAssertEqual(configuration.titleTextAttributes[.font] as? UIFont, font)
    }
  }
}
