# Prime OS P2 — Cross-shift journal hard-link race challenge

- Reviewer: Cookpit Supervisor Shift C
- Observed local time: 2026-12-12 18:27:31 CAT
- Repository: jaydumisuni/Prime-OS
- Worktree: /home/kratos/projects/Prime-OS/.workspace/worktrees/p2-component-contract-prep-20260923
- Branch: supervisor/shift-d-p2-blob-type-20261119
- Candidate source commit reviewed: 23cdfd08994a1503ea42eb60a96103191f5fa1cc
- Review packet head before this packet: 636b173233141e21f8af25a00efda9a085008a7e
- Scope: P2 component transaction journal hard-link custody only
- Review class: independent cross-shift challenge; not approval or package acceptance

## Finding P2-JOURNAL-RACE-01 — link-count preflight is not stable across the read

ComponentTransactionJournal::read opens the final path with O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK, obtains descriptor metadata, and rejects nlink() != 1 before reading. This correctly rejects an alias that already exists when the descriptor metadata is sampled.

The guard is nevertheless a single pre-read observation. A second hard-link name can be created after the metadata check and before or during the bounded read. The current test journal_rejects_hard_linked_evidence creates the alias before calling read, so it does not exercise that interleaving. The read can therefore accept bytes while the inode has become multi-linked during the operation.

This is a bounded TOCTOU challenge, not a claim that an attacker can bypass file permissions: the actual impact depends on the parent-directory and journal ownership/mode threat model. The implementation comment currently describes protection against another writer using an untracked path, so the concurrency assumption needs to be explicit.

### Required disposition

1. Either close the observation window with a descriptor-metadata recheck after the bounded read and before decoding/acceptance, with a deterministic regression that inserts a hard link between the initial check and the post-read check; or
2. Explicitly constrain and prove the parent-directory/journal ownership and write-permission model that makes concurrent link creation outside the threat model, and narrow the comment/contract accordingly.

Do not weaken the existing O_NOFOLLOW, nonblocking FIFO handling, byte bound, immutable transaction history, or hard-link regression.

## Evidence reviewed

- Exact source diff: git show 23cdfd08994a1503ea42eb60a96103191f5fa1cc
- Source lines: crates/primed/src/component_journal.rs:70-104
- Existing test: crates/primed/src/component_journal.rs:324-341
- Project P2 roadmap and AI handoff recovered from this worktree.
- Patrol preflight returned allow for the registered Prime-OS worktree.
- Builder route resolved Cargo work to the Builder project, but Builder's plan entry point failed with ModuleNotFoundError: thetechguy_builder; no Cargo test/build is claimed by this review.

## Gate disposition

- P2_JOURNAL_HARDLINK_CUSTODY: implementation remains present; cross-shift finding opened, not accepted.
- P2_WHOLE_HEAD_INDEPENDENT_REVIEW: OPEN.
- P2_LIFECYCLE_E2E: OPEN / NOT RUN.
- P2_PACKAGE_ACCEPTANCE: OPEN.
- Origins Phase 8B remains fail-closed; no downstream consumption authority is granted.
- No source behavior changed in this review packet; no merge, promotion, release, device, or production action occurred.

## Next autonomous action

A project implementation worker should adjudicate P2-JOURNAL-RACE-01 on the same P2 milestone branch. If valid, consume the finding into a bounded source/test correction and prove it through the project-owned Builder route once that route is repaired. Then refresh the exact-head packet and obtain a genuine independent review. Continue the separate disposable offline lifecycle qualification; do not infer P2 completion from this challenge.
