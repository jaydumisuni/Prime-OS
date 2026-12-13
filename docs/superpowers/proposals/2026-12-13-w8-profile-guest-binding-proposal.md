# W8 typed profile-to-guest binding — proposal for design-owner decision

Date: 2026-12-13
Candidate reviewed: 53f7da82a4d8e30b52381ddd3ae8d73f75a0b533
Status: PROPOSAL ONLY — NOT AN APPROVED PROFILE CONTRACT

## Recovered source facts

- prime_contracts::ApplicationProfile is stored as an immutable revision under
  applications/<application_id>/revisions/<20-digit-revision>.json.
- The typed profile carries profile_revision and profile_digest.
  registry::verify_profile recomputes the digest over the serialized typed
  profile; store_profile_revision uses create-only revision storage.
- ApplicationProfile.execution_backend already includes ExecutionBackend::Vm.
- VmGuestDefinition is separately typed and includes schema, guest ID,
  revision, base-image path, base-image SHA-256, memory and vCPU limits.
  validate_guest_definition validates those fields and the base image.
- validate_vm_profile validates the VM backend, Windows runtime, PE format,
  x86/x86_64 architecture, compatibility state and revocation.
- vm_session_paths derives per-application/per-session runtime paths.
- shell_api::launch_selected currently rejects RequiresVm before the
  Personality/Wine route. This fail-closed behavior must remain until the
  complete VM admission and lifecycle route exists.

## Smallest typed-reference candidate

Add an optional typed reference to the profile, conceptually:

- guest_id: String
- guest_revision: u64
- definition_sha256: String

The reference must be part of the profile's revision and digest identity.
For ExecutionBackend::Vm, absence, ambiguity, stale revision, digest mismatch,
or schema-invalid guest definition must fail closed before overlay creation or
process creation. For non-VM backends, a VM guest reference must not silently
change backend selection. The reference must never be inferred from the
application executable, display name, compatibility state, or filesystem scan.

The referenced guest definition remains a separate Prime-owned immutable
revision. Its canonical storage path, canonical serialization/digest rules,
owner/mode policy, and migration behavior are intentionally NOT selected
here: current approved source establishes the profile revision layout but
does not establish a guest-definition registry/path contract.

## Compatibility and contract decisions required

1. Decide whether this is a compatible extension of the current profile schema
   or a new schema revision. Adding an optional serialized field can affect
   historical profile_digest verification; a default alone does not prove
   old digest compatibility. Any skip_serializing_if or migration rule must
   be explicitly specified and tested against frozen existing profile bytes.
2. Approve the guest-definition registry location and create-only revision
   semantics; do not guess a path under /var/lib.
3. Approve the exact canonical JSON/digest envelope for the definition and
   whether the digest binds the whole definition or only its base image.
4. Specify how profile revision selection pins the referenced guest revision
   and how missing/replaced guest records fail closed.
5. Confirm that the profile's existing workload-policy/resource authority
   bounds the guest memory/vCPU request; do not treat guest values as authority
   to exceed host policy.
6. Specify the explicit W7 USB-node allowlist binding. Empty remains the
   default; no implicit /dev discovery or passthrough.

## Required tests after approval

- Legacy profile fixtures retain their documented digest/verification behavior.
- VM profile with no reference, wrong guest ID/revision, wrong definition digest,
  mutable/replaced record, invalid image, and resource-policy overflow fails
  before overlay creation and before child creation.
- A valid pinned reference resolves one immutable definition and produces
  per-application/per-session paths without cross-session aliasing.
- Non-VM profiles cannot enter the VM route; RequiresVm + Personality remains
  fail-closed; no automatic Wine-to-VM retry exists.
- Every timeout, cancellation and early-return path owns and reaps the child and
  cleans only its own session artifacts.

## Decision boundary

This note does not change ApplicationProfile, schema constants, guest storage,
runtime state, launch behavior, W7 device policy, or release authority. The
2026-12-13 W8 production-dispatch plan explicitly requires stopping before
schema changes if the contract is not already approved. The design owner must
approve the items above before implementation proceeds.
