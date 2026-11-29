# Prime observation envelope v1 — PM0 candidate

Not frozen or admitted. Source: Prime Manager ROADMAP.md at 2b49936a82f8ad5ddbe30cb0e24f45b51957c312, sections 12, 24, 31 and 53; earlier review PM-OBSENV-001 adds security epoch, provenance and freshness. Prime Core owns source semantics; this candidate only defines common metadata and bounded shape checks.

The envelope carries Host/lineage/generation/boot/Core/security/source identity, optional provider identity/epoch and receipt time, source sequence/monotonic time as decimal u64 strings, observed time, independent revision domain, opaque revision, declared authorized scope, completeness, provenance, freshness and bounded limitations. Unknown remains explicit. Shape validity is not authenticity, timestamp validity, source freshness, disclosure authority, snapshot atomicity or mutation admission.

Open before freeze: canonical time encoding/validation; exact authenticated scope binding and disclosure filtering; revision domain/epoch generation; limits negotiation and pre-deserialization framing bounds; remote/non-provider receipt policy; source clock and provenance proof; version compatibility; safe stream integration; full negative and fuzz tests. Candidate is not connected to P1 server routes and grants no Host effect.

## Projection receive-side candidate

Roadmap sections 24–28 and recovered PM-PROJ-001–012 guide a typed projection receiver. Snapshot cursor + strictly consecutive decimal sequence binds Host, epochs, source/provider, revision domain, query and disclosure context. Foreign instance frames never advance the cursor. Gap, replay, incompatible domain/version, expiry, monotonic rollback or RESET make the instance terminal. RETRACT means removal from the authorized projection, not object death. This candidate handles sequencing metadata only; actual payloads, race-free producer snapshot/join, scoped disclosure lease enforcement, durable lifecycle replay, bounded framing before deserialization, pagination and stream fairness remain open. The caller must purge sensitive presentation on invalidation; receiver does not claim forensic erasure.
