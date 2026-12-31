module

public import Doubling.Base

-- This theorem shares a dependency with twice_add but is outside its import closure.
public theorem Doubling.twice_zero : Doubling.twice 0 = 0 := rfl
