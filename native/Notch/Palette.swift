// Notch colours: the values of web/src/styles/tokens.css (decision 0012), steps of the master palette (web/src/pixel/palette.ts).
// If a token changes, change it here too: web/src/styles/tokens.test.ts compares the two files. The notch sits on black (the
// hardware), hence the white text.
import AppKit

enum Palette {
    private static func hex(_ value: UInt32) -> NSColor {
        NSColor(srgbRed: CGFloat((value >> 16) & 0xff) / 255, green: CGFloat((value >> 8) & 0xff) / 255, blue: CGFloat(value & 0xff) / 255, alpha: 1)
    }

    // Text: --text, --text-2.
    static let ink = hex(0xe4e4e7)
    static let dim = hex(0xb8b8bf)
    // Alert state: --alert. Paths: --tint-sky. The accent (the player's progress): --accent.
    static let warn = hex(0xf6d94f)
    static let path = hex(0x97bfe6)
    static let accent = hex(0xffffff)
    // Solid fills with white text: --solid-ok, --solid-danger, --solid-caution, --solid-info.
    static let accept = hex(0x067d6e)
    static let deny = hex(0xaf3e30)
    static let caution = hex(0x744b20)
    static let info = hex(0x456689)
    // --neutral-fill: the white of --text at 16%.
    static let neutral = ink.withAlphaComponent(0.16)
}
