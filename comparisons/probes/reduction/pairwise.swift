import Metal

let source = """
#include <metal_stdlib>
using namespace metal;
kernel void scale_samples(device const float *src [[buffer(0)]],
                          device float *dst [[buffer(1)]],
                          constant float &gain [[buffer(2)]],
                          uint i [[thread_position_in_grid]]) {
    dst[i] = src[i] * gain;
}
kernel void sum_pairs(device const float *src [[buffer(0)]],
                      device float *dst [[buffer(1)]],
                      constant uint &n [[buffer(2)]],
                      uint i [[thread_position_in_grid]]) {
    uint left = 2 * i;
    dst[i] = left + 1 < n ? src[left] + src[left + 1] : src[left];
}
"""

let device = MTLCreateSystemDefaultDevice()!
let queue = device.makeCommandQueue()!
let options = MTLCompileOptions()
options.mathMode = .safe
let library = try device.makeLibrary(source: source, options: options)
let scale = try device.makeComputePipelineState(function: library.makeFunction(name: "scale_samples")!)
let pair = try device.makeComputePipelineState(function: library.makeFunction(name: "sum_pairs")!)

func pairwise(_ input: [Float], gain: Float, threadgroup: Int) -> Float {
    guard !input.isEmpty else { return 0 }
    let bytes = input.count * MemoryLayout<Float>.stride
    let upload = input.withUnsafeBytes {
        device.makeBuffer(bytes: $0.baseAddress!, length: bytes, options: .storageModeShared)!
    }
    var src = device.makeBuffer(length: bytes, options: .storageModeShared)!
    var dst = device.makeBuffer(length: bytes, options: .storageModeShared)!
    let commands = queue.makeCommandBuffer()!

    func stage<P>(_ pipeline: MTLComputePipelineState, _ read: MTLBuffer,
                  _ write: MTLBuffer, _ param: P, count: Int) {
        var param = param
        let pass = commands.makeComputeCommandEncoder()!
        pass.setComputePipelineState(pipeline)
        pass.setBuffer(read, offset: 0, index: 0)
        pass.setBuffer(write, offset: 0, index: 1)
        withUnsafeBytes(of: &param) { pass.setBytes($0.baseAddress!, length: $0.count, index: 2) }
        let width = min(count, min(threadgroup, pipeline.maxTotalThreadsPerThreadgroup))
        pass.dispatchThreads(MTLSize(width: count, height: 1, depth: 1),
                             threadsPerThreadgroup: MTLSize(width: width, height: 1, depth: 1))
        pass.endEncoding()
    }

    var n = input.count
    stage(scale, upload, src, gain, count: n)
    while n > 1 {
        let next = n / 2 + n % 2
        stage(pair, src, dst, UInt32(n), count: next)
        swap(&src, &dst)
        n = next
    }
    commands.commit()
    commands.waitUntilCompleted()
    precondition(commands.status == .completed, "\(String(describing: commands.error))")
    return src.contents().assumingMemoryBound(to: Float.self).pointee
}

let a: Float = 67_108_864
let prefix: [Float] = [a, 1, -a, 1]
let odd = prefix + [0.25]
let extended: [Float] = (0..<128).flatMap { _ in prefix } + [0.25]
let nearUp = Float(bitPattern: 0x3f800001)
let nearDown = Float(bitPattern: 0x3f7ffffe)
precondition(Float(-1).addingProduct(nearUp, nearDown).bitPattern == 0xa8800000)
let checks: [([Float], Float, Float)] = [
    ([], 1, 0), (odd, 1, 0.25), (odd, 2, 0.5), (extended, 1, 0.25),
    ([-0.0], 1, -0.0), ([-0.0, -0.0, -0.0], 1, -0.0), ([nearUp, -nearUp], nearDown, 0),
    ([.greatestFiniteMagnitude, .greatestFiniteMagnitude], 1, .infinity),
    ([.infinity, -.infinity], 1, .nan),
]
for width in [7, 64] {
    for (input, gain, expected) in checks {
        let actual = pairwise(input, gain: gain, threadgroup: width)
        precondition(expected.isNaN ? actual.isNaN : actual.bitPattern == expected.bitPattern,
                     "width \(width), \(input.count) elements: got \(actual), expected \(expected)")
    }
}
print("\(device.name): \(checks.count) cases at each of two threadgroup widths (empty host-only)")

let tiny = Float.leastNonzeroMagnitude
let added = pairwise([tiny, tiny], gain: 1, threadgroup: 7)
let scaled = pairwise([.leastNormalMagnitude], gain: 0.5, threadgroup: 7)
print("subnormal sum bits: \(String(added.bitPattern, radix: 16)) (strict: 2)")
print("underflow product bits: \(String(scaled.bitPattern, radix: 16)) (strict: 400000)")
