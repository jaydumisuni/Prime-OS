# Prime Files desktop component

The pinned source in `lock.json` is the Prime Files implementation adopted
by Prime OS (Prime Drop is included). The desktop image component registers
Prime Files as the distribution's default directory handler when included.

To qualify a Desktop generation, separately build the pinned source on the
locked Fedora 44 amd64 substrate and verify its native runtime dependencies.
Place the resulting executable at `prime-files`, and supply the build
provenance fields in `native-receipt.json`:

```json
{
  "schema": "prime.component-native.v1",
  "source_revision": "a0a29496ef0b124d64bfca0d8d787cc7f2ee898b",
  "substrate": "fedora:44",
  "architecture": "amd64",
  "sha256": "<sha256 of the native executable>"
}
```

Pass `--build-arg PRIME_FILES_DESKTOP=1` and
`--build-arg PRIME_FILES_NATIVE_SHA256=<same sha256>` to both the sealed
rootfs and final image builds. The ordinary P1 proof remains opt-out. The
package provenance receipt is an input to the generation pipeline, not
independent proof of runtime compatibility. The installer rejects an
incorrect source/target declaration, digest mismatch, missing payload or
non-x86-64 ELF; the image additionally checks shared-library resolution.
Never substitute an Ubuntu ELF or claim runtime qualification from the
manifest alone. Prime Shell admission/launch remains with Prime Exec.

Test only the lightweight package/default association fixture with
`python3 tests/test_prime_files_component.py`. It intentionally substitutes
a system ELF in a temporary tree, does not run the application, and does not
claim image or device support.

## Release and runtime evidence

The pinned shared native-glass revision is the common source baseline intended
for Linux and Windows, including the approved 30% fresh default. The previous
public [Linux Preview](https://github.com/jaydumisuni/Prime-Files/releases/tag/prime-files-linux-preview-20261224-owner)
was built from `cecfb657a96ab53ac0818f2a3c4c323b12fc264c`; its earlier
Ubuntu 24.04 runtime evidence does not qualify the new revision, Fedora 44 ABI
or Prime Shell. New public release packaging is separate from this source pin.
 Preserve independent Prime image proof: source lock and native
payload hashes agree, the generation contains the corresponding default entry,
Prime Shell exposes the admitted application, the window reaches first frame,
and opening a real folder through the default association selects that folder.
Record the generation identity and resulting observations. Failure at any step
does not promote PF-9 or broaden the P1 boot requirements.
