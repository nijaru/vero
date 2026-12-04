import Accelerate
import Metal

let device = MTLCreateSystemDefaultDevice()!
let queue = device.makeCommandQueue()!
let source = """
#include <metal_stdlib>
using namespace metal;

uint bin_for(uchar value, uint invert) {
    return invert == 0 ? uint(value) : 255u - uint(value);
}

kernel void count(device const uchar *pixels [[buffer(0)]],
                  device atomic_uint *bins [[buffer(1)]],
                  constant uint &invert [[buffer(2)]],
                  constant uint &n [[buffer(3)]],
                  uint i [[thread_position_in_grid]]) {
    if (i < n) atomic_fetch_add_explicit(&bins[bin_for(pixels[i], invert)], 1u, memory_order_relaxed);
}

kernel void grouped(device const uchar *pixels [[buffer(0)]],
                    device atomic_uint *bins [[buffer(1)]],
                    constant uint &invert [[buffer(2)]],
                    constant uint &n [[buffer(3)]],
                    uint i [[thread_position_in_grid]],
                    uint lane [[thread_index_in_threadgroup]],
                    uint size [[threads_per_threadgroup]]) {
    threadgroup atomic_uint scratch[256];
    for (uint b = lane; b < 256; b += size) {
        atomic_store_explicit(&scratch[b], 0u, memory_order_relaxed);
    }
    threadgroup_barrier(mem_flags::mem_threadgroup);
    if (i < n) atomic_fetch_add_explicit(&scratch[bin_for(pixels[i], invert)], 1u, memory_order_relaxed);
    threadgroup_barrier(mem_flags::mem_threadgroup);
    for (uint b = lane; b < 256; b += size) {
        uint count = atomic_load_explicit(&scratch[b], memory_order_relaxed);
        if (count > 0) atomic_fetch_add_explicit(&bins[b], count, memory_order_relaxed);
    }
}
"""
let lib = try device.makeLibrary(source: source, options: nil)
let pipelines = try ["count", "grouped"].map {
    try device.makeComputePipelineState(function: lib.makeFunction(name: $0)!)
}

func histogram(_ pixels: [UInt8], inverted: Bool, width: Int, pipeline: MTLComputePipelineState) -> [UInt32] {
    precondition(UInt64(pixels.count) <= UInt64(UInt32.max))
    precondition(width <= pipeline.maxTotalThreadsPerThreadgroup)
    var zeros = [UInt32](repeating: 0, count: 256)
    guard !pixels.isEmpty else { return zeros }
    let input = pixels.withUnsafeBytes {
        device.makeBuffer(bytes: $0.baseAddress!, length: $0.count, options: .storageModeShared)!
    }
    let output = zeros.withUnsafeMutableBytes {
        device.makeBuffer(bytes: $0.baseAddress!, length: $0.count, options: .storageModeShared)!
    }
    let command = queue.makeCommandBuffer()!
    let pass = command.makeComputeCommandEncoder()!
    pass.setComputePipelineState(pipeline)
    pass.setBuffer(input, offset: 0, index: 0)
    pass.setBuffer(output, offset: 0, index: 1)
    var invert: UInt32 = inverted ? 1 : 0
    pass.setBytes(&invert, length: MemoryLayout<UInt32>.size, index: 2)
    var n = UInt32(pixels.count)
    pass.setBytes(&n, length: MemoryLayout<UInt32>.size, index: 3)
    pass.dispatchThreadgroups(MTLSize(width: (pixels.count + width - 1) / width, height: 1, depth: 1),
                              threadsPerThreadgroup: MTLSize(width: width, height: 1, depth: 1))
    pass.endEncoding()
    command.commit()
    command.waitUntilCompleted()
    precondition(command.status == .completed, "\(String(describing: command.error))")
    return Array(UnsafeBufferPointer(start: output.contents().assumingMemoryBound(to: UInt32.self), count: 256))
}

func planarHistogram(_ pixels: [UInt8]) -> [UInt] {
    var counts = [UInt](repeating: 0, count: 256)
    guard !pixels.isEmpty else { return counts }
    // vImage_Buffer takes a mutable raw pointer, though this operation reads it.
    var input = pixels
    let status = input.withUnsafeMutableBytes { bytes in
        var plane = vImage_Buffer(data: bytes.baseAddress, height: 1,
                                  width: UInt(bytes.count), rowBytes: bytes.count)
        return counts.withUnsafeMutableBufferPointer {
            vImageHistogramCalculation_Planar8(&plane, $0.baseAddress!, vImage_Flags(kvImageNoFlags))
        }
    }
    precondition(status == kvImageNoError)
    return counts
}

let inputs: [[UInt8]] = [[], [255], [32, 10, 35, 121, 65, 66],
    [UInt8](repeating: 255, count: 65_537), (0..<70003).map { UInt8(truncatingIfNeeded: $0 * 31) }]
for input in inputs {
    let planar = planarHistogram(input)
    var rebinned = [UInt](repeating: 0, count: 256)
    for (bin, count) in planar.enumerated() { rebinned[bin & 1] += count }
    var directParity = [UInt](repeating: 0, count: 256)
    for sample in input { directParity[Int(sample & 1)] += 1 }
    precondition(rebinned == directParity)
    for inverted in [false, true] {
        var expected = [UInt32](repeating: 0, count: 256)
        for pixel in input { expected[inverted ? 255 - Int(pixel) : Int(pixel)] += 1 }
        precondition(expected.map(UInt.init) == (inverted ? Array(planar.reversed()) : planar))
        for width in [32, 64] {
            for pipeline in pipelines {
                precondition(expected == histogram(input, inverted: inverted, width: width, pipeline: pipeline))
            }
        }
    }
}
func exposure(_ counts: [UInt], inverted: Bool) -> [Int] {
    let ordered = inverted ? Array(counts.reversed()) : counts
    guard let first = ordered.firstIndex(where: { $0 != 0 }) else { return [] }
    let last = ordered.lastIndex(where: { $0 != 0 })!
    let peak = ordered.max()!
    return [first, last, Int(ordered[128...].reduce(0, +)), ordered.firstIndex(of: peak)!]
}
let pgm = planarHistogram([32, 10, 35, 121, 65, 66])
precondition(exposure(pgm, inverted: false) == [10, 121, 0, 10])
precondition(exposure(pgm, inverted: true) == [134, 245, 6, 134])
precondition(exposure(planarHistogram([255, 255, 0]), inverted: false) == [0, 255, 2, 255])
precondition(exposure(planarHistogram([]), inverted: true).isEmpty)
print("\(device.name): \(inputs.count) inputs in both modes and two group sizes, direct and grouped (empty host-only)")
