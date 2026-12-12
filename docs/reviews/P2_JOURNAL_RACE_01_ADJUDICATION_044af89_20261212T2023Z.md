# Prime OS P2 — Journal hard-link race finding adjudication

- Prepared: 2026-12-12T20:23:00Z
- Project: jaydumisuni/Prime-OS
- Worktree: /home/kratos/projects/Prime-OS/.workspace/worktrees/p2-component-contract-prep-20260923
- Branch: supervisor/shift-d-p2-blob-type-20261119
- Frozen source head reviewed: 044af890c08914127584e5014590fb91bbe3850c
- Prior cross-shift finding: P2-JOURNAL-RACE-01 in P2_COMPONENT_JOURNAL_HARDLINK_RACE_CROSS_SHIFT_CHALLENGE_20261212T162731Z.md
- Disposition: REVIEW_PREP / candidate-addressed; independent exact-head confirmation and project qualification remain open.

## Adjudication

The finding identified that the single-link-count preflight in ComponentTransactionJournal::read was sampled only before the bounded read. The frozen candidate adds a second metadata check on the same open descriptor after the bounded read and before JSON decoding/validation. The descriptor identity prevents pathname replacement from redirecting this check.

The candidate also adds a deterministic test seam (read_with_post_read_hook) and a regression that creates a second hard-link name after the bytes have been read but before the post-read metadata check. The expected result is UnsafePath and the observed link count is two. Existing O_NOFOLLOW, O_NONBLOCK, byte bound, pre-read check, FIFO handling, and existing hard-link regression remain present.

Source locations: crates/primed/src/component_journal.rs:68-130 and 361-377.

## Exact-head evidence and limitation

- Candidate HEAD: 044af890c08914127584e5014590fb91bbe3850c.
- Published branch head was read back as the same SHA before packet preparation.
- Source inspection confirms the required post-read recheck and regression are present.
- Patrol check allows this registered Prime-OS worktree and resolves build ownership to Builder.
- Patrol work build resolves to /home/kratos/projects/builder.
- The canonical Builder plan entrypoint was attempted and failed before planning with ModuleNotFoundError: No module named thetechguy_builder.
- Therefore no Cargo test, build, or exact-head executable proof is claimed in this packet. The regression is present in source but remains unexecuted by this shift.

## Gate disposition

- P2-JOURNAL-RACE-01: candidate implementation addresses the reported interleaving; exact-head independent reviewer confirmation and executable proof remain pending.
- P2 whole-head independent review: OPEN.
- P2 full profile qualification: OPEN.
- P2 disposable offline install/update/remove/rollback lifecycle and durable inventory/audit readback: OPEN / NOT PROVEN.
- P2 package acceptance: OPEN.
- Origins Phase 8B remains fail-closed; this packet grants no downstream consumption or release authority.
- No merge, promotion, package installation, activation, release, or deployment occurred.

## Required next action

Repair the missing thetechguy_builder capability through the Builder project's own roadmap and authority; then rerun the focused primed journal regression through Patrol → Builder on this exact candidate head. Obtain a genuine independent cross-shift exact-head challenge after executable proof is available. Continue the separately authorized disposable offline lifecycle runner; do not infer lifecycle acceptance from journal unit coverage.
