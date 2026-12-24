# Prime Files Architecture — Desktop + Mobile

Status: **ADOPTED — implementation and qualification active**

Date: 2026-12-20

## Decision

Prime Files is the native file-management family for Prime OS Desktop and Prime OS Mobile.

The decision is **ADAPT**, not a blind port and not a rewrite. Preserve every useful donor capability through direct reuse, a Prime-owned backend, an existing stronger Prime subsystem, or a truthful platform-unavailable state.

## Donor and provenance

Evaluated donor:

- repository: `CakeDev4k/prime-files`
- frozen donor commit: `281227cec5b68373506edcfebc0331b9da920847`
- version observed: 0.3.14
- language: Rust
- license: MIT
- UI: GPUI
- lineage: RustyFiles / Nohrs-derived

An older `jaydumisuni/Prime-Files` fork already exists with RustyFiles ancestry. Its `main` history is unrelated to the evaluated CakeDev donor history. That existing history must not be force-replaced merely to adopt the newer donor; the Prime adaptation is developed on a separate donor-rooted branch until repository/default-branch migration is deliberately closed.

## Recovered donor structure

The evaluated donor is already modular rather than one Windows monolith:

- `prime-files-core`
- `prime-files-models`
- `prime-files-services`
- `prime-files-store`
- `prime-files-cli`
- `prime-files-ui`
- `prime-files-pages`
- `prime-files-launcher`
- `prime-files-indexer`
- `prime-files`

The reusable lower layers are the shared engine candidate. Platform UI, shell hooks and accelerated index providers remain adapters.

## Prime ownership boundary

Prime Files owns the user-facing file-management family:

- file/folder browsing and mutation UX;
- tabs, split panes, view modes and per-folder presentation state;
- previews and archive/document/model inspection;
- trash and recoverable operation/history UX;
- open/save/folder picker surfaces;
- local and provider-backed file navigation;
- file-oriented search presentation.

Prime Files consumes these existing authorities:

- **Prime Storage Intelligence:** mechanical storage/index/accounting/change truth;
- **Prime Search:** system-wide search authority;
- **Prime Terminal:** command language and PTY/backend execution;
- **Prime Exec:** artifact identification and qualified application/provider routing;
- **PHI / X-Ray:** hardware, resource, battery, thermal and pressure truth;
- **Prime Core:** typed system capability/action contracts;
- **Prime generation/update lifecycle:** signed system delivery and rollback;
- **Oracle/remote transports:** only through explicitly authorized Providers.

Prime Files must not recreate weaker copies of those systems merely because the donor includes Windows-specific equivalents.

## Feature-retention map

Retain/adapt:

- tabs and dual panes;
- Details/List/Tree/Icons views and zoom;
- folder-specific view preferences;
- previews for images, GIF, media, PDF, text, Markdown, folders, archives and 3D formats;
- drag/drop;
- whole-device and subtree search;
- quick filtering;
- storage presentation;
- terminal panel UX, backed by Prime Terminal;
- localization;
- compact/adaptive presentation;
- file dialogs;
- Git/S3/provider pages where qualified;
- trash/history and reversible operations;
- persistent metadata/preferences.

Replace platform implementation, not product capability:

- Windows Shell thumbnails -> Prime/Linux thumbnail/preview Provider;
- Explorer context menu/default Explorer hooks -> Prime Shell/XDG/MIME/portal contracts;
- NTFS MFT service -> optional Windows accelerator; Prime/Linux consumes Storage Intelligence + bounded filesystem/change providers;
- ConPTY -> Prime Terminal PTY backend;
- donor updater -> Prime signed component/generation lifecycle;
- Windows profile paths -> Prime/XDG paths;
- Listary-specific integration -> optional provider, never system authority.

## Desktop architecture

Prime Desktop may retain GPUI after Linux runtime qualification.

Desktop requirements:

1. native Prime/Linux file operations;
2. Prime Shell open/reveal/file-dialog integration;
3. Prime Search and Storage Intelligence adapters;
4. Prime Terminal integration rather than an independent terminal implementation;
5. Prime Exec open-with routing;
6. PHI-aware indexing and preview budgets;
7. local/removable/network/cloud/remote Provider model;
8. Btrfs-aware snapshot/version/recovery presentation without treating snapshots as trust authority.

## Mobile architecture

Prime Mobile reuses platform-neutral Rust contracts and engine components. It receives a touch-native UI, not a shrunken Desktop window.

Android-backed storage access must respect:

- scoped storage;
- Storage Access Framework / DocumentProvider;
- MediaStore and app-scoped storage where appropriate;
- explicit removable-storage grants;
- lifecycle/revocation/disconnect truth;
- battery/thermal/storage-pressure scheduling from PHI.

Desktop unrestricted paths, global hotkeys, Explorer hooks, MFT service and Desktop-only window behavior are forbidden assumptions on Mobile.

Prime Files Mobile is not a prerequisite for MOB-2 physical boot or MOB-3 essential-phone acceptance.

## Provider model

Prime Files should eventually navigate:

- local Prime filesystems;
- removable USB/SD storage;
- network shares;
- qualified cloud providers;
- authorized Oracle-connected hosts;
- virtual-device and repair/recovery providers;
- qualified foreign Apple/Windows filesystems through Prime's existing storage/provider contracts.

A provider must expose availability, permissions, write capability, failure state and disconnect behavior truthfully.

## Recovered engineering evidence

On KRATOS, before Prime-specific modification, the donor's default Rust members compiled and their retained tests passed.

A bounded Linux portability patch then reduced the complete workspace from concrete Windows-assumption compile failures to a passing `cargo check --locked --workspace`. The patch moves platform-neutral preview parsers out of the Windows-only dependency block, uses the existing standard filesystem search fallback on non-Windows, keeps the NTFS table accelerator Windows-only, and fixes a non-Windows error contract.

After adding the missing host development library `libxkbcommon-x11-dev`, `cargo build --locked -p prime-files` produced a native Linux x86-64 ELF. The exact tested binary reached GPUI startup, X11 compositor discovery, Vulkan on KRATOS Intel UHD 630, services, first render, a real 1280×780 `Prime Files` window and first frame. That is runtime-start proof, not final visual/file-operation acceptance.

After separating desktop trash from Mobile semantics, the full Linux workspace remained green and `prime-files-services` retained all 95 native tests plus its trash round-trip integration. With Android NDK r27c, `prime-files-models`, `prime-files-core` and `prime-files-services` all pass `cargo check --locked --target aarch64-linux-android`. Direct trash on Android/iOS is deliberately fail-closed until the scoped-storage provider implements deletion/recovery.

The first Linux run also exposed a Windows-only IPC state-path assumption (`LOCALAPPDATA`). The adaptation replaces that assumption with the existing XDG-aware Prime Files state path on non-Windows and requires owner-only endpoint permissions. At Prime-Files adaptation commit `537f4a4425a87a5030be9172b41ccc58a8a55ad4`, focused IPC tests pass and a live KRATOS instance returned success for authenticated `ping`, `open /tmp` and `current`; the endpoint directory/file were verified as `0700`/`0600`.

## SIM result

TTG-Simulation compared four candidate directions using inspected architecture evidence:

- selective reuse / Prime adapters: **86.0**, 8/8 hostile worlds;
- clean rewrite: **70.5**, 8/8;
- Desktop-only port: **48.0**, 6/8, ineligible;
- direct port: **21.5625**, 3/8, ineligible.

Selective reuse won all 13 sensitivity perturbations.

These scores and hostile-world labels are **candidate reasoning evidence**, not independent runtime certification.

## Qualification gates

- **PF-0 Donor/provenance freeze:** complete.
- **PF-1 Shared Rust engine Linux compile/tests:** complete.
- **PF-2 Complete Linux workspace compile:** complete.
- **PF-3 Linux runtime/window/first-frame:** mechanically proven; visual/file-operation and IPC handoff acceptance still required.
- **PF-4 Prime Search/Storage Intelligence/Terminal/Exec/Core/PHI adapters:** open.
- **PF-5 Desktop dialogs/reveal/thumbnail/drag-drop/provider acceptance:** open.
- **PF-6 Android shared lower-layer ARM64 compile:** complete at Prime-Files `537f4a44`; scoped-storage/provider adapter remains open.
- **PF-7 Mobile touch UI + provider/file-operation acceptance:** open.
- **PF-8 rollback/security/resource-pressure/provider-loss proof:** open.
- **PF-9 stable Desktop/Mobile release integration:** open.

No gate may be marked complete from SIM preference alone.

## Desktop generation integration — 2026-12-24

Prime Files, including its Prime Drop implementation, is pinned to
`jaydumisuni/Prime-Files@849b59cd42f43c03c262282a726c9cd3a00fb0de`
in the desktop component lock (shared native-glass source, fresh default 30%;
standalone Linux and Windows preview runtime checks passed; native Fedora 44 image qualification remains separate). The image component installer registers Prime
Files for `inode/directory` and installs its directory-aware desktop entry;
unrelated MIME defaults and per-user preferences remain intact.

The current P1 generation deliberately excludes the component by default. A
Desktop generation opts in with `PRIME_FILES_DESKTOP=1` and the native
artifact SHA-256 as `PRIME_FILES_NATIVE_SHA256`. The Fedora 44 amd64 native
artifact and source/build receipt must be staged as described in
`image/components/prime-files/README.md`. Both sealed-rootfs and final
image passes must use identical component options. The installer checks
source revision, declared target, executable identity and linked libraries
before registering any default. No Ubuntu-tested KRATOS binary is promoted
as a Fedora-qualified Prime image component.

This closes the source-level Desktop distribution association mechanism,
not PF-4, PF-5 or PF-9. Prime Shell's native application projection still
requires an actually admitted Prime Exec profile and generation/runtime
qualification. Open-with, dialogs, Search, Storage, Terminal, provider and
mobile adapters remain independently qualified. Prime Drop's standalone
Linux peer proof does not imply native iPhone AirDrop or Android Quick Share
interoperability in Prime OS.
