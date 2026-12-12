# Prime P2 transaction journal persisted-readback — exact-head review packet

- Repository: jaydumisuni/Prime-OS
- Worktree: /home/kratos/projects/Prime-OS/.workspace/worktrees/p2-component-contract-prep-20260923
- Branch: supervisor/shift-d-p2-blob-type-20261119
- Frozen candidate head: 066c41bf508082a08fc3a9167d211da6147a40f3
- Project authority: docs/PRIME_OS_ROADMAP.md, P2 component/package foundation; docs/AI_HANDOFF.md.
- Downstream dependency: Prime P2 is an internal prerequisite of Origins Phase 8B. This packet grants no Origins consumption or release authority.

## Review scope

The candidate adds persisted-state readback after both new journal creation and atomic state replacement. Review whether ComponentTransactionJournal::readback correctly compares the decoded persisted journal to the expected in-memory journal, preserves bounded reads and history validation, and returns failure rather than exposing a success state when durable readback differs. Inspect the immediately preceding recovery-reason bound in component_package.rs as a related transaction failure boundary.

Changed source in the current commit:
- crates/primed/src/component_journal.rs: creation and transition paths now return Self::readback; the helper re-reads and rejects a persisted value unequal to the expected journal.

## Exact-head review-input manifest

Generated with tools/p2_component_review_inputs.py --expected-head 066c41bf508082a08fc3a9167d211da6147a40f3. The tool explicitly labels its authority REVIEW_INPUT_ONLY and independent_qualification=NOT_PROVEN.

- Cargo.lock SHA-256: c58aa66da9b0b682af513a2e960560e2061647c9c41fe1f6286d903ccb21f6d1
- crates/prime-contracts/src/component.rs SHA-256: 94cc82b6081f56ec81532d1fcaf6d60d23cf57fc577762a67aa40905f619ab0f
- crates/primed/src/component_package.rs SHA-256: 290e37505d8ca5c3137d658d4e09243c683a290ff97a92e3d03b486748932903

## Focused qualification on the frozen source head

- git diff --check: PASS.
- cargo fmt --all -- --check: PASS.
- cargo test -p primed component_journal --lib: PASS, 5 passed, 0 failed, 106 filtered.

These checks cover the journal unit lane only. They do not prove full P2 profile qualification, Builder import/plan integration, disposable install/update/remove/rollback, durable end-to-end lifecycle/readback, independent whole-head review, package acceptance, or release authority.

## Reviewer challenge requested

Please challenge exact head 066c41bf508082a08fc3a9167d211da6147a40f3 for:
1. read-after-create and read-after-atomic-replace semantics under I/O and corruption failures;
2. equality semantics across serialized/deserialized journal state, including history ordering and validation;
3. bounded read behavior and symlink/overwrite protections;
4. whether journal readback is sufficient evidence for the caller's transaction-state claims;
5. any missing adversarial tests that can be added without implying a complete install/update/remove/rollback lifecycle.

Record source locations and reproducible evidence for each finding. Do not infer independent acceptance from this packet or its local tests.

## Remaining mandatory gates

- Canonical Builder import/plan route and a successful project-owned disposable Builder invocation.
- Disposable end-to-end install, update, remove and rollback with durable readback and interruption/failure recovery.
- Full P2 profile qualification on a frozen current head.
- Genuine independent exact-head whole-change review.
- Origins Phase 8B remains fail-closed until Prime P2 is accepted and Origins' own release authority is reconciled.

## Disposition

REVIEW_PREP for exact head 066c41bf508082a08fc3a9167d211da6147a40f3. The packet is review input only; P2 remains NOT_READY, and no package, Origins, promotion, merge, release or activation authority is granted.
