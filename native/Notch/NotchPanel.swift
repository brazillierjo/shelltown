// The panel: borderless, non-activating, above full screen, on all Spaces.
// To be taken over as is in native/Notch.
import AppKit

final class NotchPanel: NSPanel {
    static let behavior: NSWindow.CollectionBehavior = [
        .canJoinAllSpaces, .canJoinAllApplications, .fullScreenAuxiliary, .stationary, .ignoresCycle,
    ]

    var constrainsFrame = false

    // A borderless panel refuses the keyboard by default. A text field needs it:
    // becomesKeyOnlyIfNeeded makes it become key only for a view that asks for it.
    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { false }

    // Without this, AppKit may push the panel under the menu bar.
    override func constrainFrameRect(_ frameRect: NSRect, to screen: NSScreen?) -> NSRect {
        constrainsFrame ? super.constrainFrameRect(frameRect, to: screen) : frameRect
    }

    /// We create at the origin then place with setFrame.
    static func make(frame: NSRect) -> NotchPanel {
        let panel = NotchPanel(contentRect: NSRect(origin: .zero, size: frame.size),
                               styleMask: [.borderless, .nonactivatingPanel],
                               backing: .buffered, defer: false)
        panel.configure()
        panel.setFrame(frame, display: false)
        return panel
    }

    func configure() {
        isFloatingPanel = true // Changes the level: to set before level.
        level = .screenSaver
        collectionBehavior = NotchPanel.behavior
        becomesKeyOnlyIfNeeded = true
        hidesOnDeactivate = false
        worksWhenModal = true
        isOpaque = false
        backgroundColor = .clear
        hasShadow = false
        isMovable = false
        isMovableByWindowBackground = false
        isReleasedWhenClosed = false
        animationBehavior = .none
        acceptsMouseMovedEvents = true
        isExcludedFromWindowsMenu = true
    }
}
