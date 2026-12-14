import AppKit
import ImageIO

let catalog = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
let output = catalog.appendingPathComponent("AppIcon.appiconset", isDirectory: true)
guard let mark = NSImage(contentsOf: catalog.appendingPathComponent("MelodyMark.imageset/Note.svg")),
      let colors = CGColorSpace(name: CGColorSpace.sRGB) else { exit(1) }

func render(_ size: Int, mac: Bool, name: String) throws {
    let alpha: CGImageAlphaInfo = mac ? .premultipliedLast : .noneSkipLast
    guard let context = CGContext(data: nil, width: size, height: size, bitsPerComponent: 8,
                                  bytesPerRow: size * 4, space: colors,
                                  bitmapInfo: alpha.rawValue) else { exit(1) }
    let side = CGFloat(size)
    let canvas = CGRect(x: 0, y: 0, width: side, height: side)
    let inset = mac ? round(side * 0.1) : 0
    let tile = canvas.insetBy(dx: inset, dy: inset)
    context.clear(canvas)
    if mac {
        let radius = tile.width * 0.222
        let shape = CGPath(roundedRect: tile, cornerWidth: radius, cornerHeight: radius, transform: nil)
        context.saveGState()
        context.setShadow(offset: CGSize(width: 0, height: -0.012 * side), blur: side * 0.03,
                          color: CGColor(gray: 0, alpha: 0.23))
        context.setFillColor(CGColor(gray: 1, alpha: 1))
        context.addPath(shape)
        context.fillPath()
        context.restoreGState()
        context.addPath(shape)
        context.clip()
    }
    context.interpolationQuality = .high
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
    mark.draw(in: tile, from: .zero, operation: .sourceOver, fraction: 1)
    NSGraphicsContext.restoreGraphicsState()
    guard let pixels = context.data?.assumingMemoryBound(to: UInt8.self) else { exit(1) }
    func rgb(_ x: CGFloat, _ y: CGFloat) -> (Int, Int, Int) {
        let pos = (size * Int(inset + tile.height * y) + Int(inset + tile.width * x)) * 4
        return (Int(pixels[pos]), Int(pixels[pos + 1]), Int(pixels[pos + 2]))
    }
    for point in [CGPoint(x: 0.38, y: 0.78), CGPoint(x: 0.69, y: 0.69)] {
        let (r, g, b) = rgb(point.x, point.y)
        guard r < 90 && g > 65 && b > 175 else { fatalError("Missing blue note in \(name)") }
    }
    if size >= 128 {
        let (red, green, blue) = rgb(0.6, 0.29)
        guard red < 65 && green > 145 && blue > 160, rgb(0.14, 0.15) == (255, 255, 255) else {
            fatalError("Incorrect cyan or white in \(name)")
        }
        func silver(_ x: CGFloat, _ y: CGFloat) -> Bool {
            let (r, g, b) = rgb(x, y)
            return (120...216).contains(r) && r <= g && g <= b && b - r < 52
        }
        for (x, y) in [(25, 44), (25, 57), (25, 73), (54, 17), (70, 19), (85, 21)] {
            var hits = 0
            for i in (x - 2)...(x + 2) {
                for j in (y - 2)...(y + 2) where silver(CGFloat(i) / 100, CGFloat(j) / 100) {
                    hits += 1
                }
            }
            guard hits >= 8 else { fatalError("Missing silver string in \(name) at \(x),\(y) (\(hits)/25)") }
        }
        for (x, y) in [(25, 50), (25, 65), (61, 18), (78, 18)] {
            guard rgb(CGFloat(x) / 100, CGFloat(y) / 100) == (255, 255, 255) else {
                fatalError("Missing space between strings in \(name) at \(x),\(y)")
            }
        }
    }
    guard let image = context.makeImage() else { exit(1) }
    let data = NSMutableData()
    guard let destination = CGImageDestinationCreateWithData(data, "public.png" as CFString, 1, nil) else { exit(1) }
    CGImageDestinationAddImage(destination, image, nil)
    guard CGImageDestinationFinalize(destination) else { exit(1) }
    let file = output.appendingPathComponent(name)
    let encoded = data as Data
    if (try? Data(contentsOf: file)) != encoded { try encoded.write(to: file, options: .atomic) }
}

try render(1024, mac: false, name: "AppIcon.png")
for points in [16, 32, 128, 256, 512] {
    try render(points, mac: true, name: "Mac-\(points).png")
    try render(points * 2, mac: true, name: "Mac-\(points)-2x.png")
}
