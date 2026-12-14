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
        context.setFillColor(CGColor(gray: 1, alpha: 1))
        context.addPath(shape)
        context.fillPath()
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
    func check(_ x: CGFloat, _ y: CGFloat, _ color: (Int, Int, Int), tolerance: Int = 12) {
        let (r, g, b) = rgb(x, y)
        guard abs(r - color.0) <= tolerance, abs(g - color.1) <= tolerance, abs(b - color.2) <= tolerance else {
            fatalError("Incorrect color in \(name) at \(x),\(y): \(r),\(g),\(b)")
        }
    }
    let blue = (0, 114, 186)
    let cyan = (4, 191, 220)
    let eye = (0, 58, 97)
    check(0.31, 0.75, blue, tolerance: size < 32 ? 68 : 18)
    check(0.66, 0.64, blue, tolerance: size < 32 ? 68 : 18)
    if size >= 32 {
        check(0.469, 0.261, eye, tolerance: size < 64 ? 65 : 18)
        check(0.608, 0.287, eye, tolerance: size < 64 ? 65 : 18)
        check(0.54, 0.275, cyan, tolerance: size < 64 ? 36 : 18)
    }
    if size >= 128 {
        check(0.38, 0.21, cyan)
        check(0.74, 0.331, cyan)
        check(0.37, 0.53, blue)
        check(0.75, 0.47, blue)
        for (x, y) in [(14, 15), (25, 44), (25, 57), (54, 12), (70, 17), (86, 21), (50, 51)] {
            check(CGFloat(x) / 100, CGFloat(y) / 100, (255, 255, 255), tolerance: 1)
        }
        var area = 0, sumX = 0, sumY = 0
        for x in 5...95 {
            for y in 5...95 {
                let (r, g, b) = rgb(CGFloat(x) / 100, CGFloat(y) / 100)
                if r < 105 && g > 74 && b > 140 {
                    area += 1
                    sumX += x
                    sumY += y
                }
            }
        }
        guard (2100...2600).contains(area), abs(sumX - 50 * area) < 4 * area, abs(sumY - 50 * area) < 4 * area else {
            fatalError("Incorrect note size or alignment in \(name)")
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
