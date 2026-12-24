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
  "source_revision": "849b59cd42f43c03c262282a726c9cd3a00fb0de",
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

The public [Prime Files 0.3.15 Shared Preview](https://github.com/jaydumisuni/Prime-Files/releases/tag/prime-files-0.3.15-current-native-archive-decoder-20261224)
uses this exact source on Linux and Windows. Standalone native tests confirmed
search/preview clearing, ZIP/TAR/RAR extraction and collision handling, terminal
working directory, and byte-verified copies. Sustained transfer speed/ETA
presentation and phone interoperability remain unqualified. Standalone tests do
not qualify Fedora 44 ABI, Prime Shell or a Prime OS image.
Preserve independent Prime image proof: source lock and native
payload hashes agree, the generation contains the corresponding default entry,
Prime Shell exposes the admitted application, the window reaches first frame,
and opening a real folder through the default association selects that folder.
Record the generation identity and resulting observations. Failure at any step
does not promote PF-9 or broaden the P1 boot requirements.
