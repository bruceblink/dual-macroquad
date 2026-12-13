# V1 canonical rule-state digest

Status: implemented for M4-2A in dual-sim and exposed through dual-session.
This is a non-cryptographic divergence fingerprint, not authentication,
anti-cheat, proof of honest simulation or cross-platform equivalence.

## Algorithm and boundaries

FNV-1a-64 over the byte sequence below. Initial offset
0xcbf29ce484222325; for every byte in order, XOR it into the running u64
then multiply by 0x00000100000001b3 modulo 2^64. The byte sequence begins
with the literal ASCII bytes "DUAL-STATE-V1" followed by one zero byte.
The final u64 is encoded big-endian in FRAME_REPORT/FRAME_RESULT.

The digest covers all current stored Simulation fields, including hidden
rule state and observable events. It does not hash Rust memory, padding,
addresses, collection capacity, wall clock, client UI/AI, socket state,
or the separate session ID/generation. The caller must compare the complete
FrameKey (session ID, generation, frame), digest and terminal flag; equal
digest alone is insufficient. Compute immediately after a committed step,
before resetting or processing another frame. Initial/reset states are
also hashable for local diagnostics. The codec still rejects reports
with frame zero.

All integers use big-endian fixed width. Boolean: u8 0 or 1. Option:
u8 0 for none, u8 1 followed by value for some. Float: raw IEEE-754 binary32
bits as big-endian u32; signed zero and NaN payloads are not normalized.
This encoding detects differences; it does not make invalid states valid
or floating-point computations portable. A Vec2 is x then y (two f32).
Dynamic vectors use a u64 element count then elements in existing order;
fixed arrays of two use side-one then side-two order without count.
All enum tags are explicit, independent of Rust discriminants.

## Canonical sequence

After the domain prefix, serialize these sections in exact order.

1. Configuration: arena u8 (Open=0, CentralCover=1), rounds_to_win u8,
   two spawn Vec2. Then seed u64 and frame u64.
2. Two PlayerState values: side u8 (One=0, Two=1), position Vec2,
   velocity Vec2, aim_angle f32, phase u8 (Move=0, ShortbowAction=1,
   LongbowCharge=2, Damaged=3, Dead=4), shortbow_ammo u8,
   shortbow_recovery_frames u16, shortbow_cooldown_frames u16,
   shortbow_action_frames u16, longbow_charge_frames u16,
   longbow_recovery_frames u16, damage_remaining_frames u16,
   pressure_count u8, damage_end_feedback_frames u16.
3. ArrowState vector: count u64; for each arrow: owner side u8, kind u8
   (Shortbow=0, LongbowShaft=1, LongbowHead=2), position Vec2,
   previous_position Vec2, launch_position Vec2, velocity Vec2,
   speed f32, rotation_angle f32, removed bool. Include removed entries
   if present; never filter or sort the vector.
4. MatchScore: rounds_to_win u8, player_one_wins u8, player_two_wins u8.
   Optional last RoundResult: round_number u8, winner side u8,
   player_one_wins u8, player_two_wins u8, match_complete bool.
5. Two optional LethalHitSnapshot values: attacker side u8, target side u8,
   launch_position Vec2, impact_position Vec2, target_position Vec2.
6. Two previous_shortbow bools; two buffered_shortbow_frames u16.
   Two optional tactical sequences: pressure_frame u64, opening_recorded bool.
7. RoundCombatStats: active_frames u32, interception_count u32; two
   PlayerCombatStats, each shortbow_shots u32, shortbow_hits u32,
   longbow_shots u32, longbow_hits u32, charge_breaks u32.
8. SimEvent vector: count u64, each event tag u8 and payload below.

Event tags:

- 0 ShortbowFired: attacker side u8.
- 1 LongbowFired: attacker side u8.
- 2 LongbowChargeReady: attacker side u8.
- 3 ShortbowHit: attacker and target side u8.
- 4 LongbowHit: attacker and target side u8.
- 5 Tactical: optional attacker side u8, tactical kind u8
  (Pressure=0, Opening=1, Disrupt=2, Finish=3, Intercept=4), frame u64.
- 6 ArrowIntercepted: position Vec2.
- 7 CoverImpact: position Vec2, normal Vec2.

Explicit exhaustive destructuring of Simulation and nested internal structs
forces review when state fields are added; exhaustive enum matches require
review of new variants. RoundResult is the existing opaque five-field
protocol type, read through its public accessors. Changes to any covered
state layout, numeric representation, hashing algorithm or rule semantics
require review and an incompatible rules-version change before online use.

## Fixed reference vectors

The seed is 0x0102030405060708 in both cases. The initial vector uses default
configuration and frame zero. The populated synthetic fixture covers hidden
player/arrow/tactical fields, signed zero, terminal result, all arrow kinds,
optional lethal geometry, counters and all event types. It is a serialization
fixture, not a legal match replay.

- initial: 202 encoded bytes; digest 0x8b2d4507e95a4988.
- populated: 441 encoded bytes; digest 0x03e79fa3478ce083.

Independent Python reference: fixtures/online/state_digest_v1.py.
Rust fixtures: crates/dual-sim/src/state_digest.rs. Both are checked in CI.

~~~bash
python3 fixtures/online/state_digest_v1.py
cargo test --locked -p dual-sim state_digest
cargo test --locked -p dual-session --test online_pairing
~~~

The integration test compares digest and encoded frame reports for two
independent same-environment rule instances through three rounds and rematch.
A negative test demonstrates changed rule input produces unequal reports.
M4-2B now compares actual rule reports in the transport-independent
ConnectionSession coordinator and tests timeout/disconnect. M4-3 additionally
verifies equal and divergent rule-state reports over actual loopback TCP.
M4-5 verifies matching terminal and reset digests from two actual Macroquad
Release GUI processes over loopback TCP in Linux X11. Cross-architecture digest
equivalence and public-network behavior remain unverified.
