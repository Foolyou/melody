import CoreGraphics
import Foundation
import ImageIO

let file = URL(fileURLWithPath: CommandLine.arguments[1])
guard let colors = CGColorSpace(name: CGColorSpace.sRGB),
      let context = CGContext(data: nil, width: 1024, height: 1024, bitsPerComponent: 8,
                              bytesPerRow: 4096, space: colors,
                              bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue) else { exit(1) }
context.setFillColor(red: 20/255, green: 99/255, blue: 83/255, alpha: 1)
context.fill(CGRect(x: 0, y: 0, width: 1024, height: 1024))
context.translateBy(x: 0, y: 1048)
context.scaleBy(x: 1024/48, y: -1024/48)
context.setLineWidth(3.5)
context.setLineCap(.round)
context.setStrokeColor(red: 249/255, green: 1, blue: 235/255, alpha: 1)
context.move(to: CGPoint(x: 8, y: 27))
context.addCurve(to: CGPoint(x: 16, y: 15), control1: CGPoint(x: 12, y: 27), control2: CGPoint(x: 12, y: 15))
context.addCurve(to: CGPoint(x: 22, y: 34), control1: CGPoint(x: 20, y: 15), control2: CGPoint(x: 18, y: 34))
context.addCurve(to: CGPoint(x: 30, y: 10), control1: CGPoint(x: 26, y: 34), control2: CGPoint(x: 26, y: 10))
context.addCurve(to: CGPoint(x: 35, y: 31), control1: CGPoint(x: 34, y: 10), control2: CGPoint(x: 31, y: 31))
context.addCurve(to: CGPoint(x: 40, y: 24), control1: CGPoint(x: 37, y: 31), control2: CGPoint(x: 38, y: 26))
context.strokePath()
let data = NSMutableData()
guard let image = context.makeImage(),
      let destination = CGImageDestinationCreateWithData(data, "public.png" as CFString, 1, nil) else { exit(1) }
CGImageDestinationAddImage(destination, image, nil)
guard CGImageDestinationFinalize(destination) else { exit(1) }
let encoded = data as Data
if (try? Data(contentsOf: file)) != encoded { try encoded.write(to: file, options: .atomic) }
