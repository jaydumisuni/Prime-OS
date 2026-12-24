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
  "source_revision": "212f272cddccda0657285ca41ede1964bc8315f7",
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
