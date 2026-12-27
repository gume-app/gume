// Makes a video to test with: 12 s, standing up, moving bars and a beep.
// swift apps/ios/tools/make-video.swift video.mp4
import AVFoundation
import CoreGraphics

let (width, height, rate, seconds) = (1080, 1920, 30, 12)
let file = URL(fileURLWithPath: CommandLine.arguments[1])
try? FileManager.default.removeItem(at: file)
let writer = try AVAssetWriter(outputURL: file, fileType: .mp4)
let video = AVAssetWriterInput(
    mediaType: .video,
    outputSettings: [AVVideoCodecKey: AVVideoCodecType.h264, AVVideoWidthKey: width, AVVideoHeightKey: height])
let pictures = AVAssetWriterInputPixelBufferAdaptor(
    assetWriterInput: video,
    sourcePixelBufferAttributes: [
        kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA,
        kCVPixelBufferWidthKey as String: width, kCVPixelBufferHeightKey as String: height,
    ])
let sound = AVAssetWriterInput(
    mediaType: .audio,
    outputSettings: [AVFormatIDKey: kAudioFormatMPEG4AAC, AVSampleRateKey: 48_000, AVNumberOfChannelsKey: 1, AVEncoderBitRateKey: 96_000])
writer.add(video)
writer.add(sound)
guard writer.startWriting() else { fatalError("\(writer.error!)") }
writer.startSession(atSourceTime: .zero)

func picture(_ frame: Int) -> CVPixelBuffer {
    var made: CVPixelBuffer?
    CVPixelBufferPoolCreatePixelBuffer(nil, pictures.pixelBufferPool!, &made)
    let buffer = made!
    CVPixelBufferLockBaseAddress(buffer, [])
    defer { CVPixelBufferUnlockBaseAddress(buffer, []) }
    let context = CGContext(
        data: CVPixelBufferGetBaseAddress(buffer), width: width, height: height, bitsPerComponent: 8,
        bytesPerRow: CVPixelBufferGetBytesPerRow(buffer), space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)!
    for bar in 0..<6 {
        context.setFillColor(CGColor(red: bar % 2 == 0 ? 0.9 : 0.2, green: Double(bar) / 6, blue: bar > 2 ? 0.8 : 0.1, alpha: 1))
        context.fill(CGRect(x: bar * width / 6, y: 0, width: width / 6, height: height))
    }
    context.setFillColor(CGColor(gray: 1, alpha: 1))
    context.fill(CGRect(x: frame * 7 % width, y: frame * 11 % height, width: 200, height: 200))
    return buffer
}

let block = 4_800
let format = AVAudioFormat(standardFormatWithSampleRate: 48_000, channels: 1)!.formatDescription
func beep(_ index: Int) -> CMSampleBuffer {
    var samples = (0..<block).map { Float(0.2 * sin(2 * Double.pi * 440 * Double(index * block + $0) / 48_000)) }
    var data: CMBlockBuffer?
    let size = block * 4
    CMBlockBufferCreateWithMemoryBlock(
        allocator: nil, memoryBlock: nil, blockLength: size, blockAllocator: nil, customBlockSource: nil, offsetToData: 0,
        dataLength: size, flags: kCMBlockBufferAssureMemoryNowFlag, blockBufferOut: &data)
    CMBlockBufferReplaceDataBytes(with: &samples, blockBuffer: data!, offsetIntoDestination: 0, dataLength: size)
    var made: CMSampleBuffer?
    CMAudioSampleBufferCreateReadyWithPacketDescriptions(
        allocator: nil, dataBuffer: data!, formatDescription: format, sampleCount: block,
        presentationTimeStamp: CMTime(value: CMTimeValue(index * block), timescale: 48_000), packetDescriptions: nil, sampleBufferOut: &made)
    return made!
}

var (frame, part) = (0, 0)
while frame < rate * seconds || part < seconds * 10 {
    if frame < rate * seconds, video.isReadyForMoreMediaData {
        pictures.append(picture(frame), withPresentationTime: CMTime(value: CMTimeValue(frame), timescale: CMTimeScale(rate)))
        frame += 1
        if frame == rate * seconds { video.markAsFinished() }
    } else if part < seconds * 10, sound.isReadyForMoreMediaData {
        sound.append(beep(part))
        part += 1
        if part == seconds * 10 { sound.markAsFinished() }
    } else {
        usleep(1_000)
    }
}
await writer.finishWriting()
guard writer.status == .completed else { fatalError("\(writer.error!)") }
