// Where the expanded notch content goes. Pure logic (CoreGraphics only), run by tests/host/run-unit.sh.
//
// The panel is stuck to the top of its screen and its black shape grows down from there. On a screen with a hardware notch the top
// `safeAreaInsets.top` points (the camera housing) are not drawn on: nothing of the content may sit in that band, so the content starts
// below it. The collapsed pill may hug the housing, only text, buttons and icons keep out. Coordinates are those of the panel (origin at the bottom left).
import CoreGraphics

enum NotchContentLayout {
    static let sideInset: CGFloat = 24
    static let bottomGap: CGFloat = 16
    static let topGap: CGFloat = 10
    static let summaryInset: CGFloat = 28
    static let summaryLineHeight: CGFloat = 17
    static let summaryMargin: CGFloat = 24

    /// The band to keep clear at the top: the screen's top safe-area inset (0 on a screen without a notch; never negative).
    static func clearBand(safeAreaTop: CGFloat) -> CGFloat { max(0, safeAreaTop) }

    /// What the hover summary draws, with a margin around it, in the coordinates of `panelFrame` (the screen's): a pointer outside it
    /// has left the summary. The panel itself is much larger than the black shape it draws.
    static func summaryReach(panelFrame: CGRect, bodyWidth: CGFloat, shapeHeight: CGFloat) -> CGRect {
        CGRect(x: panelFrame.midX - bodyWidth / 2, y: panelFrame.maxY - shapeHeight, width: bodyWidth, height: shapeHeight).insetBy(dx: -summaryMargin, dy: -summaryMargin)
    }

    /// The hover summary: the player when something plays (`playerHeight`), above the lines of text when there are any, all under
    /// the clear band. Their frames in the panel, and the height of the black shape that holds them.
    static func summary(panelSize: CGSize, bodyWidth: CGFloat, clearBand: CGFloat, playerHeight: CGFloat?, lineCount: Int) -> (player: CGRect?, lines: CGRect?, shapeHeight: CGFloat) {
        let x = (panelSize.width - bodyWidth) / 2 + summaryInset, width = bodyWidth - 2 * summaryInset
        var top = panelSize.height - clearBand - (playerHeight == nil ? 24 : 12)
        var player: CGRect?, lines: CGRect?
        if let playerHeight {
            player = CGRect(x: x, y: top - playerHeight, width: width, height: playerHeight)
            top -= playerHeight + (lineCount > 0 ? 10 : 0)
        }
        if lineCount > 0 {
            // A label keeps some slack under its last line, hence the smaller gap below it.
            let height = CGFloat(lineCount) * summaryLineHeight + 6
            lines = CGRect(x: x, y: top - height, width: width, height: height)
            top -= height
        }
        return (player, lines, panelSize.height - top + (lineCount > 0 ? 4 : 14))
    }

    /// The most of a screen's height a request's shape may cover: a long request scrolls rather than hide the screen behind it.
    static let screenShare: CGFloat = 0.4
    /// The shortest content of a request (`DecisionContentView`): the character's header, one line of text, the status line and
    /// the buttons.
    static let requestContentFloor: CGFloat = 168

    /// The tallest a request's black shape may be on a screen `screenHeight` points tall: 410 points with every detail, 282 for a
    /// simple request, plus the band kept clear at the top (the content has the same room under a hardware notch as without one),
    /// and never more than `screenShare` of the screen, so that a small or scaled display keeps most of its height in view. Never
    /// so short that the header, a line of text and the buttons no longer fit.
    static func requestShapeLimit(expanded: Bool, clearBand: CGFloat, screenHeight: CGFloat) -> CGFloat {
        let floor = requestContentFloor + clearBand + topGap + bottomGap
        return max(floor, min((expanded ? 410 : 282) + clearBand, (screenHeight * screenShare).rounded(.down)))
    }

    /// A request's black shape, fitted to its content: as tall as `contentHeight` needs to show the header, all the text and the
    /// buttons, within the limit of the view it is in (the text scrolls beyond). `details`: the toggle between the simple and the
    /// detailed view, when offered, is shown only where it changes the height.
    static func requestFit(contentHeight: CGFloat, expanded: Bool, detailsOffered: Bool, clearBand: CGFloat, screenHeight: CGFloat) -> (shapeHeight: CGFloat, details: Bool) {
        let simple = requestShapeLimit(expanded: false, clearBand: clearBand, screenHeight: screenHeight)
        let detailed = requestShapeLimit(expanded: true, clearBand: clearBand, screenHeight: screenHeight)
        let needed = contentHeight.rounded(.up) + clearBand + topGap + bottomGap
        let details = detailsOffered && min(needed, detailed) > simple
        return (min(needed, expanded || !details ? detailed : simple), details)
    }

    /// `shapeHeight`: height of the black body from the top of the panel. The content's top edge is `topGap` below the clear band.
    static func contentFrame(panelSize: CGSize, bodyWidth: CGFloat, shapeHeight: CGFloat, clearBand: CGFloat) -> CGRect {
        let top = panelSize.height - clearBand - topGap
        let bottom = panelSize.height - shapeHeight + bottomGap
        return CGRect(x: (panelSize.width - bodyWidth) / 2 + sideInset, y: bottom, width: bodyWidth - 2 * sideInset, height: max(0, top - bottom))
    }
}
