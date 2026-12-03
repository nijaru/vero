import Metal

let source = """
#include <metal_stdlib>
using namespace metal;
kernel void remap(device const uchar *src [[buffer(0)]],
                  device uchar *dst [[buffer(1)]],
                  constant uchar *table [[buffer(2)]],
                  constant uint &n [[buffer(3)]],
                  uint i [[thread_position_in_grid]]) {
    if (i < n) dst[i] = table[src[i]];
}
"""

let device = MTLCreateSystemDefaultDevice()!
let queue = device.makeCommandQueue()!
let library = try device.makeLibrary(source: source, options: nil)
let pipeline = try device.makeComputePipelineState(function: library.makeFunction(name: "remap")!)

func render(_ input: [UInt8], _ table: [UInt8]) -> [UInt8] {
    precondition(!input.isEmpty && table.count == 256)
    let src = input.withUnsafeBytes {
        device.makeBuffer(bytes: $0.baseAddress!, length: input.count, options: .storageModeShared)!
    }
    let dst = device.makeBuffer(length: input.count, options: .storageModeShared)!
    let commands = queue.makeCommandBuffer()!
    let pass = commands.makeComputeCommandEncoder()!
    pass.setComputePipelineState(pipeline)
    pass.setBuffer(src, offset: 0, index: 0)
    pass.setBuffer(dst, offset: 0, index: 1)
    table.withUnsafeBytes { pass.setBytes($0.baseAddress!, length: $0.count, index: 2) }
    var count = UInt32(input.count)
    pass.setBytes(&count, length: MemoryLayout<UInt32>.size, index: 3)
    let width = min(input.count, min(32, pipeline.maxTotalThreadsPerThreadgroup))
    pass.dispatchThreads(MTLSize(width: input.count, height: 1, depth: 1),
                         threadsPerThreadgroup: MTLSize(width: width, height: 1, depth: 1))
    pass.endEncoding()
    commands.commit()
    commands.waitUntilCompleted()
    precondition(commands.status == .completed, "\(String(describing: commands.error))")
    return Array(UnsafeBufferPointer(start: dst.contents().assumingMemoryBound(to: UInt8.self), count: input.count))
}

let allBytes = (0..<256).map { UInt8($0) }
var curve = allBytes.map { UInt8.max - $0 }
let palette = curve
curve[0] = 7
let inputs: [[UInt8]] = [[0, 1, 127, 255], [255, 0, 255], allBytes]
for input in inputs {
    let cpu = input.map { palette[Int($0)] }
    let expected = input.map { UInt8.max - $0 }
    precondition(cpu == expected)
    precondition(render(input, palette) == cpu)
}
print("\(device.name): snapshot agreed on CPU and GPU, 3 images / 263 pixels")
