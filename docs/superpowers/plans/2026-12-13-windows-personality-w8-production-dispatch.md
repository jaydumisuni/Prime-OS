# W8 production Shell dispatch integration plan

Date: 2026-12-13
Candidate baseline: `11ad1ced27fc125a8ac1ab0974adc2cceb87be0d`
Branch: `supervisor/shift-b-w8-serial-fifo-20261120`
Authority: `docs/superpowers/specs/2026-09-13-windows-personality-w8-design.md`

## Purpose and current boundary

The W8 host-side VM planner, immutable guest-definition validator, QEMU plan validator, and child-process guard exist in `crates/primed/src/windows_vm.rs`. `VmProcessGuard::spawn_admitted` revalidates the QEMU plan at the process boundary. The production `shell_api::launch_selected` currently rejects `MechanicalCompatibilityState::RequiresVm` before artifact dispatch, intentionally preventing a VM-required profile from falling through into the Wine `Personality` path. The guard was added at `11ad1ce`.

This plan closes the next internal engineering gap: connect the already-authorized `ExecutionBackend::Vm` selection to a Prime-owned VM session adapter without widening guest, device, storage, network, or release authority. It does not claim W8 completion or authorize a Windows guest run.

## Required dispatch invariant

The backend selector is `ApplicationProfile.execution_backend`, not a failed Wine launch and not compatibility state alone:

- `(Personality, Windows)` continues through the existing Wine provider path.
- `(Vm, Windows)` is the only eligible VM route and must pass `windows_vm::validate_vm_profile` before any process creation.
- `RequiresVm` combined with `Personality` remains fail-closed; it must never reach Wine.
- `Vm` combined with non-Windows runtime, revoked profile, unsupported artifact format/architecture, or invalid compatibility state fails closed.
- No automatic Wine-to-VM retry is introduced.

## Implementation sequence

1. **Freeze the profile-to-guest binding.** Inspect the existing `ApplicationProfile` contract and Prime state layout. Define one typed, immutable reference from the selected profile to a `VmGuestDefinition`; reject absent, ambiguous, mutable, stale, or schema-invalid references. Do not invent an unreviewed path convention or infer guest identity from the executable artifact. Guest definitions remain Prime-owned state and must bind guest ID, revision, base-image path, SHA-256, memory, and vCPU limits.
2. **Add a side-effect-free VM admission resolver.** Given `CoreState`, the selected profile, and application ID, resolve the exact guest definition and host QEMU executable identity; call `validate_vm_profile` and `validate_guest_definition`; resolve per-application/session runtime paths using `vm_session_paths`; create only a bounded overlay under the Prime-owned runtime directory. This stage must not spawn QEMU.
3. **Add the production VM session adapter.** Build `VmPlanRequest` exclusively from validated guest values, the admitted QEMU executable, a private overlay, private runtime directory, and explicit W7 USB-node allowlist. Empty USB allowlist is the default. No arbitrary host block devices, host network, host filesystem passthrough, or broad `/dev` access.
4. **Bind process ownership to the launch lifecycle.** Call `VmProcessGuard::spawn_admitted` only after all profile, guest, overlay, resource, and workload-policy checks pass. Keep the guard owned by the session supervisor until exit or bounded termination/reap. Every timeout, cancellation, protocol error, and early return must terminate/reap the child and remove only that session's overlay/socket/runtime artifacts.
5. **Preserve the fail-closed matrix.** Keep the current `RequiresVm + Personality` rejection. Add explicit positive and negative dispatch tests for backend/runtime/compatibility combinations and assert invalid guest/profile/overlay/QEMU inputs fail before child creation.
6. **Add deterministic host-only session tests.** Use a controlled non-production process fixture and temporary private directories. Prove spawn admission, child ownership, bounded wait, cancellation/reap, concurrent per-application path separation, and zero residual helper state. Do not launch a Windows guest or use production state.
7. **Qualify through Builder.** Run focused `windows_vm` and `shell_api` tests, then the declared W8 host matrix (fmt, Clippy, exact tests) through the registered Patrol→Builder route. Bind all results to one frozen exact candidate SHA and read back the remote head.

## Acceptance gates that remain separate

- Host software integration and its exact-head independent review are internal gates.
- G7 remains blocked on an authorized, digest-bound real Windows guest image.
- G8 remains blocked on genuine guest concurrency/isolation qualification after G7.
- G9 remains blocked on the project-defined real guest lifecycle/adversarial/zero-residual matrix after G7/G8.
- G10 remains blocked on materially independent exact-head acceptance and owner-controlled freeze.

No synthetic guest, CI result, QEMU process launch, or host-only test may satisfy G7-G10. No merge, promotion, deployment, activation, physical boot, or production change is part of this plan.

## Immediate next implementation task

Complete step 1 by recovering the current `ApplicationProfile` schema and the Prime-owned state-directory contract, then propose the smallest typed guest-reference addition consistent with the existing profile revision/digest model. If that contract is not already approved in project authority, stop before changing the schema and return the question to the W8 design owner; do not guess.
