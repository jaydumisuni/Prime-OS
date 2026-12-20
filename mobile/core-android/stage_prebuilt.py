#!/usr/bin/env python3
"""Stage an exact Android/Bionic Core ELF for AOSP product integration."""
from __future__ import annotations
import argparse
import hashlib
import shutil
import subprocess
from pathlib import Path

MACHINES = {"arm64": "AArch64", "x86_64": "Advanced Micro Devices X86-64"}
INTERPRETERS = {"arm64": "/system/bin/linker64", "x86_64": "/system/bin/linker64"}

def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--elf", required=True, type=Path)
    ap.add_argument("--arch", required=True, choices=sorted(MACHINES))
    ap.add_argument("--repo-root", type=Path, default=Path(__file__).resolve().parents[2])
    args = ap.parse_args()
    data = args.elf.read_bytes()
    if not data.startswith(b"\x7fELF"):
        raise SystemExit("NOT_ELF")
    hdr = subprocess.check_output(["readelf", "-h", str(args.elf)], text=True)
    ph = subprocess.check_output(["readelf", "-l", str(args.elf)], text=True)
    if MACHINES[args.arch] not in hdr:
        raise SystemExit("WRONG_MACHINE")
    if INTERPRETERS[args.arch] not in ph:
        raise SystemExit("NOT_ANDROID_BIONIC_LINKER")
    out = args.repo_root / "mobile/core-android/prebuilt" / args.arch
    out.mkdir(parents=True, exist_ok=True)
    dst = out / "prime-mobile-core-android"
    shutil.copy2(args.elf, dst)
    dst.chmod(0o755)
    sha = hashlib.sha256(data).hexdigest()
    (out / "prime-mobile-core-android.sha256").write_text(f"{sha}  prime-mobile-core-android\n")
    print(dst)
    print(sha)
    return 0

if __name__ == "__main__":
    raise SystemExit(main())
