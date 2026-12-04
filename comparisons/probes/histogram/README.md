# Count grayscale samples on CPU and GPU

The [Clean-Slate histogram contract](../../../docs/stdlib.md#byte-histogram)
defines the count and admits dependent merge passes. The earlier exposure
workload counted original samples or their negatives without a second raster.
The [Swift control](histogram.swift) checks
all 256 bins against a scalar loop:

- **Accelerate:** `vImageHistogramCalculation_Planar8` counts an 8-bit plane
  into 256 `vImagePixelCount` values. Its declaration and buffer contract are
  in `Accelerate.framework`'s `vImage/Histogram.h` in the macOS 27.2 SDK.
  Reversing the counts after accumulation is sufficient for this particular
  negative, which is a bijection. The control doesn't use a second transformed
  raster on this route. The SDK function itself has no callback.
- **Metal:** One kernel performs a relaxed atomic addition in the selected
  global bin per input byte. A second initializes per-workgroup bins, uses
  two uniform barriers around local accumulation, and merges nonzero totals.
  The last partial group still participates in both barriers. Both kernels
  fuse bin selection, and neither produces a second raster. The kernels use
  32-bit counters; the test host checks that the input length fits before
  submission, even for the all-one-bin case.

Run from the repository root:

```sh
swift comparisons/probes/histogram/histogram.swift
```

On Apple M3 Max (macOS 26.7.3, SDK 27.2, Swift 6.4.2), all bins matched for
five inputs in normal and inverted modes, with Metal group sizes 32 and 64.
Inputs include a singleton at bin 255, the six PGM samples, 65,537 identical
samples and a 70,003-sample distribution. Empty input was handled by the host
without dispatch. As a many-to-one check, merging the original bins by parity
matched counting each sample's parity directly. The host exposure checks also
cover the mode tie after inversion. A disposable Vero version with a serial
counter in place of `compute.histogram_u8` passed the exposure checks; the
shipped PGM CLI and both project tests also passed on macOS. None of these
checks qualify Vero's compute API, device admission, failure recovery, or GPU
performance.
