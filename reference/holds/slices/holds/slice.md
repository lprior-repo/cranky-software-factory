# Slice: credit holds

A customer has a prepaid balance. Checkout places a hold, then either captures it
or releases it. Money must never appear, vanish or be spent twice.

## Requirements

- R1. Funds are conserved: available + pending + posted never changes.
- R2. A reserve moves money from available to pending, only if enough is available.
- R3. A post moves money from pending to posted, only if enough is pending.
- R4. A void moves money from pending back to available, only if enough is pending.
- R5. A command for zero is refused.
- R6. A refused command changes nothing.
- R7. Posted money is final: posted never decreases.
- R8. A retried command takes effect once, across lost replies, crashes and restarts.

## Out of scope

Several currencies, several accounts, hold expiry.
