#!/usr/bin/env python3
"""Install a separately built, pinned native component into the desktop generation."""
import argparse
import configparser
import hashlib
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess


def install(root, bundle, *, enabled, digest, link_check=False):
    if not enabled:
        return False
    lock = json.loads((bundle / "lock.json").read_text())
    receipt = json.loads((bundle / "native-receipt.json").read_text())
    binary = bundle / "prime-files"
    if binary.is_symlink() or not binary.is_file():
        raise ValueError("native component must be a regular file")
    if not os.access(binary, os.X_OK):
        raise ValueError("native component must be executable")
    with binary.open("rb") as stream:
        header = stream.read(64)
    if (header[:6] != b"\x7fELF\x02\x01" or len(header) < 64
            or struct.unpack_from("<H", header, 18)[0] != 62):
        raise ValueError("Prime Files must be a Linux x86-64 ELF")
    with binary.open("rb") as stream:
        actual = hashlib.file_digest(stream, "sha256").hexdigest()
    expected = {"schema": "prime.component-native.v1",
                "source_revision": lock["revision"], "substrate": lock["substrate"],
                "architecture": lock["architecture"], "sha256": actual}
    if receipt != expected or actual != digest:
        raise ValueError("component source, substrate, architecture, or digest mismatch")
    if link_check:
        result = subprocess.run(["ldd", str(binary)], capture_output=True, text=True, check=True)
        if "not found" in result.stdout + result.stderr:
            raise ValueError("Prime Files has unresolved native dependencies")
    for src, dst, mode in [
        (binary, "usr/libexec/prime/prime-files", 0o755),
        (bundle / "prime-files.desktop", "usr/share/applications/prime-files.desktop", 0o644),
        (bundle / "lock.json", "usr/lib/prime/components/prime-files-source.json", 0o444),
        (bundle / "native-receipt.json", "usr/lib/prime/components/prime-files-native.json", 0o444),
    ]:
        target = root / dst
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(src, target)
        target.chmod(mode)
    # The distribution's default is not a user's personal preference.
    # Retain unrelated MIME defaults when integrating with a fuller image.
    mime = root / "usr/share/applications/mimeapps.list"
    defaults = configparser.ConfigParser(interpolation=None)
    defaults.optionxform = str
    if mime.exists():
        defaults.read(mime, encoding="utf-8")
    component_defaults = configparser.ConfigParser(interpolation=None)
    component_defaults.read(bundle / "mimeapps.list", encoding="utf-8")
    section = "Default Applications"
    if not defaults.has_section(section):
        defaults.add_section(section)
    defaults.set(section, lock["default_mime"], component_defaults.get(section, lock["default_mime"]))
    with mime.open("w", encoding="utf-8") as target:
        defaults.write(target, space_around_delimiters=False)
    mime.chmod(0o644)
    return True


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--root", type=Path, default=Path("/"))
    parser.add_argument("--bundle", type=Path, required=True)
    parser.add_argument("--enabled", choices=["0", "1"], required=True)
    parser.add_argument("--sha256", default="")
    parser.add_argument("--check-linkage", action="store_true")
    args = parser.parse_args()
    install(args.root, args.bundle, enabled=args.enabled == "1",
            digest=args.sha256, link_check=args.check_linkage)
