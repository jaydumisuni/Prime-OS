# Prime OS P2 Component Journal Custody — Exact-Head Review Packet

- Prepared local: 2026-12-12 15:12 Africa/Lusaka
- Candidate project/worktree: Prime-OS / `/home/kratos/projects/Prime-OS/.workspace/worktrees/p2-component-contract-prep-20260923`
- Branch: `supervisor/shift-d-p2-blob-type-20261119`
- Source candidate HEAD: `23cdfd08994a1503ea42eb60a96103191f5fa1cc`
- Source tree before packet: `3abc3436820a3c3673cbec484dbcb6623d6a080d`
- Packet scope: `P2_JOURNAL_HARDLINK_CUSTODY` only; review preparation, not independent acceptance.

## Authority

Prime’s approved `docs/PRIME_OS_ROADMAP.md` P2 component/package foundation (immutable-base rule included) and current `docs/AI_HANDOFF.md` govern this candidate. This packet does not grant component install authority, package acceptance, Origins consumption, merge, release, or promotion.

## Candidate change under review

Commit `23cdfd08994a1503ea42eb60a96103191f5fa1cc` changes `crates/primed/src/component_journal.rs`: journal read now requires a regular file with link count exactly one. The regression exercises a journal and its alternate hard-link name, ensuring both reject shared-inode evidence. Review the exact commit diff and confirm error behavior remains fail-closed without mutating or deleting user evidence.

## Evidence already recorded (must be independently checked on exact source head)

- Focused offline Rust test: `cargo +1.97.1 test -p primed component_journal --lib --locked --offline` — 7 passed, 0 failed (dispatch receipt dated 2026-12-12 13:12 local).
- `cargo +1.97.1 fmt --check` — PASS in same receipt.
- `git diff --check` — PASS in same receipt.
- Branch remote readback at preparation: `23cdfd08994a1503ea42eb60a96103191f5fa1cc` (exact source head).

## Review questions

1. Does the link-count guard correctly reject hard-linked journal evidence while accepting the intended single-link regular file?
2. Are tests robust against alternate pathname mutation and do they avoid destructive cleanup of evidence?
3. Are descriptor/path race assumptions stated and appropriately bounded?
4. Is error mapping stable and non-leaking, and does failure leave transaction state truthful?
5. Is this narrowly scoped repair consistent with P2’s immutable-base and evidence/audit contract?

## Gate status

- `P2_JOURNAL_HARDLINK_CUSTODY`: implementation pushed; independent review pending.
- `P2_LIFECYCLE_E2E`: OPEN / NOT RUN (disposable offline install/update/remove/rollback and interruption/readback evidence still required).
- `P2_WHOLE_HEAD_INDEPENDENT_REVIEW`: OPEN.
- `P2_PACKAGE_ACCEPTANCE`: OPEN; Origins Phase 8B remains fail-closed.
- No production, device, or protected promotion action performed.

## Next autonomous action

Obtain a genuine independent exact-head challenge of source commit `23cdfd08994a1503ea42eb60a96103191f5fa1cc`; address any valid finding on this same milestone branch, then continue the authorized disposable offline lifecycle runner/fixture and full P2 profile qualification. Do not infer roadmap completion from this packet or focused unit proof.
