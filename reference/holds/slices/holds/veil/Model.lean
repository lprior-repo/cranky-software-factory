module

public import Veil

veil module Holds

immutable individual total : Nat
individual available : Nat
individual pending : Nat
individual posted : Nat

#gen_state

after_init {
  available := total
  pending := 0
  posted := 0
}

action reserve {
  let n ← pick Nat
  let before := posted
  if 0 < n ∧ n ≤ available then
    available := available - n
    pending := pending + n
  assert before ≤ posted
}

action post {
  let n ← pick Nat
  let before := posted
  if 0 < n ∧ n ≤ pending then
    pending := pending - n
    posted := posted + n
  assert before ≤ posted
}

action void {
  let n ← pick Nat
  let before := posted
  if 0 < n ∧ n ≤ pending then
    pending := pending - n
    available := available + n
  assert before ≤ posted
}

safety [conservation] available + pending + posted = total

set_option veil.smt.trust false

#gen_spec

#check_invariants

end Holds
