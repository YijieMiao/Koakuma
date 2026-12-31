module

import Doubling.Add

open Doubling

example (a b c : Nat) : twice (a + b + c) = twice a + twice b + twice c := by
  rw [twice_add, twice_add]
