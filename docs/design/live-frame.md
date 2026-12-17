# Keep the previous frame on screen

A particle display gets a new simulation step every tick. The display
may still need the previous picture while it builds the next one. Don't
stop the simulation to wait for storage. Never show half a picture.

## First write the ordinary program

Use the [independent frame](storage.md#start-with-an-independent-result).
The driver owns the displayed picture. A tick can tell it that the old
picture is no longer needed, even if there's no replacement yet.

```text
import simulation.{ticks, next}
import projection.frame
import display.present
import std.list.List

fn main() {
    var input = ticks()
    var current: List[F32]? = None
    while let Some(step) = next(mut input)? {
        if step.retire { current = None }
        current = Some(frame(step.rows, 1.5)?)
        if let Some(pixels) = current {
            present(pixels)
        }
    }
}
```

`next` lends the simulation rows until the next advance. `frame` copies
only the scaled velocities into new storage. `present` reads the pixels
synchronously; it doesn't take ownership or leave a device command using
them. Assignment evaluates the replacement before dropping the old owner.
A failed allocation exits this command. A busy display isn't itself an
allocation error.

## Add a payload budget

Suppose the renderer has room for 98,304 floats. The usual picture takes
65,536; a smaller one takes 32,768. These are workload numbers, not
constructor defaults. One solution keeps ordinary owned frames: before
allocating, compare the incoming length with the budget minus the live
length. Skip if the picture would exceed the remainder. This is enough
when the driver is the only holder, the allocation fits exactly and the
application doesn't require storage to be ready in advance.

A second requirement changes the answer: **after setup, don't allocate
pixel buffers on the render path**. Reserve two slots. Keep the choice
out of the simulation and the display's drawing interface.

```text
// projection
import simulation.Particle
import motion.gain
import display.{FramePool, Frame, TooLarge}

pub fn prepare(rows: [Particle], factor: F32, pool: FramePool)
    -> Result[Frame?, TooLarge] from(pool) {
    pool.try_map(rows, |p| gain(p.vx, factor))
}
```

```text
// main
import simulation.{ticks, next}
import projection.prepare
import display.{FramePool, Frame, present}

fn main() {
    let pool = FramePool.allocate([32768, 65536])?
    var input = ticks()
    var current: Frame? = None
    while let Some(step) = next(mut input)? {
        if step.retire { current = None }
        if let Some(frame) = prepare(step.rows, 1.5, pool)? {
            current = Some(take frame)
        }
        if let Some(frame) = current {
            present(frame.pixels())
        }
    }
}
```

The outer `?` stops this client on a picture that **can never fit**.
A different client could lower resolution. The optional handles the
routine case: if no suitable slot is available **now**, skip the update
and keep the current owner, if any. Don't spin or queue stale work. The
next tick uses the newest rows. Putting `current = None` unconditionally
before `prepare` would reduce the peak by breaking the display contract.

The annotation on `current` supplies what `None` alone can't tell the
reader: which owner will be retained between ticks. The two `if let` expressions mean different things for a reason. The
first receives a fresh owner. The second reads an existing one. Rendering
never passes the pool to `present`.

Both versions use [the same calculation](compute.md#change-the-calculation-once).
If a five-pixel picture occupies the only five-pixel slot, an incoming
five-pixel step cannot use a free four-pixel slot. Keep presenting the
old frame, even if all five velocities changed. A device job adds a
second reason to wait: losing interest in a frame doesn't retire device
access. Don't publish an unfinished frame or recycle an in-flight slot.
Keeping a picture through a fatal error also requires the owner to
outlive the fallible update. The commands above exit on `?`; they
don't promise to keep a window alive on failure.

### Keep displaying after a rejected update

Move the fallible part into the projection module. The owner stays
in the driver. A new frame can keep the pool alive, never the step.

```text
pub fn update(rows: [Particle], factor: F32, pool: FramePool,
              mut current: Frame? from(pool)) -> Result[Unit, TooLarge] {
    if let Some(frame) = prepare(rows, factor, pool)? {
        current = Some(take frame)
    }
    Ok(())
}
```

Replace the driver's `prepare` branch with this one, importing `update`
instead. Keep retirement before it and presentation after it.

```text
if let Err(problem) = update(step.rows, 1.5, pool, mut current) {
    report(problem)
}
```

A busy pool skips silently. An oversized picture reports an error and
the loop still presents the old frame unless explicitly retired.
The command eventually exits unsuccessfully. The signature tells a
caller what storage can be retained, not whether an error leaves the
picture unchanged. That guarantee comes from assigning only after
successful preparation. The [same rule](retention.md) applies to a
receipt list. No display-specific lifetime mechanism is needed.

### What the library has to guarantee

- `allocate` checks the total byte calculation and reserves the requested
  slots or returns a setup error. The byte budget here covers pixel
  storage only. Slot metadata and synchronization also occupy space.
- `try_map` rejects an oversized request or tries suitable slots in
  increasing size order. Claim one exclusively before calling the transform.
  Never wait for a consumer to finish or hold a pool lock during the
  transform. This isn't a lock-free or real-time guarantee. A refusal
  calls the transform zero times and publishes nothing.
- Fill every requested element before returning a `Frame`. Expose only
  that prefix, never residual pixels in a larger slot. The pool owns the
  backing allocation. The frame is the unique right to keep this slot;
  moving it transfers that right. Releasing it returns the slot exactly
  once. No whole-arena reset is needed between frames.
- `pixels(self: Frame) -> view [F32] from(self)` borrows **the frame**,
  not just the pool. `from(pool)` on `prepare` keeps the pool alive but
  can't prevent the slot from being reused once its frame is gone. A
  view tied only to the pool would therefore be unsound.

Try saving `current`'s pixels, clearing `current` and using those pixels
again. Reject the clear: the subsequent read still depends on the frame.
An asynchronous display must take the frame itself, or finish before the
loan ends. Cross-worker transfer requires `Send` and synchronized return
of the slot. For a device, [retire actual accesses](compute.md#who-can-recycle-the-buffer)
before returning storage; dropping an observation token isn't enough.

## The five ticks that decide the policy

| Tick | Floats requested | Previous owner at admission | Both bounded versions |
| --- | ---: | --- | --- |
| A | 65,536 | None | Publish A |
| B | 32,768 | A | Publish B, then release A |
| C | 65,536 | B | Publish C, then release B |
| D | 65,536 | C | Skip D; keep showing C |
| E | 65,536 | C retired before admission | Publish E from fresh input |

The [reference runs](../comparisons.md#does-reusing-slots-make-the-display-faster)
found no clear latency advantage for the pool over the equally bounded
owned path. They also found a reason **not** to substitute the pool
silently. With slots of four and eight floats, a live five-float frame
occupies the larger slot. Another five would fit a twelve-float budget,
but the largest free slot holds four. The two policies can therefore
skip different pictures.

**Keep owned output as the default.** Add admission accounting when a
payload cap is the only constraint. Choose a pool explicitly when reuse
or independent handoff is required. No allocator parameter, scheduler or
new language construct belongs in the ordinary transform.
