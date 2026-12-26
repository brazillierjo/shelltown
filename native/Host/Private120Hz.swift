// With `WebHost.setPrivate`, the only places in the project that touch a private WebKit preference. Compatible only with a
// distribution outside the App Store.
//
// WKWebView caps requestAnimationFrame at 60 fps, even on a ProMotion display (WebKit bug 294338, measured on
// macOS 27.2: 60.0 without this preference, 120.0 with it). If the selectors disappear, we stay at 60 fps, without a crash.
// Decision 0001, obligation 8.
//
// Off by default, decision 0006: with it, rAF goes to 120 but the display only shows 60 frames per second (measured
// by xctrace and by ScreenCaptureKit), for extra CPU. It is only turned on through the preference key below.
import Foundation
import WebKit

enum Private120Hz {
    private static let featureKey = "PreferPageRenderingUpdatesNear60FPSEnabled"
    /// Preference key, set to true to try it. Launch with `-ShelltownUnlock120Hz YES`.
    static let defaultsKey = "ShelltownUnlock120Hz"

    /// To call before creating the web view. Returns true if the preference could be lifted.
    @discardableResult
    static func apply(to preferences: WKPreferences) -> Bool {
        let featuresSelector = NSSelectorFromString("_features")
        let setSelector = NSSelectorFromString("_setEnabled:forFeature:")
        let keySelector = NSSelectorFromString("key")
        let preferencesClass: AnyObject = WKPreferences.self
        guard preferencesClass.responds(to: featuresSelector), preferences.responds(to: setSelector),
              let features = preferencesClass.perform(featuresSelector)?.takeUnretainedValue() as? [NSObject] else { return false }
        for feature in features where feature.responds(to: keySelector) {
            guard (feature.value(forKey: "key") as? String) == featureKey else { continue }
            typealias SetFeature = @convention(c) (AnyObject, Selector, Bool, AnyObject) -> Void
            let setFeature = unsafeBitCast(preferences.method(for: setSelector), to: SetFeature.self)
            setFeature(preferences, setSelector, false, feature)
            return true
        }
        return false
    }
}
