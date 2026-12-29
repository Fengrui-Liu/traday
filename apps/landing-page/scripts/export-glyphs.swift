// Optional macOS asset generator. The website ships the resulting points,
// so glyph outlines and spacing are identical across browsers and platforms.
// Run from apps/landing-page/ with the path of the desired binary as the sole argument.

import AppKit
import CoreText
import Foundation

guard CommandLine.arguments.count == 2 else {
  fatalError("Usage: swift scripts/export-glyphs.swift <output.bin>")
}

var seed: UInt64 = 719228
func randomUnit() -> Double {
  seed = (seed &* 6_364_136_223_846_793_005) &+ 1_442_695_040_888_963_407
  return Double(seed >> 11) * 0x1p-53
}

func dateGlyphs(_ text: String) -> [[Int]] {
  let font = NSFont.systemFont(ofSize: 398, weight: .semibold) as CTFont
  var pos = 0.0
  var paths = [CGPath]()
  for (index, c) in text.utf16.enumerated() {
    var code = c
    var g = CGGlyph()
    CTFontGetGlyphsForCharacters(font, &code, &g, 1)
    let path = CTFontCreatePathForGlyph(font, g, nil)!
    let box = path.boundingBoxOfPath
    if index > 0 { pos += 29 }
    var m = CGAffineTransform(translationX: pos - box.minX, y: 0)
    paths.append(path.copy(using: &m)!)
    pos += box.width
  }
  let bounds = paths.reduce(CGRect.null) { $0.union($1.boundingBoxOfPath) }
  let scale = 276 / bounds.height
  let ox = 330 - bounds.midX * scale
  let oy = 201 + bounds.midY * scale
  var transform = CGAffineTransform(a: scale, b: 0, c: 0, d: -scale, tx: ox, ty: oy)
  let shapes = paths.map { $0.copy(using: &transform)! }
  return sample(shapes.map { $0.boundingBoxOfPath }, margin: 1.10) { index, pt in
    shapes[index].contains(pt) ? index : nil
  }
}

// Match the 34 px sidebar lockup in assets/brand/brand.css. Lay out the complete
// word before sampling so the Tr pair is kerned and the y keeps its descender.
func wordmark() -> [[Int]] {
  let text = "Traday"
  let font = NSFont.systemFont(ofSize: 34 * 0.895, weight: .semibold)
  let line = CTLineCreateWithAttributedString(
    NSAttributedString(string: text, attributes: [.font: font, .kern: -0.035 * font.pointSize]))
  let paths = text.utf16.enumerated().map { index, unit -> CGPath in
    var code = unit
    var glyph = CGGlyph()
    CTFontGetGlyphsForCharacters(font, &code, &glyph, 1)
    let x = CTLineGetOffsetForStringIndex(line, index, nil)
    var offset = CGAffineTransform(translationX: x, y: 0)
    return CTFontCreatePathForGlyph(font, glyph, &offset)!
  }
  let bounds = paths.reduce(CGRect.null) { $0.union($1.boundingBoxOfPath) }
  let scale = min(1100 / bounds.width, 337 / bounds.height) * 0.94
  var transform = CGAffineTransform(
    a: scale, b: 0, c: 0, d: -scale,
    tx: 550 - bounds.midX * scale, ty: 168.5 + bounds.midY * scale)
  let letters = paths.map { $0.copy(using: &transform)! }
  return sample(letters.map { $0.boundingBoxOfPath }, margin: 1.25) { index, point in
    guard letters[index].contains(point) else { return nil }
    return index < 3 ? 0 : 1  // Ink for Tra, gold for day.
  }
}

// Sorting along a shallow diagonal keeps nearby points together during the morph.
func sample(_ rects: [CGRect], margin: Double, color: (Int, CGPoint) -> Int?) -> [[Int]] {
  let area = rects.reduce(0.0) { $0 + $1.width * $1.height }
  let total = 12300
  let cell = margin
  let cols = Int(1200 / cell) + 5
  var grid = [CGPoint](repeating: CGPoint(x: -1000, y: -1000), count: cols * Int(410 / cell + 5))
  var result = [[Int]]()
  var attempts = 0
  while result.count < total {
    attempts += 1
    if attempts > 2_500_000 { fatalError("Could not fit all points in the glyph outlines") }
    var f = randomUnit() * area
    var index = 0
    while index < rects.count - 1 && f > rects[index].width * rects[index].height {
      f -= rects[index].width * rects[index].height
      index += 1
    }
    let rect = rects[index]
    let pt = CGPoint(
      x: rect.minX + randomUnit() * rect.width, y: rect.minY + randomUnit() * rect.height)
    guard let tint = color(index, pt) else { continue }
    let key = Int(pt.x / cell) + 1 + (2 + Int(pt.y / cell)) * cols
    var ok = true
    for x in -1...1 {
      for y in -1...1 {
        let other = grid[key + y * cols + x]
        let dx = pt.x - other.x
        let dy = pt.y - other.y
        if (dx * dx + dy * dy) < (margin * margin) {
          ok = false
          break
        }
      }
      if !ok { break }
    }
    if !ok { continue }
    grid[key] = pt
    result.append([
      Int((pt.x * 10).rounded()), Int((pt.y * 10).rounded()), tint,
    ])
  }
  return result.sorted { ($0[0] + $0[1] / 6) < ($1[0] + $1[1] / 6) }
}

let arrays = [dateGlyphs("14"), dateGlyphs("15"), wordmark()]
// Two little-endian UInt16 values per point, with the high x bit for gold.
var bytes = Data()
for arr in arrays {
  for p in arr {
    let a = UInt16(p[0]) + (p[2] > 0 ? 32768 : 0)
    let b = UInt16(p[1])
    bytes.append(contentsOf: [UInt8(a & 255), UInt8(a >> 8), UInt8(b & 255), UInt8(b >> 8)])
  }
}
try bytes.write(to: URL(fileURLWithPath: CommandLine.arguments[1]), options: .atomic)
