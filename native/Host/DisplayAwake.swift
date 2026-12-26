// The screen kept awake while the person asks for it (the page's cup in the top bar, `KeepAwake`): a display-sleep assertion held
// by the app, as `caffeinate -d` does, and released when it is turned off. Nothing is launched; macOS drops the assertion with the
// process, whatever ends it.
import Foundation
import IOKit.pwr_mgt

final class DisplayAwake {
    private var assertion: IOPMAssertionID = 0
    private var held = false

    func set(_ on: Bool) {
        if on == held { return }
        if on {
            let reason = "Shelltown keeps the screen awake, as asked in its top bar" as CFString
            held = IOPMAssertionCreateWithName(kIOPMAssertionTypePreventUserIdleDisplaySleep as CFString,
                                               IOPMAssertionLevel(kIOPMAssertionLevelOn), reason, &assertion) == kIOReturnSuccess
        } else {
            IOPMAssertionRelease(assertion)
            held = false
        }
    }
}
