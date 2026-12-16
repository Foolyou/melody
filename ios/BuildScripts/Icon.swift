import AppKit
import ImageIO

let source = URL(fileURLWithPath: CommandLine.arguments[1])
let output = URL(fileURLWithPath: CommandLine.arguments[2])
guard let art = NSImage(contentsOf: source),
      let space = CGColorSpace(name: CGColorSpace.sRGB),
      let canvas = CGContext(data: nil, width: 1024, height: 1024, bitsPerComponent: 8,
                             bytesPerRow: 4096, space: space, bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)
    else { exit(1) }
let rect = CGRect(x: 0, y: 0, width: 1024, height: 1024)
NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = NSGraphicsContext(cgContext: canvas, flipped: false)
art.draw(in: rect)
NSGraphicsContext.restoreGraphicsState()
let data = NSMutableData()
guard let result = canvas.makeImage(),
      let destination = CGImageDestinationCreateWithData(data, "public.png" as CFString, 1, nil) else { exit(1) }
CGImageDestinationAddImage(destination, result, nil)
guard CGImageDestinationFinalize(destination) else { exit(1) }
let encoded = data as Data
if (try? Data(contentsOf: output)) != encoded { try encoded.write(to: output, options: .atomic) }
