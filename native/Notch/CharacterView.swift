// The notch's little character, in the pixel style of the Claude Design mockup (web/src/pixel/nyc.ts, agentDraw): same
// look as on the floor (same seed, same draw as lookOf in web/src/pixel/world.ts), a single pixel grid
// scaled up nearest-neighbour, animated at 8 frames per second. It comes out of the notch hand raised with its "?" bubble, raises both
// arms for Allow, shakes its head for Deny, then goes back in.
import AppKit
import QuartzCore

enum Reaction { case approve, deny, none }

private struct RGB { let r: CGFloat; let g: CGFloat; let b: CGFloat }
private func hex(_ v: UInt32) -> RGB { RGB(r: CGFloat((v >> 16) & 0xFF) / 255, g: CGFloat((v >> 8) & 0xFF) / 255, b: CGFloat(v & 0xFF) / 255) }
private func mix(_ a: RGB, _ b: RGB, _ t: CGFloat) -> RGB { RGB(r: a.r + (b.r - a.r) * t, g: a.g + (b.g - a.g) * t, b: a.b + (b.b - a.b) * t) }

/// "Afternoon Brass" palette (direction 1a of the mockup): skin, hair, clothes, ink and brass.
private enum Pal {
    static let skins: [UInt32] = [0xf1c6a1, 0xd9a07b, 0xa8714f, 0x7a4e38, 0xf6d5bc]
    static let hairs: [UInt32] = [0x3a2a2a, 0x7a4a2c, 0xd9b25e, 0x9c3e2c, 0xc9c4cf, 0x2f3550]
    static let shirts: [UInt32] = [0xd8644c, 0x3f7a9b, 0xe7c35a, 0x5f9b6e, 0x9b6fb0, 0xf1ece0, 0x2f5d63]
    static let pants: [UInt32] = [0x3b4256, 0x5a4a44, 0x2f3d4a]
    static let ink = hex(0x2a2433), shadow = hex(0x3b2f45), sun = hex(0xffe1a0), cream = hex(0xf3ead8), fabric = hex(0x3f7069)
    static let brass = [hex(0xc9973f), hex(0x94692e), hex(0xefcf7a)], steel = [hex(0x3f5560), hex(0x2e3d48), hex(0x6d8a93)]
}

/// Look drawn from the seed, identical to `lookOf` on the web side.
struct PixelLook: Equatable {
    let skin: Int, hair: Int, style: String, shirt: Int, pants: Int, acc: String?, tie: Int
    static let styles = ["short", "bun", "curly", "long", "bob", "cap", "bald"]
    static func from(seed: UInt64) -> PixelLook {
        let s = Int32(truncatingIfNeeded: seed)
        func h(_ k: Int32) -> Int { Int(UInt32(bitPattern: (s ^ (k &* Int32(bitPattern: 0x9e3779b1))) &* Int32(bitPattern: 0x85ebca6b)) >> 7) }
        let a = h(6) % 7
        return PixelLook(skin: h(1) % 5, hair: h(2) % 6, style: styles[h(3) % 7], shirt: h(4) % 7, pants: h(5) % 3,
                         acc: a == 0 ? "glasses" : a == 1 ? "phones" : nil, tie: h(7) % 4 == 0 ? 1 + h(8) % 6 : 0)
    }
}

final class CharacterView: NSView {
    /// Internal pixels: 28 × 36, scaled ×2 in points (×4 on a Retina display).
    private static let px = (w: 28, h: 36)
    static let size = NSSize(width: 56, height: 72)
    private enum Act { case wait, approve, deny, idle }

    private let look: PixelLook
    private let phase: Int
    private let root = CALayer()
    private let sprite = CALayer()
    private var act = Act.idle
    private var frame0 = 0
    private var timer: Timer?
    private let reduce = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion

    init(seed: UInt64) {
        look = PixelLook.from(seed: seed)
        phase = Int((UInt32(truncatingIfNeeded: seed) >> 3) % 23)
        super.init(frame: NSRect(origin: .zero, size: CharacterView.size))
        wantsLayer = true
        layer?.masksToBounds = false
        root.frame = bounds
        sprite.frame = bounds
        sprite.magnificationFilter = .nearest
        sprite.contentsGravity = .resize
        root.addSublayer(sprite)
        layer?.addSublayer(root)
        render()
        setAccessibilityElement(false)
    }

    required init?(coder: NSCoder) { fatalError("non utilise") }

    deinit { timer?.invalidate() }

    // MARK: drawing (port of agentDraw, standing character, front view, sun on the left)

    private func render() {
        let W = CharacterView.px.w, H = CharacterView.px.h
        guard let ctx = CGContext(data: nil, width: W, height: H, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(),
                                  bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return }
        ctx.translateBy(x: 0, y: CGFloat(H)); ctx.scaleBy(x: 1, y: -1)
        ctx.interpolationQuality = .none
        func R(_ x: Int, _ y: Int, _ w: Int, _ h: Int, _ c: RGB, _ a: CGFloat = 1) {
            guard w > 0, h > 0 else { return }
            ctx.setFillColor(CGColor(red: c.r, green: c.g, blue: c.b, alpha: a)); ctx.fill(CGRect(x: x, y: y, width: w, height: h))
        }
        func P(_ x: Int, _ y: Int, _ c: RGB) { R(x, y, 1, 1, c) }
        let f = reduce ? 0 : frame0 + phase
        let skin = hex(Pal.skins[look.skin]), hair = hex(Pal.hairs[look.hair]), shirt = hex(Pal.shirts[look.shirt]), pants = hex(Pal.pants[look.pants])
        let skD = mix(skin, Pal.shadow, 0.3), shD = mix(shirt, Pal.shadow, 0.32), shL = mix(shirt, Pal.sun, 0.3), hL = mix(hair, Pal.sun, 0.3), hD = mix(hair, Pal.shadow, 0.3)
        let X = 10, Y = 34
        let bob = act == .approve && f % 4 < 2 ? 1 : 0
        let shake = act == .deny ? [0, 1, 0, -1][f % 4] : 0
        // shadow on the ground
        R(X - 5, Y - 1, 10, 2, Pal.shadow, 0.32); R(X - 4, Y + 1, 8, 1, Pal.shadow, 0.32)
        let by = Y - 6 - bob
        R(X - 3, by, 3, 5, pants); R(X, by, 3, 5, mix(pants, Pal.shadow, 0.2)); R(X - 3, Y - 1, 3, 1, Pal.ink); R(X, Y - 1, 3, 1, Pal.ink)
        // torse
        let tx = X - 4
        R(tx, by - 7, 8, 7, shirt); R(tx, by - 7, 1, 7, shL); R(tx + 7, by - 7, 1, 7, shD); R(tx, by - 1, 8, 1, shD)
        R(X - 1, by - 7, 2, 1, skin)
        if look.tie > 0 { R(X - 1, by - 6, 2, 5, hex(Pal.shirts[look.tie])) }
        // bras
        func arm(_ x: Int, _ y: Int, _ h: Int) { R(x, y, 2, h, shD); R(x, y + h, 2, 1, skin) }
        let hy = by - 15
        switch act {
        case .wait:
            let ax = X + 4 + (f % 8 < 4 ? 0 : 1)
            arm(X - 6, by - 6, 5); R(ax, hy - 4, 2, by - 6 - (hy - 4), shD); R(ax, hy - 6, 2, 2, skin)
            if reduce || f % 24 < 18 {
                let bx = ax + 3, bY = hy - 9
                R(bx, bY, 9, 7, Pal.cream); R(bx + 1, bY - 1, 7, 1, Pal.cream); R(bx + 1, bY + 7, 7, 1, Pal.cream); R(bx - 1, bY + 1, 1, 5, Pal.cream); R(bx + 9, bY + 1, 1, 5, Pal.cream)
                P(bx, bY + 7, Pal.cream); P(bx - 1, bY + 8, Pal.cream)
                R(bx + 3, bY + 1, 3, 1, Pal.brass[1]); P(bx + 5, bY + 2, Pal.brass[1]); P(bx + 4, bY + 3, Pal.brass[1]); P(bx + 4, bY + 5, Pal.brass[1])
            }
        case .approve:
            let o = f % 4 < 2 ? 0 : 1
            R(X - 7, hy - 3 - o, 2, by - 6 - hy + 3 + o, shD); R(X - 7, hy - 4 - o, 2, 1, skin)
            R(X + 5, hy - 3 - o, 2, by - 6 - hy + 3 + o, shD); R(X + 5, hy - 4 - o, 2, 1, skin)
        case .deny, .idle:
            arm(X - 6, by - 6, 5); arm(X + 4, by - 6, 5)
        }
        // head
        let hx = X - 4 + shake
        R(hx, hy, 8, 8, skin); R(hx + 7, hy + 1, 1, 7, skD); R(hx + 1, hy + 7, 6, 1, skD)
        if act == .deny { R(hx + 2, hy + 5, 1, 1, Pal.ink); R(hx + 5, hy + 5, 1, 1, Pal.ink) }
        else if (f + phase * 7) % 40 == 0 { R(hx + 2, hy + 5, 1, 1, skD); R(hx + 5, hy + 5, 1, 1, skD) }
        else { R(hx + 2, hy + 4, 1, 2, Pal.ink); R(hx + 5, hy + 4, 1, 2, Pal.ink) }
        P(hx + 1, hy + 6, mix(skin, Pal.fabric, 0.35)); P(hx + 6, hy + 6, mix(skin, Pal.fabric, 0.35))
        if act == .approve { P(hx + 3, hy + 7, mix(skin, Pal.ink, 0.5)); P(hx + 4, hy + 7, mix(skin, Pal.ink, 0.5)) }
        // cheveux
        switch look.style {
        case "bald":
            R(hx, hy + 2, 1, 3, hair); R(hx + 7, hy + 2, 1, 3, hair); R(hx + 1, hy + 6, 6, 2, hair); P(hx + 2, hy + 1, mix(skin, Pal.sun, 0.4))
        default:
            if look.style == "curly" {
                R(hx - 1, hy - 2, 10, 4, hair); for i in stride(from: 0, to: 10, by: 2) { P(hx - 1 + i, hy - 2, hD) }
                R(hx - 1, hy + 2, 1, 4, hair); R(hx + 8, hy + 2, 1, 4, hair)
            } else {
                R(hx + 1, hy - 1, 6, 1, hair); R(hx, hy, 8, 3, hair); R(hx, hy + 3, 1, 2, hair); R(hx + 7, hy + 3, 1, 2, hair); P(hx + 3, hy + 3, hair)
            }
            if look.style == "cap" { let cc = hex(Pal.shirts[look.tie > 0 ? look.tie : 1]); R(hx, hy - 1, 8, 3, cc); R(hx + 1, hy - 2, 6, 1, cc); R(hx - 1, hy + 2, 10, 1, mix(cc, Pal.shadow, 0.35)) }
            if look.style == "long" { R(hx - 1, hy + 1, 1, 9, hair); R(hx + 8, hy + 1, 1, 9, hair) }
            if look.style == "bob" { R(hx - 1, hy + 1, 1, 6, hair); R(hx + 8, hy + 1, 1, 6, hair) }
            if look.style == "bun" { R(hx + 2, hy - 4, 4, 3, hair); P(hx + 3, hy - 4, hL) }
            R(hx + 1, hy, 3, 1, hL)
        }
        if look.acc == "glasses" { R(hx + 1, hy + 3, 6, 1, Pal.steel[1]) }
        if look.acc == "phones" { R(hx, hy - 2, 8, 1, Pal.steel[1]); R(hx - 1, hy + 3, 1, 3, Pal.steel[0]); R(hx + 8, hy + 3, 1, 3, Pal.steel[0]) }
        guard let image = ctx.makeImage() else { return }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        sprite.contents = image
        CATransaction.commit()
    }

    private func play() {
        guard timer == nil, !reduce else { render(); return }
        let t = Timer(timeInterval: 0.125, repeats: true) { [weak self] _ in
            guard let self else { return }
            self.frame0 += 1
            self.render()
        }
        RunLoop.main.add(t, forMode: .common)
        timer = t
    }

    private func pause() { timer?.invalidate(); timer = nil }

    // MARK: animations

    /// Comes out of the notch (from the top edge downward), hand raised, "?" bubble.
    func emerge() {
        root.removeAllAnimations()
        root.opacity = 1
        act = .wait; frame0 = 0; render(); play()
        guard !reduce else { return }
        let rise = CASpringAnimation(keyPath: "transform.translation.y")
        rise.fromValue = CharacterView.size.height + 8   // origin at the bottom: a positive value rises above the frame
        rise.toValue = 0
        rise.mass = 1; rise.stiffness = 260; rise.damping = 17
        rise.duration = rise.settlingDuration
        root.add(rise, forKey: "emerge")
    }

    func react(_ reaction: Reaction, completion: (() -> Void)? = nil) {
        switch reaction {
        case .approve: act = .approve
        case .deny: act = .deny
        case .none: act = .idle
        }
        frame0 = 0; render(); play()
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.75) { completion?() }
    }

    /// Goes back into the notch.
    func retreat(completion: (() -> Void)? = nil) {
        guard !reduce else { pause(); root.opacity = 0; completion?(); return }
        let drop = CASpringAnimation(keyPath: "transform.translation.y")
        drop.fromValue = 0
        drop.toValue = CharacterView.size.height + 8
        drop.mass = 1; drop.stiffness = 380; drop.damping = 30
        drop.duration = drop.settlingDuration
        drop.fillMode = .forwards
        drop.isRemovedOnCompletion = false
        CATransaction.begin()
        CATransaction.setCompletionBlock { [weak self] in self?.pause(); completion?() }
        root.add(drop, forKey: "retreat")
        CATransaction.commit()
    }
}
