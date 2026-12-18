// OCR an image with Apple's Vision document recognizer (macOS 26+).
// Prints JSON: {"width","height","blocks":[{"type","text","bbox",["rows"]}]}
// bbox is [x, y, w, h] in pixels, origin top-left. Blocks are in reading order (top to bottom).
import Foundation
import Vision
import ImageIO

struct Block: Encodable {
    let type: String
    let text: String
    let bbox: [Double]
    var rows: [[String]]? = nil
}

struct Output: Encodable {
    let width: Int
    let height: Int
    let blocks: [Block]
}

func pixels(_ rect: NormalizedRect, _ w: Int, _ h: Int) -> [Double] {
    let r = rect.toImageCoordinates(CGSize(width: w, height: h), origin: .upperLeft)
    return [r.minX, r.minY, r.width, r.height].map { (Double($0) * 10).rounded() / 10.0 }
}

func overlaps(_ a: [Double], _ b: [Double]) -> Bool {
    let cx = a[0] + a[2] / 2, cy = a[1] + a[3] / 2
    return cx >= b[0] && cx <= b[0] + b[2] && cy >= b[1] && cy <= b[1] + b[3]
}

let path = CommandLine.arguments[1]
guard let src = CGImageSourceCreateWithURL(URL(fileURLWithPath: path) as CFURL, nil),
      let image = CGImageSourceCreateImageAtIndex(src, 0, nil) else {
    FileHandle.standardError.write("cannot read \(path)\n".data(using: .utf8)!)
    exit(1)
}
let w = image.width, h = image.height

var request = RecognizeDocumentsRequest()
request.textRecognitionOptions.useLanguageCorrection = true
request.textRecognitionOptions.recognitionLanguages = [Locale.Language(identifier: "en-US")]

let observations = try await request.perform(on: image)
var blocks: [Block] = []
for obs in observations {
    let doc = obs.document
    var tableBoxes: [[Double]] = []
    for table in doc.tables {
        let box = pixels(table.boundingRegion.boundingBox, w, h)
        tableBoxes.append(box)
        let rows = table.rows.map { row in row.map { $0.content.text.transcript.replacingOccurrences(of: "\n", with: " ") } }
        blocks.append(Block(type: "table", text: rows.map { $0.joined(separator: " ") }.joined(separator: "\n"), bbox: box, rows: rows))
    }
    for list in doc.lists {
        let box = pixels(list.boundingRegion.boundingBox, w, h)
        if tableBoxes.contains(where: { overlaps(box, $0) }) { continue }
        blocks.append(Block(type: "list", text: list.items.map { $0.itemString }.joined(separator: "\n"), bbox: box))
    }
    for para in doc.paragraphs {
        let box = pixels(para.boundingRegion.boundingBox, w, h)
        if tableBoxes.contains(where: { overlaps(box, $0) }) { continue }
        let isTitle = doc.title.map { $0.transcript == para.transcript } ?? false
        blocks.append(Block(type: isTitle ? "title" : "paragraph", text: para.transcript, bbox: box))
    }
}
blocks.sort { ($0.bbox[1], $0.bbox[0]) < ($1.bbox[1], $1.bbox[0]) }

let enc = JSONEncoder()
enc.outputFormatting = [.prettyPrinted, .withoutEscapingSlashes]
print(String(data: try enc.encode(Output(width: w, height: h, blocks: blocks)), encoding: .utf8)!)
