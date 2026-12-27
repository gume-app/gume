// Says what is inside an exported video, and fails if it isn't one that plays:
// swift apps/ios/tools/check-export.swift video.mp4
import AVFoundation

let asset = AVURLAsset(url: URL(fileURLWithPath: CommandLine.arguments[1]))
let seconds = try await asset.load(.duration).seconds
let videos = try await asset.loadTracks(withMediaType: .video)
let sounds = try await asset.loadTracks(withMediaType: .audio)
guard let video = videos.first, !sounds.isEmpty, seconds > 1 else {
    print("no picture, no sound or too short: \(videos.count) \(sounds.count) \(seconds) s")
    exit(1)
}
let (size, rate) = try await video.load(.naturalSize, .nominalFrameRate)
let reader = try AVAssetReader(asset: asset)
let output = AVAssetReaderTrackOutput(
    track: video, outputSettings: [kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA])
reader.add(output)
reader.startReading()
var frames = 0
while output.copyNextSampleBuffer() != nil { frames += 1 }
print("\(Int(size.width))x\(Int(size.height)), \(rate) frames a second, \(seconds) s, \(frames) frames decoded, with sound")
exit(reader.status == .completed && frames > Int(seconds * Double(rate) * 0.95) ? 0 : 1)
