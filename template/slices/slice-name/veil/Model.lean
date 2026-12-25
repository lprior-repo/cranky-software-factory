module

public import Veil

/-! The same rules as `Spec.tla`, for unbounded values. Give each branch of
`Apply` its own action. Pick unbounded amounts inside the action, because Veil
enumerates action arguments and `Nat` is infinite. -/

veil module Slice

individual value : Nat

#gen_state

after_init {
  value := 0
}

action change {
  let n ← pick Nat
  if 0 < n then
    value := value
}

-- Fails on purpose. Replace it with the invariants from slice.md.
safety [spec_is_written] False

set_option veil.smt.trust false

#gen_spec

#check_invariants

end Slice
