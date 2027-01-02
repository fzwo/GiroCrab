#if os(macOS)
import AppKit
import GiroCrabCore
import SwiftUI
import XCTest
@testable import GiroCrabUI

/// The lists in the cards of Vermögen: the first row has the card's ground, every second one a tint that reaches the
/// card's edges, in every list and both appearances; lines only with „Kontrast erhöhen“.
@MainActor
final class WealthCardRowsTests: XCTestCase {
    private enum Ground { case plain, tint }
    private struct Look { let appearance: NSAppearance.Name, style: AppSurfaceStyle, tint: String, card: String }

    private let looks = [
        Look(appearance: .aqua, style: .tinted, tint: Theme.surfaces(.tinted).rowAlternate.light, card: Theme.cardSpec.light),
        Look(appearance: .darkAqua, style: .tinted, tint: Theme.surfaces(.tinted).row.dark, card: Theme.cardSpec.dark),
        Look(appearance: .darkAqua, style: .neutral, tint: Theme.surfaces(.neutral).row.dark, card: Theme.cardSpec.dark),
    ]
    /// Four points inside the card: left of everything a card draws but the ground of its rows.
    private let inside = Int(ViewLayout.sectionInset) + 4

    private func demo(_ scope: WealthScope) -> AppModel {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.wealthScope = scope
        return model
    }

    private func page(_ model: AppModel, _ look: Look, _ grouping: WealthGrouping, _ contrast: ColorSchemeContrast = .standard) throws -> DrawnPage {
        let defaults = try XCTUnwrap(UserDefaults(suiteName: testDefaultsSuite("WealthCardRows")))
        defaults.set(grouping.rawValue, forKey: "wealth.grouping")
        return DrawnPage(WealthView(), model, look: look.appearance, style: look.style, contrast: contrast, defaults: defaults, height: 5000)
    }

    /// The row grounds of each list below its head strip from top to bottom along one column, and how many lines part two of them.
    private func lists(_ page: DrawnPage, x: Int, _ look: Look) -> (rows: [[Ground]], lines: Int) {
        let canvas = look.appearance == .aqua ? Theme.canvasSpec.light : Theme.canvasSpec.dark
        let strip = look.appearance == .aqua ? Theme.surfaces(look.style).dayBand.light : Theme.surfaces(look.style).dayBand.dark
        var cards: [(rows: [Ground], lines: Int)] = [([], 0)], run = 0, last: Ground?, gap = 0, strips = 0, belowHead = false
        for y in 0..<page.height {
            let ground: Ground? = page.has(look.card, x, y) ? .plain : page.has(look.tint, x, y) ? .tint : nil
            if page.has(canvas, x, y) {
                cards.append(([], 0)); (run, last, gap, strips, belowHead) = (0, nil, 0, 0, false)
            } else if !belowHead {
                // a run, not a mixed point of the rounded corner
                if page.has(strip, x, y) { strips += 1 } else if strips >= 12 { belowHead = true } else { strips = 0 }
            } else if let ground {
                if let last, last != ground, (1...2).contains(gap) { cards[cards.count - 1].lines += 1 }
                run = ground == last ? run + 1 : 1
                // not the card's rounded corner
                if run == 12, cards[cards.count - 1].rows.last != ground { cards[cards.count - 1].rows.append(ground) }
                (last, gap) = (ground, 0)
            } else {
                gap += 1
            }
        }
        let lists = cards.filter { $0.rows.count > 1 }
        return (lists.map(\.rows), lists.reduce(0) { $0 + $1.lines })
    }

    private func striped(_ count: Int) -> [Ground] { (0..<count).map { $0 % 2 == 1 ? .tint : .plain } }

    private func check(_ model: AppModel, _ grouping: WealthGrouping, _ counts: [Int], file: StaticString = #filePath, line: UInt = #line) async throws {
        let expected = counts.filter { $0 > 1 }.map(striped)
        XCTAssertGreaterThan(expected.count, 0, file: file, line: line)
        for look in looks {
            for contrast in [ColorSchemeContrast.standard, .increased] {
                let page = try page(model, look, grouping, contrast)
                defer { page.close() }
                let lines = contrast == .increased ? expected.reduce(0) { $0 + $1.count - 1 } : 0
                // both edges of the cards; the rows arrive after the page
                _ = try? await page.wait { self.lists($0, x: self.inside, look).rows == expected ? true : nil }
                for x in [inside, page.width - 1 - inside] {
                    let found = lists(page, x: x, look)
                    XCTAssertEqual(found.rows, expected, "\(look) \(contrast) \(x)", file: file, line: line)
                    XCTAssertEqual(found.lines, lines, "\(look) \(contrast) \(x)", file: file, line: line)
                }
            }
        }
    }

    func testCashAccountsAlternate() async throws {
        let model = demo(.cash)
        try await check(model, .account, [WealthSummary(accounts: model.allAccounts).cash.count])
    }

    func testEveryListOfAllesAlternatesByAccount() async throws {
        let model = demo(.all)
        let (summary, assets) = try holdings(model)
        let positions = WealthPosition.aggregate(summary.depots.map { (assets[$0.id] ?? []).map(\.holding) })
        try await check(model, .account, [summary.cash.count, summary.depots.count, positions.count, summary.tangibles.count, summary.liabilities.count])
    }

    func testEveryListOfAllesAlternatesByClass() async throws {
        let model = demo(.all)
        let (summary, assets) = try holdings(model)
        let classes = Dictionary(grouping: WealthClassRow.make(summary, assets: assets)) { $0.group(by: .assetClass) }
        try await check(model, .assetClass, classes.sorted { $0.key.order < $1.key.order }.map(\.value.count) + [summary.liabilities.filter { $0.balanceCents < 0 }.count])
    }

    private func holdings(_ model: AppModel) throws -> (WealthSummary, [Int64: [ClassifiedAsset]]) {
        let vault = try XCTUnwrap(model.vault)
        let summary = WealthSummary(accounts: model.allAccounts, tangibleIds: Set(model.allAccounts.map(\.id).filter { model.isTangible($0) }))
        let assets = try (summary.depots + summary.tangibles).map { ($0.id, try vault.classifiedAssets(accountId: $0.id)) }
        return (summary, Dictionary(uniqueKeysWithValues: assets))
    }

    /// The whole width of the card is the row: a click right beside its edge opens the account, like one in its middle.
    func testClickAtTheCardsEdgeOpensTheAccount() async throws {
        let model = demo(.cash)
        let second = WealthSummary(accounts: model.allAccounts).cash.sorted { abs($0.balanceCents) > abs($1.balanceCents) }[1]
        let look = looks[0], page = try page(model, look, .account)
        defer { page.close() }
        page.window.alphaValue = 0 // on screen for the clicks, but not to be seen
        page.window.orderFront(nil)
        let middle = page.width / 2
        let y = try await page.wait { page in
            // below a plain row, not the head strip
            (1..<page.height - 20).first { y in page.has(look.card, middle, y - 1) && (y...y + 20).allSatisfy { page.has(look.tint, middle, $0) } }
        }
        for x in [middle, inside, page.width - 1 - inside] {
            model.sidebarSelection = .wealth
            for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                page.window.sendEvent(try XCTUnwrap(NSEvent.mouseEvent(
                    with: type, location: NSPoint(x: x, y: page.height - y - 10), modifierFlags: [], timestamp: 0,
                    windowNumber: page.window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)))
            }
            for _ in 0..<100 where model.sidebarSelection == .wealth { try await Task.sleep(for: .milliseconds(10)) }
            XCTAssertEqual(model.sidebarSelection, .account(second.id), "\(x)")
        }
    }
}
#endif
