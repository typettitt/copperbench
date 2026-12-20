// Build-time macOS icon. Draw at each native size for crisp small versions.
import AppKit

func ink(_ red: CGFloat, _ green: CGFloat, _ blue: CGFloat) -> NSColor {
    NSColor(srgbRed: red/255, green: green/255, blue: blue/255, alpha: 1)
}

func draw(_ pixels: Int, _ url: URL) throws {
    let image = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: pixels, pixelsHigh: pixels,
        bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: image)
    let scale = CGFloat(pixels) / 1024
    NSGraphicsContext.current!.cgContext.scaleBy(x: scale, y: scale)
    let tile = NSBezierPath(roundedRect: NSRect(x: 88,y: 88,width: 848,height: 848), xRadius: 194, yRadius: 194)
    let navy = ink(6, 18, 36)
    NSGradient(starting: ink(34, 62, 94), ending: navy)!.draw(in: tile, angle: -68)
    ink(63, 92, 126).setStroke()
    tile.lineWidth = 9
    tile.stroke()
    let port = NSBezierPath()
    port.move(to: CGPoint(x: 278, y: 798))
    port.line(to: CGPoint(x: 746, y: 798))
    port.curve(to: CGPoint(x: 818, y: 726), controlPoint1: CGPoint(x: 786,y: 798), controlPoint2: CGPoint(x: 818,y: 766))
    for (x,y) in [(818,356),(682,356),(682,286),(608,286),(608,220),
                  (416,220),(416,286),(342,286),(342,356),(206,356),(206,726)] {
        port.line(to: CGPoint(x: x, y: y))
    }
    port.curve(to: CGPoint(x: 278, y: 798), controlPoint1: CGPoint(x:206,y:766), controlPoint2: CGPoint(x:238,y:798))
    port.close()
    NSGradient(starting: ink(94, 255, 210), ending: ink(58, 158, 255))!.draw(in:port,angle:-62)
    navy.setFill()
    let cavity = NSBezierPath(roundedRect:NSRect(x:260,y:412,width:504,height:332),xRadius:28,yRadius:28)
    cavity.fill()
    ink(99, 248, 220).setFill()
    if pixels >= 32 {
        for i in 0..<8 {
            NSBezierPath(roundedRect:NSRect(x:312+i*53,y:667,width:29,height:82),xRadius:10,yRadius:10).fill()
        }
    }
    let pulse = NSBezierPath()
    pulse.move(to: CGPoint(x: 259, y: 535))
    for (x,y) in [(396,535),(461,623),(535,455),(600,553),(647,535),(765,535)] {
        pulse.line(to: CGPoint(x:x,y:y))
    }
    pulse.lineWidth = pixels <= 32 ? 49 : 34
    pulse.lineJoinStyle = .round
    NSColor.white.setStroke()
    pulse.stroke()
    NSGraphicsContext.restoreGraphicsState()
    try image.representation(using:.png,properties:[:])!.write(to:url)
}

let root = URL(fileURLWithPath: CommandLine.arguments[1])
for side in [16,32,128,256,512] {
    for multiplier in 1...2 {
        let suffix = multiplier == 1 ? "" : "@2x"
        let name = "icon_\(side)x\(side)\(suffix).png"
        try draw(side * multiplier, root.appendingPathComponent(name))
    }
}
