import AppKit

/// Menu bar icon: the app icon's cocktail shaker with its tunnel mouth.
/// Dimmed: no tunnel running. Solid: at least one running. Solid with a red dot: one failed.
enum StatusIcon {
    private static let idle = glyph(dimmed: true)
    private static let active = glyph(dimmed: false)
    private static let error = withRedDot(active)

    static func image(for state: GlobalStateView) -> NSImage {
        switch state {
        case .idle: idle
        case .active: active
        case .error: error
        }
    }

    // The shaker occupies x 82…174, y 34…222 of AppIcon.svg's 256-unit grid.
    private static let height: CGFloat = 16
    private static let scale = (height - 1.5) / 188
    private static let size = NSSize(width: 12, height: height)

    /// Template image: the menu bar tints it for light and dark.
    static func glyph(dimmed: Bool) -> NSImage {
        let image = NSImage(size: size, flipped: false) { _ in
            draw(dimmed: dimmed)
            return true
        }
        image.isTemplate = true
        image.accessibilityDescription = L("icon.label")
        return image
    }

    /// A point of the 256-unit drawing, placed in the canvas (y flipped: AppKit's origin is bottom-left).
    private static func point(_ x: CGFloat, _ y: CGFloat) -> NSPoint {
        NSPoint(x: (x - 128) * scale + size.width / 2, y: (222 - y) * scale + 0.75)
    }

    /// A quadratic curve as AppKit's cubic one.
    private static func quad(_ path: NSBezierPath, control: NSPoint, to end: NSPoint) {
        let start = path.currentPoint
        path.curve(
            to: end,
            controlPoint1: NSPoint(x: start.x + 2 / 3 * (control.x - start.x), y: start.y + 2 / 3 * (control.y - start.y)),
            controlPoint2: NSPoint(x: end.x + 2 / 3 * (control.x - end.x), y: end.y + 2 / 3 * (control.y - end.y)))
    }

    private static func draw(dimmed: Bool) {
        // An outline is too heavy at 16 pt: the idle state is the same drawing, half as dark.
        NSColor.black.withAlphaComponent(dimmed ? 0.45 : 1).set()
        let cap = NSBezierPath()
        cap.move(to: point(104, 66))
        quad(cap, control: point(104, 36), to: point(128, 36))
        quad(cap, control: point(152, 36), to: point(152, 66))
        cap.close()

        let strainer = NSBezierPath()
        strainer.move(to: point(90, 74))
        for p in [point(166, 74), point(174, 96), point(82, 96)] { strainer.line(to: p) }
        strainer.close()

        // The body and the tunnel mouth cut into it (even-odd: the mouth is a hole).
        let body = NSBezierPath()
        body.windingRule = .evenOdd
        body.move(to: point(84, 104))
        body.line(to: point(172, 104))
        body.line(to: point(162, 212))
        quad(body, control: point(161, 222), to: point(151, 222))
        body.line(to: point(105, 222))
        quad(body, control: point(95, 222), to: point(94, 212))
        body.close()
        body.move(to: point(108, 206))
        body.line(to: point(108, 162))
        body.appendArc(withCenter: point(128, 162), radius: 20 * scale, startAngle: 180, endAngle: 0, clockwise: true)
        body.line(to: point(148, 206))
        body.close()

        for path in [cap, strainer, body] { path.fill() }
    }

    /// The red dot rules out template mode: the drawing is tinted with the menu bar text color
    /// at render time (light or dark).
    private static func withRedDot(_ base: NSImage) -> NSImage {
        let size = base.size
        let image = NSImage(size: NSSize(width: size.width + 3, height: size.height), flipped: false) { rect in
            let tinted = NSImage(size: size, flipped: false) { r in
                base.draw(in: r)
                NSColor.labelColor.set()
                r.fill(using: .sourceAtop)
                return true
            }
            tinted.draw(in: NSRect(origin: .zero, size: size))
            let dot = NSRect(x: rect.maxX - 5, y: rect.minY, width: 5, height: 5)
            NSColor.systemRed.setFill()
            NSBezierPath(ovalIn: dot).fill()
            return true
        }
        image.isTemplate = false
        image.accessibilityDescription = L("icon.labelError")
        return image
    }
}
