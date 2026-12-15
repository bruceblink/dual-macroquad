# quad-rand compatibility layer

Clean-room implementation of the small API required by Macroquad 0.4.16. No upstream quad-rand source is copied.

The generator is non-cryptographic and uses a SplitMix64-style counter mixer.
Concurrent draws reserve distinct counters; reseeding intentionally resets the
sequence. Integer ranges are half-open with rejection sampling across 64 bits.
Finite floating-point ranges are half-open; invalid or empty ranges return the
lower bound. This is not a guarantee of bit-for-bit upstream random sequences.
The compatibility layer and its notice remain subject to release review.
