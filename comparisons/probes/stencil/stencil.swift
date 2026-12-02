import Metal

let source = """
#include <metal_stdlib>
using namespace metal;
kernel void stencil(device const uint *src [[buffer(0)]],
                    device uint *dst [[buffer(1)]],
                    constant uint &n [[buffer(2)]],
                    uint i [[thread_position_in_grid]]) {
    if (i >= n) return;
    uint left = i > 0 ? src[i - 1] : 0;
    uint right = i + 1 < n ? src[i + 1] : 0;
    dst[i] = (left + src[i]) + right;
}
"""

func scalar(_ input: [UInt32]) -> [UInt32] {
    input.indices.map { i in
        let left: UInt32 = i > 0 ? input[i - 1] : 0
        let right: UInt32 = i + 1 < input.count ? input[i + 1] : 0
        return (left &+ input[i]) &+ right
    }
}

func run(
    _ input: [UInt32], device: MTLDevice, queue: MTLCommandQueue,
    pipeline: MTLComputePipelineState
) -> [UInt32] {
    precondition(!input.isEmpty)
    let size = input.count * MemoryLayout<UInt32>.stride
    let upload = input.withUnsafeBytes {
        device.makeBuffer(bytes: $0.baseAddress!, length: size, options: .storageModeShared)!
    }
    let out = device.makeBuffer(length: size, options: .storageModeShared)!
    let privateTracked: MTLResourceOptions = [.storageModePrivate, .hazardTrackingModeTracked]
    let a = device.makeBuffer(length: size, options: privateTracked)!
    let b = device.makeBuffer(length: size, options: privateTracked)!
    let commands = queue.makeCommandBuffer()!
    let prepare = commands.makeBlitCommandEncoder()!
    prepare.copy(from: upload, sourceOffset: 0, to: a, destinationOffset: 0, size: size)
    prepare.fill(buffer: b, range: 0..<size, value: 0)
    prepare.endEncoding()

    var n = UInt32(input.count)
    for (src, dst) in [(a, b), (b, a)] {
        let pass = commands.makeComputeCommandEncoder()!
        pass.setComputePipelineState(pipeline)
        pass.setBuffer(src, offset: 0, index: 0)
        pass.setBuffer(dst, offset: 0, index: 1)
        pass.setBytes(&n, length: MemoryLayout<UInt32>.stride, index: 2)
        let width = min(64, min(input.count, pipeline.maxTotalThreadsPerThreadgroup))
        pass.dispatchThreads(MTLSize(width: input.count, height: 1, depth: 1),
                             threadsPerThreadgroup: MTLSize(width: width, height: 1, depth: 1))
        pass.endEncoding()
    }

    let read = commands.makeBlitCommandEncoder()!
    read.copy(from: a, sourceOffset: 0, to: out, destinationOffset: 0, size: size)
    read.endEncoding()
    commands.commit()
    commands.waitUntilCompleted()
    precondition(commands.status == .completed, "\(String(describing: commands.error))")
    return Array(UnsafeBufferPointer(start: out.contents().assumingMemoryBound(to: UInt32.self), count: input.count))
}

let device = MTLCreateSystemDefaultDevice()!
let queue = device.makeCommandQueue()!
let library = try device.makeLibrary(source: source, options: nil)
let pipeline = try device.makeComputePipelineState(function: library.makeFunction(name: "stencil")!)
let checks: [[UInt32]] = [
    [1, 2, 4, 8], [17], [.max, 1, .max, 2],
    (0..<131).map { UInt32($0) &* 0x8512_7afb },
    (0..<4099).map { UInt32($0 ^ ($0 >> 2)) &* 0x7f42_3bc5 },
]
for input in checks {
    precondition(run(input, device: device, queue: queue, pipeline: pipeline) == scalar(scalar(input)))
}
precondition(scalar(scalar(checks[0])) == [10, 24, 33, 26])
print("\(device.name): two private-buffer passes, \(checks.count) cases / \(checks.reduce(0) { $0 + $1.count }) elements")
