import Std

structure Msg where
  kind : UInt64
  value : UInt64

structure Tally where
  count : UInt64 := 0
  total : UInt64 := 0
  kinds : UInt64 := 0
  calls : UInt64 := 0

class Selector (S : Type) where
  accepts : S → Msg → Bool

structure Threshold where
  minimum : UInt64

instance : Selector Threshold where
  accepts config msg := msg.kind == 1 && msg.value >= config.minimum

def account (tally : Tally) : Tally :=
  { tally with calls := tally.calls + 1 }

def addFields (tally : Tally) (msg : Msg) : Tally :=
  { tally with count := tally.count + 1,
               total := tally.total + msg.value,
               kinds := tally.kinds + msg.kind }

def select [Selector S] (config : S) (msg : Msg) : Option Msg :=
  if Selector.accepts config msg then some msg else none

def process [Selector S] (config : S) (messages : Array Msg) : Tally := Id.run do
  let mut tally : Tally := {}
  for candidate in messages do
    match select config candidate with
    | none => pure ()
    | some msg =>
      tally := account (account tally)
      tally := addFields tally msg
  return tally

def display (tally : Tally) : String :=
  s!"{tally.count}/{tally.total}/{tally.total + tally.kinds}/{tally.calls}"

-- This carrier returns the supplied value, but does not make it affine.
def offer (accept : Bool) (item : α) : Except α α :=
  if accept then .ok item else .error item

def retry (result : Except α α) : Except α α :=
  match result with
  | .error item => offer true item
  | .ok item => .ok item

def main : IO Unit := do
  let messages : Array Msg := #[⟨0, 3⟩, ⟨1, 10⟩, ⟨1, 20⟩]
  IO.println (display (process (Threshold.mk 10) messages))
  IO.println (display (process (Threshold.mk 20) messages))

  let original ← IO.mkRef (7 : UInt64)
  let refused := offer false original
  match refused with
  | .error _ => pure ()
  | .ok _ => throw (IO.userError "first offer unexpectedly accepted")
  match retry refused with
  | .ok returned => returned.modify (· + 100)
  | .error _ => throw (IO.userError "retry refused")
  IO.println (← original.get)

  -- Both aliases remain usable: Lean does not reject repeated owner use.
  let alias := original
  alias.modify (· + 1)
  IO.println s!"reuse {← original.get}"

  let before : Array UInt64 := #[3, 10, 20]
  let after := before.set! 1 99
  IO.println s!"snapshot {before[1]!} {after[1]!}"
