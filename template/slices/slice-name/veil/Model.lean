module

public import Veil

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

safety [spec_is_written] False

set_option veil.smt.trust false

#gen_spec

#check_invariants

end Slice
