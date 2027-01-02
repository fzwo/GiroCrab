#if os(macOS)
import AppKit
import GiroCrabCore
import SwiftUI
import XCTest
@testable import GiroCrabUI

/// The lists in the cards of Vermögen: rows in the two colours of the depot tables from edge to edge, the plain one
/// first, in every list and both appearances; lines only with „Kontrast erhöhen“. All rows of a card are equally high.
@MainActor
final class WealthCardRowsTests: XCTestCase {
    private enum Ground { case plain, tint }
    private struct Look {
        let appearance: NSAppearance.Name, style: AppSurfaceStyle
        func hex(_ shade: ThemeShade) -> String { appearance == .aqua ? shade.light : shade.dark }
        var plain: String { hex(Theme.surfaces(style).row) }
        var tint: String { hex(Theme.surfaces(style).rowAlternate) }
        var strip: String { hex(Theme.surfaces(style).dayBand) }
    }
    private struct List { var rows: [Ground] = [], heights: [Int] = [], lines = 0 }

    private let looks = [
        Look(appearance: .aqua, style: .tinted), Look(appearance: .darkAqua, style: .tinted), Look(appearance: .darkAqua, style: .neutral),
    ]
    /// Four points inside the card: left of everything a card draws but the ground of its rows.
    private let inside = Int(ViewLayout.sectionInset) + 4

    private func demo(_ scope: WealthScope) -> AppModel {
        let model = AppModel(options: LaunchOptions(arguments: ["--demo-seed"], environment: [:]))
        model.wealthScope = scope
        return model
    }

    private func page(_ model: AppModel, _ look: Look, _ grouping: WealthGrouping, _ contrast: ColorSchemeContrast = .standard,
                      _ textSize: AppTextSize = .standard) throws -> DrawnPage {
        let defaults = try XCTUnwrap(UserDefaults(suiteName: testDefaultsSuite("WealthCardRows")))
        for key in ["wealth.grouping", "wealth.cashGrouping"] { defaults.set(grouping.rawValue, forKey: key) }
        return DrawnPage(WealthView(), model, look: look.appearance, style: look.style, contrast: contrast, textSize: textSize,
                         defaults: defaults, height: 5000)
    }

    /// The rows of each list below its head strip from top to bottom along one column: their grounds, their heights
    /// (the last one without the card's border) and how many lines part two of them.
    private func lists(_ page: DrawnPage, x: Int, _ look: Look) -> [List] {
        let canvas = look.hex(Theme.canvasSpec)
        var cards = [List()], run = 0, last: Ground?, gap = 0, strips = 0, belowHead = false
        for y in 0..<page.height {
            let ground: Ground? = page.has(look.plain, x, y) ? .plain : page.has(look.tint, x, y) ? .tint : nil
            if page.has(canvas, x, y) {
                cards.append(List()); (run, last, gap, strips, belowHead) = (0, nil, 0, 0, false)
            } else if !belowHead {
                // a run, not a mixed point of the rounded corner
                if page.has(look.strip, x, y) { strips += 1 } else if strips >= 12 { belowHead = true } else { strips = 0 }
            } else if let ground {
                let card = cards.count - 1
                if let last, last != ground, (1...2).contains(gap) { cards[card].lines += 1 }
                run = ground == last ? run + 1 : 1
                // not the card's rounded corner
                if run == 12, cards[card].rows.last != ground { cards[card].rows.append(ground); cards[card].heights.append(run) }
                else if run > 12 { cards[card].heights[cards[card].heights.count - 1] += 1 }
                (last, gap) = (ground, 0)
            } else {
                gap += 1
            }
        }
        return cards.filter { !$0.rows.isEmpty }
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
                _ = try? await page.wait { self.lists($0, x: self.inside, look).map(\.rows).filter { $0.count > 1 } == expected ? true : nil }
                for x in [inside, page.width - 1 - inside] {
                    let found = lists(page, x: x, look).filter { $0.rows.count > 1 }
                    XCTAssertEqual(found.map(\.rows), expected, "\(look) \(contrast) \(x)", file: file, line: line)
                    XCTAssertEqual(found.reduce(0) { $0 + $1.lines }, lines, "\(look) \(contrast) \(x)", file: file, line: line)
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

    /// A row without a second line keeps its room, so that it is as high as its neighbours; its name stands in the middle.
    func testRowsOfACardAreEquallyHighAtEveryTextSize() async throws {
        let all = demo(.all), cash = demo(.cash), look = looks[0], column = Int(ViewLayout.sectionInset) + 13
        let accounts = WealthSummary(accounts: cash.allAccounts).cash.sorted { abs($0.balanceCents) > abs($1.balanceCents) }
        let single = try XCTUnwrap(accounts.firstIndex { !hasSecondLine($0) }, "control: a row without a second line")
        XCTAssertTrue(accounts.contains(where: hasSecondLine), "control: a row with one")
        let (summary, assets) = try holdings(all)
        let positions = WealthPosition.aggregate(summary.depots.map { (assets[$0.id] ?? []).map(\.holding) })
        let counts = [summary.cash.count, summary.depots.count, positions.count, summary.tangibles.count, summary.liabilities.count].filter { $0 > 0 }
        var cashHeights: [Int] = []
        for size in AppTextSize.allCases {
            for (model, counts) in [(all, counts), (cash, [accounts.count])] {
                let page = try page(model, look, .account, .standard, size)
                defer { page.close() }
                // the short sum "Erträge und Kosten" has one ground only and no rows
                let found = try await page.wait { page -> [List]? in
                    let lists = self.lists(page, x: column, look)
                    return lists.map(\.rows.count).filter { $0 > 1 } == counts.filter { $0 > 1 } ? lists.filter { $0.rows.count > 1 } : nil
                }
                for var heights in found.map(\.heights) {
                    heights[heights.count - 1] += 1
                    XCTAssertLessThanOrEqual(heights.max()! - heights.min()!, 1, "\(size) \(heights)")
                }
                guard model === cash else { continue }
                cashHeights.append(found[0].heights[0])
                let top = try XCTUnwrap((1..<page.height).first { page.has(look.strip, column, $0 - 1) && page.has(look.plain, column, $0 + 1) }) + 1
                    + found[0].heights[..<single].reduce(0, +)
                let ground = single % 2 == 1 ? look.tint : look.plain, name = column + 30..<column + 90
                let ink = (top + 2..<top + found[0].heights[single] - 2).filter { y in name.contains { !page.has(ground, $0, y) } }
                let middle = Double(try XCTUnwrap(ink.first) + XCTUnwrap(ink.last)) / 2
                XCTAssertEqual(middle, Double(top) + Double(found[0].heights[single]) / 2, accuracy: 3, "\(size)")
            }
        }
        XCTAssertEqual(cashHeights, cashHeights.sorted(), "the room grows with the text")
        XCTAssertGreaterThan(try XCTUnwrap(cashHeights.last), cashHeights[0])
    }

    /// A card without any second line has no room for one.
    func testACardWithoutSecondLinesStaysCompact() async throws {
        let model = demo(.cash), look = looks[0]
        let groups = WealthSummary(accounts: model.allAccounts).cashByKind(includingMissing: [])
        let plain = try XCTUnwrap(groups.firstIndex { !$0.accounts.contains(where: hasSecondLine) })
        let double = try XCTUnwrap(groups.firstIndex { $0.accounts.contains(where: hasSecondLine) })
        let page = try page(model, look, .accountKind)
        defer { page.close() }
        let found = try await page.wait { page -> [List]? in
            let lists = self.lists(page, x: Int(ViewLayout.sectionInset) + 13, look)
            return lists.map(\.rows.count) == groups.map(\.accounts.count) ? lists : nil
        }
        XCTAssertLessThan(found[plain].heights[0], found[double].heights[0] - 8)
    }

    private func hasSecondLine(_ account: Account) -> Bool { !account.bankName.isEmpty || !account.owner.isEmpty }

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
            (1..<page.height - 20).first { y in page.has(look.plain, middle, y - 1) && (y...y + 20).allSatisfy { page.has(look.tint, middle, $0) } }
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
