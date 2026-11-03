"""Check idealized writer transitions with Z3, not compiled Vero or Rust code."""

import shutil
import subprocess

# Arbitrary finite byte sequences and mathematical integers. The symbolic maximum
# bounds representable lengths; progress arithmetic must stay within that maximum.
MODEL = """
(set-option :timeout 5000)
(define-sort Bytes () (Seq (_ BitVec 8)))
(declare-const input Bytes)
(declare-const output Bytes)
(declare-const pending Bytes)
(declare-const cursor Int)
(declare-const forwarded Int)
(declare-const count Int)
(declare-const capacity Int)
(declare-const maximum Int)
(assert (and (> maximum 0) (<= (seq.len input) maximum)
             (> capacity 0) (<= capacity maximum)))
(define-fun prefix ((s Bytes) (n Int)) Bytes (seq.extract s 0 n))
(define-fun suffix ((s Bytes) (n Int)) Bytes
  (seq.extract s n (- (seq.len s) n)))
(define-fun valid ((out Bytes) (buf Bytes) (c Int) (d Int)) Bool
  (and (<= 0 d) (<= d c) (<= c (seq.len input))
       (= (seq.len out) d)
       (= (seq.++ out buf) (prefix input c))
       (<= (seq.len buf) capacity)))
(define-fun after-drain () Bytes
  (seq.++ output (prefix pending count)))
(define-fun drain-context () Bool
  (and (valid output pending cursor forwarded)
       (<= 0 count) (<= count (seq.len pending))))
(define-fun attempt-context () Bool
  (and (<= 0 cursor) (< cursor (seq.len input))
       (<= 0 count) (<= count (- (seq.len input) cursor))))
"""

# Each obligation asks whether its assumptions admit a counterexample. Premises
# are separately checked for satisfiability, including for the deliberate mutants.
EXTEND_PREFIX = """(and (<= 0 (+ cursor count)) (<= (+ cursor count) maximum)
  (= (seq.++ (prefix input cursor) (seq.extract input cursor count))
     (prefix input (+ cursor count))))"""
SPLIT_PENDING = "(= (seq.++ (prefix pending count) (suffix pending count)) pending)"

PROPERTIES = [
    (
        "initial empty writer",
        "true",
        "(valid (as seq.empty Bytes) (as seq.empty Bytes) 0 0)",
    ),
    (
        "write_all accumulates success/error prefixes without overflow",
        "attempt-context",
        EXTEND_PREFIX,
    ),
    (
        "continuing write_all strictly decreases remaining bytes",
        "(and attempt-context (> count 0))",
        """(and (<= 0 (- (seq.len input) (+ cursor count)))
             (< (- (seq.len input) (+ cursor count))
                (- (seq.len input) cursor)))""",
    ),
    (
        "caller retry selects exactly the remaining suffix",
        "(and (<= 0 cursor) (<= cursor (seq.len input)))",
        "(= (seq.++ (prefix input cursor) (suffix input cursor)) input)",
    ),
    (
        "buffer acceptance extends the caller prefix",
        """(and (valid output pending cursor forwarded)
             (< cursor (seq.len input)) (< (seq.len pending) capacity)
             (= count (ite (< (- (seq.len input) cursor)
                              (- capacity (seq.len pending)))
                           (- (seq.len input) cursor)
                           (- capacity (seq.len pending)))))""",
        """(and (> count 0) (<= (+ cursor count) maximum)
             (valid output (seq.++ pending (seq.extract input cursor count))
                    (+ cursor count) forwarded))""",
    ),
    (
        "splitting arbitrary pending bytes preserves their sequence",
        "(and (<= 0 count) (<= count (seq.len pending)))",
        SPLIT_PENDING,
    ),
    (
        "drain transfers only its prefix and retains its suffix",
        "drain-context",
        """(valid after-drain (suffix pending count)
                  cursor (+ forwarded count))""",
    ),
    (
        "fully accepted and drained means exact downstream byte sequence",
        """(and (valid output pending cursor forwarded)
             (= cursor (seq.len input)) (= (seq.len pending) 0))""",
        "(= output input)",
    ),
]

# These false claims must have counterexamples; accepting them would invalidate
# the intended protocol. They also check that byte content, not only length, matters.
MUTANTS = [
    (
        "replay from byte zero instead of the current cursor",
        "(and attempt-context (> cursor 0) (> count 0))",
        """(= (seq.++ (prefix input cursor) (prefix input count))
                (prefix input (+ cursor count)))""",
    ),
    (
        "report only the final error prefix, forgetting earlier success",
        "(and attempt-context (> cursor 0) (> count 0))",
        "(= (seq.len (prefix input (+ cursor count))) count)",
    ),
    (
        "continue on zero-count success",
        "(and attempt-context (= count 0))",
        "(< (- (seq.len input) (+ cursor count)) (- (seq.len input) cursor))",
    ),
    (
        "count an old-buffer drain as acceptance of new caller input",
        """(and drain-context (= (seq.len pending) capacity) (> count 0)
             (<= (+ cursor count) (seq.len input)))""",
        """(valid after-drain (suffix pending count)
                  (+ cursor count) (+ forwarded count))""",
    ),
    (
        "a complete caller cursor alone means bytes have drained",
        "(and (valid output pending cursor forwarded) (= cursor (seq.len input)))",
        "(= output input)",
    ),
]


def main():
    z3 = shutil.which("z3")
    if z3 is None:
        raise SystemExit("z3 is required; no solver was run")
    queries = []
    expected = []
    # Explicit cuts keep sequence composition local. Their implications are
    # independently checked above; an unknown/failed prerequisite fails the run.
    cuts = {
        "buffer acceptance extends the caller prefix": f"(=> attempt-context {EXTEND_PREFIX})",
        "drain transfers only its prefix and retains its suffix": (
            f"(=> (and (<= 0 count) (<= count (seq.len pending))) {SPLIT_PENDING})"
        ),
    }
    for cases, result in ((PROPERTIES, "unsat"), (MUTANTS, "sat")):
        for name, assumptions, claim in cases:
            lemma = f"(assert {cuts[name]})" if name in cuts else ""
            queries.append(
                f"(reset) {MODEL}\n(assert {assumptions}) (check-sat)\n"
                f"{lemma}\n(assert (not {claim})) (check-sat)"
            )
            expected.extend(((name + " premises", "sat"), (name, result)))
    completed = subprocess.run(
        [z3, "-in", "-smt2"],
        input="\n".join(queries),
        capture_output=True,
        text=True,
        timeout=75,
        check=True,
    )
    actual = completed.stdout.splitlines()
    if completed.stderr or len(actual) != len(expected):
        raise SystemExit(
            f"unexpected solver output:\n{completed.stdout}{completed.stderr}"
        )
    for (name, wanted), found in zip(expected, actual, strict=True):
        if found != wanted:
            raise SystemExit(f"{name}: expected {wanted}, got {found}")
    print(
        f"{len(PROPERTIES)} symbolic obligations checked; "
        f"{len(MUTANTS)} false variants admit counterexamples"
    )
    print("All premises satisfiable; no native-code, I/O-liveness or compiler proof.")


if __name__ == "__main__":
    main()
