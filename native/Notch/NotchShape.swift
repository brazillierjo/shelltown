// Notch shape with concave corners and a Core Animation spring, without activating the app.
import AppKit
import QuartzCore

struct NotchShapeSpec {
    var bodyWidth: CGFloat
    var bodyHeight: CGFloat
    var ear: CGFloat     // Concave radius at the top, where the shape meets the edge of the screen.
    var bottom: CGFloat  // Rayon convexe en bas.
}

/// Same sequence of elements whatever the size: this is what makes it possible to animate "path".
func notchPath(_ spec: NotchShapeSpec, in bounds: CGRect, offsetY: CGFloat = 0) -> CGPath {
    let k: CGFloat = 0.5523 // Approximation of a quarter circle by a cubic curve.
    let top = bounds.maxY + offsetY
    let left = bounds.midX - spec.bodyWidth / 2
    let right = bounds.midX + spec.bodyWidth / 2
    let low = top - spec.bodyHeight
    let e = spec.ear, b = spec.bottom

    let path = CGMutablePath()
    path.move(to: CGPoint(x: left - e, y: top))
    path.addCurve(to: CGPoint(x: left, y: top - e),
                  control1: CGPoint(x: left - e + k * e, y: top),
                  control2: CGPoint(x: left, y: top - e + k * e))
    path.addLine(to: CGPoint(x: left, y: low + b))
    path.addCurve(to: CGPoint(x: left + b, y: low),
                  control1: CGPoint(x: left, y: low + b - k * b),
                  control2: CGPoint(x: left + b - k * b, y: low))
    path.addLine(to: CGPoint(x: right - b, y: low))
    path.addCurve(to: CGPoint(x: right, y: low + b),
                  control1: CGPoint(x: right - b + k * b, y: low),
                  control2: CGPoint(x: right, y: low + b - k * b))
    path.addLine(to: CGPoint(x: right, y: top - e))
    path.addCurve(to: CGPoint(x: right + e, y: top),
                  control1: CGPoint(x: right, y: top - e + k * e),
                  control2: CGPoint(x: right + e - k * e, y: top))
    path.closeSubpath()
    return path
}

enum NotchCadence: String {
    case ips120 = "120", strict120 = "120x", ips60 = "60", systeme = "defaut"

    var range: CAFrameRateRange? {
        switch self {
        case .ips120: return CAFrameRateRange(minimum: 80, maximum: 120, preferred: 120)
        case .strict120: return CAFrameRateRange(minimum: 120, maximum: 120, preferred: 120)
        case .ips60: return CAFrameRateRange(minimum: 30, maximum: 60, preferred: 60)
        case .systeme: return nil
        }
    }
}

/// Spring on the path. Resumes from the displayed position, hence interruptible.
@discardableResult
func springPath(on layer: CAShapeLayer, to target: CGPath, cadence: NotchCadence,
                stiffness: CGFloat = 340, damping: CGFloat = 26, completion: (() -> Void)? = nil) -> CFTimeInterval {
    let spring = CASpringAnimation(keyPath: "path")
    spring.fromValue = layer.presentation()?.path ?? layer.path
    spring.toValue = target
    spring.mass = 1
    spring.stiffness = stiffness
    spring.damping = damping
    spring.initialVelocity = 0
    spring.duration = spring.settlingDuration
    if let range = cadence.range { spring.preferredFrameRateRange = range }

    CATransaction.begin()
    CATransaction.setDisableActions(true)
    CATransaction.setCompletionBlock(completion)
    layer.path = target
    layer.add(spring, forKey: "path")
    CATransaction.commit()
    return spring.duration
}
