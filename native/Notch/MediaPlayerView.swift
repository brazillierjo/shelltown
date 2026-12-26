// The notch's player: what the Mac is playing, next to a turntable drawn by code. No cover art: a cover is someone else's
// picture (and a brand's), and an untrusted image to decode. Shown in the hover summary only; its buttons are the keyboard's
// media keys.
import AppKit
import QuartzCore

/// A small bitmap drawn pixel by pixel (origin at the top left), scaled up nearest-neighbour by the layer that shows it.
enum PixelDrawing {
    static func image(width: Int, height: Int, _ draw: (_ fill: (Int, Int, Int, Int, UInt32) -> Void) -> Void) -> CGImage? {
        guard width > 0, height > 0,
              let ctx = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(),
                                  bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        ctx.translateBy(x: 0, y: CGFloat(height)); ctx.scaleBy(x: 1, y: -1)
        ctx.interpolationQuality = .none
        draw { x, y, w, h, rgb in
            ctx.setFillColor(CGColor(red: CGFloat((rgb >> 16) & 0xff) / 255, green: CGFloat((rgb >> 8) & 0xff) / 255, blue: CGFloat(rgb & 0xff) / 255, alpha: 1))
            ctx.fill(CGRect(x: x, y: y, width: w, height: h))
        }
        return ctx.makeImage()
    }

    /// Rows of "X" and ".", in one colour.
    static func glyph(_ rows: [String], rgb: UInt32) -> CGImage? {
        image(width: rows.map(\.count).max() ?? 0, height: rows.count) { fill in
            for (y, row) in rows.enumerated() { for (x, c) in row.enumerated() where c == "X" { fill(x, y, 1, 1, rgb) } }
        }
    }
}

/// The turntable, 24 × 24 pixels: a walnut plinth, a record that turns while it plays, an arm that rests when it does not.
/// Colours are steps of the master palette (web/src/pixel/palette.ts): oak, steel, onyx, stone, brass, jade, night.
private enum Turntable {
    static let side = 24
    static let labels: [UInt32] = [0xd4a64c, 0xd94e30, 0x37a88a, 0x5b84ae, 0xe0dbc5]

    /// `step`: sixteenths of a turn.
    static func image(step: Int, playing: Bool, label: UInt32) -> CGImage? {
        PixelDrawing.image(width: side, height: side) { fill in
            // Plinth, with the one-pixel notch of the interface's plates at each corner.
            fill(1, 1, 22, 1, 0x956541); fill(0, 2, 24, 19, 0x6a4630); fill(0, 21, 24, 1, 0x412a1e); fill(1, 22, 22, 1, 0x412a1e)
            // Platter and record, centred between pixels at (10, 12). Two opposite gleams turn with the record.
            let turn = Double(step) * .pi / 8
            for y in 0..<side {
                for x in 0..<side {
                    let dx = Double(x) + 0.5 - 10, dy = Double(y) + 0.5 - 12
                    let d = (dx * dx + dy * dy).squareRoot()
                    guard d <= 8 else { continue }
                    var color: UInt32 = 0x1e293a
                    if d <= 2.65 {
                        color = label
                    } else if d <= 7 {
                        let groove = d >= 4.5 && d < 5.5
                        let off = abs(remainder(atan2(dy, dx) - turn, .pi))
                        color = off < 0.3 ? (groove ? 0x515b56 : 0x2b3d33) : (groove ? 0x132420 : 0x060f10)
                    }
                    fill(x, y, 1, 1, color)
                }
            }
            // A mark on the label says the record turns, and the spindle.
            fill(Int((10 + 1.7 * cos(turn)).rounded(.down)), Int((12 + 1.7 * sin(turn)).rounded(.down)), 1, 1, 0x060f10)
            fill(9, 11, 2, 2, 0xf5eeda)
            // Arm: on the record while it plays, at rest beside it otherwise.
            fill(19, 2, 3, 3, 0x456689); fill(20, 3, 1, 1, 0xd4a64c)
            let head = playing ? (x: 16, y: 11) : (x: 20, y: 14)
            for i in 0...9 {
                let t = Double(i) / 9
                fill(Int((20 + Double(head.x - 20) * t).rounded()), Int((5 + Double(head.y - 5) * t).rounded()), 1, 1, 0xd4a64c)
            }
            fill(head.x - (playing ? 1 : 0), head.y, 2, 2, 0xe0dbc5)
            fill(20, 19, 2, 1, playing ? 0x74e29f : 0x22494f)
        }
    }
}

final class MediaPlayerView: NSView {
    static let height: CGFloat = 52
    let previousButton = MediaPlayerView.button("notch.media.previous", ["X...X...X", "X..XX..XX", "X.XXX.XXX", "XXXXXXXXX", "X.XXX.XXX", "X..XX..XX", "X...X...X"])
    let playButton = MediaPlayerView.button("notch.media.play", ["XX...", "XXX..", "XXXX.", "XXXXX", "XXXX.", "XXX..", "XX..."])
    let pauseButton = MediaPlayerView.button("notch.media.pause", Array(repeating: "XX..XX", count: 7))
    let nextButton = MediaPlayerView.button("notch.media.next", ["X...X...X", "XX..XX..X", "XXX.XXX.X", "XXXXXXXXX", "XXX.XXX.X", "XX..XX..X", "X...X...X"])
    private let art = CALayer()
    private let barTrack = CALayer()
    private let barFill = CALayer()
    private let titleLabel = NSTextField(labelWithString: "")
    private let artistLabel = NSTextField(labelWithString: "")
    private let timeLabel = NSTextField(labelWithString: "")
    private var state: NowPlaying
    private var step = 0
    private var timer: Timer?
    private let reduce = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion

    private static func button(_ key: String, _ rows: [String]) -> HardwareButton {
        HardwareButton(title: N(key), policy: .anyInput, color: Palette.neutral, glyph: PixelDrawing.glyph(rows, rgb: 0xf5eeda))
    }

    init(state: NowPlaying) {
        self.state = state
        super.init(frame: .zero)
        wantsLayer = true
        art.magnificationFilter = .nearest
        barTrack.backgroundColor = Palette.neutral.cgColor
        barFill.backgroundColor = Palette.accent.cgColor
        [art, barTrack, barFill].forEach { layer?.addSublayer($0) }
        for (label, font, color) in [(titleLabel, NSFont.systemFont(ofSize: 13, weight: .semibold), Palette.ink), (artistLabel, NSFont.systemFont(ofSize: 11.5), Palette.dim),
                                     (timeLabel, NSFont.monospacedDigitSystemFont(ofSize: 10, weight: .regular), Palette.dim)] {
            label.font = font
            label.textColor = color
            label.lineBreakMode = .byTruncatingTail
            label.maximumNumberOfLines = 1
            addSubview(label)
        }
        [previousButton, playButton, pauseButton, nextButton].forEach(addSubview)
        show()
    }

    required init?(coder: NSCoder) { fatalError("non utilise") }

    deinit { timer?.invalidate() }

    /// A new answer from the bridge: the same track a second later, most of the time.
    func update(_ new: NowPlaying) {
        state = new
        show()
    }

    private func show() {
        titleLabel.stringValue = state.title
        artistLabel.stringValue = state.artist
        artistLabel.isHidden = state.artist.isEmpty
        playButton.isHidden = state.playing
        pauseButton.isHidden = !state.playing
        timeLabel.isHidden = state.duration == nil
        [barTrack, barFill].forEach { $0.isHidden = state.duration == nil }
        draw()
        tick()
        needsLayout = true
        animate()
    }

    private func draw() {
        let label = Turntable.labels[Int(state.title.unicodeScalars.reduce(UInt32(0)) { $0 &+ $1.value } % UInt32(Turntable.labels.count))]
        CATransaction.begin(); CATransaction.setDisableActions(true)
        art.contents = Turntable.image(step: step, playing: state.playing, label: label)
        CATransaction.commit()
    }

    /// The clock moves on its own between two answers.
    private func tick() {
        guard let duration = state.duration else { return }
        let text = NowPlaying.clock(state.position(now: Date().timeIntervalSince1970)) + " / " + NowPlaying.clock(duration)
        if text != timeLabel.stringValue {
            timeLabel.stringValue = text
            if timeWidth != timeLabel.frame.width { needsLayout = true }
        }
        placeFill()
    }

    /// A label is its text and two points on each side.
    private var timeWidth: CGFloat { ceil(timeLabel.intrinsicContentSize.width) + 4 }

    private func placeFill() {
        let progress = state.progress(now: Date().timeIntervalSince1970) ?? 0
        CATransaction.begin(); CATransaction.setDisableActions(true)
        // Whole steps of two points, like the pixels of the turntable.
        barFill.frame = CGRect(x: barTrack.frame.minX, y: barTrack.frame.minY, width: (barTrack.frame.width * CGFloat(progress) / 2).rounded() * 2, height: barTrack.frame.height)
        CATransaction.commit()
    }

    /// The record turns while it plays and is on screen, unless motion is reduced.
    private func animate() {
        guard state.playing, !reduce, window != nil else {
            timer?.invalidate()
            timer = nil
            return
        }
        guard timer == nil else { return }
        let t = Timer(timeInterval: 0.125, repeats: true) { [weak self] _ in
            guard let self else { return }
            self.step = (self.step + 1) % 16
            self.draw()
            self.tick()
        }
        RunLoop.main.add(t, forMode: .common)
        timer = t
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        animate()
    }

    override func layout() {
        super.layout()
        let w = bounds.width, h = bounds.height
        let side: CGFloat = 30, gap: CGFloat = 6, artSide = CGFloat(Turntable.side * 2)
        let buttonY = ((h - side) / 2).rounded()
        nextButton.frame = NSRect(x: w - side, y: buttonY, width: side, height: side)
        playButton.frame = NSRect(x: w - 2 * side - gap, y: buttonY, width: side, height: side)
        pauseButton.frame = playButton.frame
        previousButton.frame = NSRect(x: w - 3 * side - 2 * gap, y: buttonY, width: side, height: side)
        let textX = artSide + 12, textW = max(40, previousButton.frame.minX - 14 - textX)
        // Title, artist and clock, stacked around the middle: a track may have no artist, a stream no duration.
        let timed = state.duration != nil
        var y = ((h + 18 + (artistLabel.isHidden ? 0 : 16) + (timed ? 14 : 0)) / 2).rounded()
        y -= 18
        titleLabel.frame = NSRect(x: textX, y: y, width: textW, height: 18)
        if !artistLabel.isHidden {
            y -= 16
            artistLabel.frame = NSRect(x: textX, y: y, width: textW, height: 15)
        }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        art.frame = CGRect(x: 0, y: ((h - artSide) / 2).rounded(), width: artSide, height: artSide)
        if timed {
            y -= 14
            let timeW = timeWidth
            timeLabel.frame = NSRect(x: textX + textW - timeW, y: y, width: timeW, height: 13)
            barTrack.frame = CGRect(x: textX, y: y + 4, width: max(0, textW - timeW - 8), height: 4)
        }
        CATransaction.commit()
        placeFill()
    }
}
