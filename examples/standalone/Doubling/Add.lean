module

public import Doubling.Base

namespace Doubling

public theorem twice_add (m n : Nat) : twice (m + n) = twice m + twice n :=
  Nat.mul_add 2 m n

end Doubling
