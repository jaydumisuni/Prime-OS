#!/usr/bin/env python3
"""Build a complete Prime Mobile Android 15 emulator image from pinned inputs.

LAB ONLY:
- starts from an Android 15 AOSP x86_64 emulator combined system image;
- injects the exact Prime HOME APK and Android/Bionic x86_64 Core;
- extends system_ext split SELinux policy;
- rebuilds the dynamic super partition;
- signs a lab top-level vbmeta with the base image's trusted test key while disabling verification + hashtree.

The output is NEVER a Samsung/ARM64 flash image.
"""
from __future__ import annotations

import argparse
import base64
import hashlib
import json
import os
import shutil
import subprocess
from pathlib import Path

EXPECTED_NAMES = ["system", "system_dlkm", "system_ext", "product", "vendor"]
GROUP = "emulator_dynamic_partitions"
GROUP_MAX = 1610612736
METADATA_SIZE = 65536
METADATA_SLOTS = 2
ALIGNMENT = 1048576


def run(*argv: str, capture: bool = False) -> str:
    cp = subprocess.run(argv, check=True, text=True, capture_output=capture)
    return cp.stdout if capture else ""


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def debugfs(image: Path, command: str, *, writable: bool = False) -> str:
    argv = ["debugfs"]
    if writable:
        argv.append("-w")
    argv += ["-R", command, str(image)]
    cp = subprocess.run(argv, check=True, text=True, capture_output=True)
    return cp.stdout


def replace_ext4_file(image: Path, host: Path, dest: str, mode: str, seclabel: str) -> None:
    # rm failure is fine when the destination is new.
    subprocess.run(["debugfs", "-w", "-R", f"rm {dest}", str(image)],
                   text=True, capture_output=True)
    debugfs(image, f"write {host} {dest}", writable=True)
    debugfs(image, f"set_inode_field {dest} mode {mode}", writable=True)
    debugfs(image, f"ea_set {dest} security.selinux {seclabel}", writable=True)


def set_label(image: Path, dest: str, label: str) -> None:
    debugfs(image, f"ea_set {dest} security.selinux {label}", writable=True)


def validate_android_payload(core: Path, apk: Path) -> None:
    hdr = run("readelf", "-h", str(core), capture=True)
    ph = run("readelf", "-l", str(core), capture=True)
    if "Advanced Micro Devices X86-64" not in hdr:
        raise SystemExit("CORE_NOT_X86_64_ANDROID")
    if "/system/bin/linker64" not in ph:
        raise SystemExit("CORE_NOT_BIONIC_LINKER64")
    if not apk.read_bytes().startswith(b"PK"):
        raise SystemExit("APK_NOT_ZIP")



def apk_signing_cert_hex(apksigner: Path, apk: Path) -> str:
    out = run(str(apksigner), "verify", "--print-certs-pem", str(apk), capture=True)
    begin = "-----BEGIN CERTIFICATE-----"
    end = "-----END CERTIFICATE-----"
    if begin not in out or end not in out:
        raise SystemExit("APK_SIGNING_CERT_NOT_FOUND")
    pem = out.split(begin, 1)[1].split(end, 1)[0]
    der = base64.b64decode("".join(pem.split()))
    if not der:
        raise SystemExit("APK_SIGNING_CERT_EMPTY")
    return der.hex()


def write_lab_mac_permissions(path: Path, cert_hex: str) -> None:
    path.write_text(
        '<?xml version="1.0" encoding="utf-8"?>\n'
        '<policy>\n'
        f'  <signer signature="{cert_hex}">\n'
        '    <package name="com.thetechguy.prime.mobile">\n'
        '      <seinfo value="prime_mobile" />\n'
        '    </package>\n'
        '  </signer>\n'
        '</policy>\n'
    )

def parse_gpt(base: Path) -> dict[str, dict[str, int]]:
    raw = run("sfdisk", "--json", str(base), capture=True)
    data = json.loads(raw)
    out: dict[str, dict[str, int]] = {}
    for entry in data["partitiontable"]["partitions"]:
        name = entry.get("name")
        if name:
            out[name] = {"start": int(entry["start"]), "size": int(entry["size"])}
    if set(out) != {"vbmeta", "super"}:
        raise SystemExit(f"UNEXPECTED_GPT:{sorted(out)}")
    return out


def dd_extract(src: Path, dst: Path, start: int, count: int) -> None:
    run("dd", f"if={src}", f"of={dst}", "bs=512", f"skip={start}",
        f"count={count}", "status=none")


def dd_inject(src: Path, dst: Path, start: int) -> None:
    # Large buffered writes avoid millions of 512-byte syscalls on external
    # lab media while preserving the exact byte offset from the GPT sector.
    offset = start * 512
    with dst.open("r+b", buffering=0) as out:
        out.seek(offset)
        with src.open("rb", buffering=16 * 1024 * 1024) as inp:
            shutil.copyfileobj(inp, out, length=16 * 1024 * 1024)
        out.flush()
        os.fsync(out.fileno())


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--base-image", required=True, type=Path)
    ap.add_argument("--apk", required=True, type=Path)
    ap.add_argument("--core-x86-64", required=True, type=Path)
    ap.add_argument("--lpunpack", required=True, type=Path)
    ap.add_argument("--lpmake", required=True, type=Path)
    ap.add_argument("--lpdumps", required=True, type=Path)
    ap.add_argument("--avbtool", required=True, type=Path)
    ap.add_argument("--avb-key", required=True, type=Path)
    ap.add_argument("--apksigner", required=True, type=Path)
    ap.add_argument("--output-dir", required=True, type=Path)
    ap.add_argument("--source-head")
    args = ap.parse_args()

    for path in (args.base_image, args.apk, args.core_x86_64,
                 args.lpunpack, args.lpmake, args.lpdumps, args.avbtool,
                 args.avb_key, args.apksigner):
        if not path.is_file():
            raise SystemExit(f"MISSING_INPUT:{path}")
    validate_android_payload(args.core_x86_64, args.apk)

    out = args.output_dir.resolve()
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)
    work = out / "work"
    work.mkdir()

    repo_root = Path(__file__).resolve().parents[4]
    policy_src = repo_root / "mobile/rom/aosp/lab/system_ext_prime_policy.cil"
    init_src = repo_root / "mobile/rom/aosp/init/prime-mobile-core.rc"
    file_contexts_src = repo_root / "mobile/rom/aosp/sepolicy/system_ext/private/file_contexts"
    seapp_src = repo_root / "mobile/rom/aosp/sepolicy/system_ext/private/seapp_contexts"
    apk_cert_hex = apk_signing_cert_hex(args.apksigner, args.apk)
    lab_mac_permissions = work / "system_ext_mac_permissions.xml"
    write_lab_mac_permissions(lab_mac_permissions, apk_cert_hex)

    gpt = parse_gpt(args.base_image)
    super_raw = work / "base-super.img"
    base_vbmeta = work / "base-vbmeta.img"
    dd_extract(args.base_image, super_raw, gpt["super"]["start"], gpt["super"]["size"])
    dd_extract(args.base_image, base_vbmeta, gpt["vbmeta"]["start"], gpt["vbmeta"]["size"])

    dump = run(str(args.lpdumps), str(super_raw), capture=True)
    for name in EXPECTED_NAMES:
        if f"Name: {name}" not in dump:
            raise SystemExit(f"MISSING_LOGICAL_PARTITION:{name}")
    if f"Maximum size: {GROUP_MAX} bytes" not in dump:
        raise SystemExit("UNEXPECTED_DYNAMIC_GROUP_SIZE")

    parts = work / "parts"
    parts.mkdir()
    run(str(args.lpunpack), str(super_raw), str(parts))
    for name in EXPECTED_NAMES:
        if not (parts / f"{name}.img").is_file():
            raise SystemExit(f"UNPACK_MISSING:{name}")

    product = parts / "product.img"
    system_ext = parts / "system_ext.img"

    # Remove stale AVB footers, create modification headroom, and de-duplicate
    # shared ext4 blocks before debugfs writes.
    for image, grow_mib in ((product, 4), (system_ext, 16)):
        run("python3", str(args.avbtool), "erase_footer", "--image", str(image))
        with image.open("ab") as f:
            f.truncate(image.stat().st_size + grow_mib * 1024 * 1024)
        run("resize2fs", str(image))
        run("e2fsck", "-fy", "-E", "unshare_blocks", str(image))

    # Product HOME application.
    subprocess.run(["debugfs", "-w", "-R", "mkdir /app/PrimeMobileShell", str(product)],
                   check=True, text=True, capture_output=True)
    debugfs(product, "set_inode_field /app/PrimeMobileShell mode 040755", writable=True)
    set_label(product, "/app/PrimeMobileShell", "u:object_r:system_file:s0")
    replace_ext4_file(product, args.apk, "/app/PrimeMobileShell/PrimeMobileShell.apk",
                      "0100644", "u:object_r:system_file:s0")

    # system_ext Core, init and split policy.
    replace_ext4_file(system_ext, args.core_x86_64, "/bin/prime-mobile-core-android",
                      "0100755", "u:object_r:prime_mobile_core_exec:s0")
    replace_ext4_file(system_ext, init_src, "/etc/init/prime-mobile-core.rc",
                      "0100644", "u:object_r:system_file:s0")

    base_cil = work / "system_ext.base.cil"
    debugfs(system_ext, f"dump /etc/selinux/system_ext_sepolicy.cil {base_cil}")
    merged_cil = work / "system_ext_sepolicy.cil"
    merged_cil.write_bytes(base_cil.read_bytes() + b"\n" + policy_src.read_bytes())

    split_hash = work / "system_ext_sepolicy_and_mapping.sha256"
    # This deterministic value intentionally differs from the vendor copy so
    # Android rejects stale precompiled policy and recompiles the split CIL.
    split_hash.write_text(hashlib.sha256(merged_cil.read_bytes()).hexdigest() + "\n")

    replacements = [
        (merged_cil, "/etc/selinux/system_ext_sepolicy.cil"),
        (file_contexts_src, "/etc/selinux/system_ext_file_contexts"),
        (seapp_src, "/etc/selinux/system_ext_seapp_contexts"),
        (lab_mac_permissions, "/etc/selinux/system_ext_mac_permissions.xml"),
        (split_hash, "/etc/selinux/system_ext_sepolicy_and_mapping.sha256"),
    ]
    for host, dest in replacements:
        replace_ext4_file(system_ext, host, dest, "0100644", "u:object_r:system_file:s0")

    run("e2fsck", "-fy", str(product))
    run("e2fsck", "-fy", str(system_ext))

    sizes = {name: (parts / f"{name}.img").stat().st_size for name in EXPECTED_NAMES}
    if sum(sizes.values()) > GROUP_MAX:
        raise SystemExit(f"DYNAMIC_GROUP_OVERFLOW:{sum(sizes.values())}>{GROUP_MAX}")

    new_super = out / "prime-mobile-aosp35-super.img"
    argv = [
        str(args.lpmake),
        "--metadata-size", str(METADATA_SIZE),
        "--metadata-slots", str(METADATA_SLOTS),
        "--super-name", "super",
        "--device-size", str(gpt["super"]["size"] * 512),
        "--alignment", str(ALIGNMENT),
        "--group", f"{GROUP}:{GROUP_MAX}",
        "--force-full-image",
    ]
    for name in EXPECTED_NAMES:
        argv += ["--partition", f"{name}:readonly:{sizes[name]}:{GROUP}",
                 "--image", f"{name}={parts / (name + '.img')}"]
    argv += ["--output", str(new_super)]
    run(*argv)
    if new_super.stat().st_size != gpt["super"]["size"] * 512:
        raise SystemExit("SUPER_SIZE_CHANGED")

    # Lab vbmeta: preserve the base emulator's trusted signing identity and
    # descriptors, but disable verification/hashtree at the top level.
    # Never use this lab state on physical hardware.
    avb_pubkey = work / "lab-avb-key.avbpubkey"
    run("python3", str(args.avbtool), "extract_public_key",
        "--key", str(args.avb_key), "--output", str(avb_pubkey))
    avb_key_sha1 = hashlib.sha1(avb_pubkey.read_bytes()).hexdigest()
    base_vbmeta_info = run("python3", str(args.avbtool), "info_image",
                           "--image", str(base_vbmeta), capture=True)
    if f"Public key (sha1):        {avb_key_sha1}" not in base_vbmeta_info:
        raise SystemExit("AVB_KEY_DOES_NOT_MATCH_BASE_VBMETA")

    vbmeta_blob = work / "lab-vbmeta.blob"
    run("python3", str(args.avbtool), "make_vbmeta_image",
        "--output", str(vbmeta_blob),
        "--algorithm", "SHA256_RSA4096",
        "--key", str(args.avb_key),
        "--flags", "3",
        "--include_descriptors_from_image", str(base_vbmeta))
    vbmeta_top_size = vbmeta_blob.stat().st_size
    vbmeta_top_digest = sha256(vbmeta_blob)

    vbmeta = out / "prime-mobile-lab-vbmeta.img"
    vbmeta.write_bytes(vbmeta_blob.read_bytes())
    with vbmeta.open("ab") as f:
        f.truncate(gpt["vbmeta"]["size"] * 512)

    verified_boot_params = out / "VerifiedBootParams.textproto"
    verified_boot_params.write_text(
        "# Prime Mobile emulator LAB ONLY; signed base test-key identity, verification disabled.\n"
        "major_version: 2\n"
        f'param: "androidboot.vbmeta.size={vbmeta_top_size}"\n'
        'param: "androidboot.vbmeta.hash_alg=sha256"\n'
        f'param: "androidboot.vbmeta.digest={vbmeta_top_digest}"\n'
    )

    combined = out / "prime-mobile-aosp35-combined.img"
    shutil.copyfile(args.base_image, combined)
    dd_inject(vbmeta, combined, gpt["vbmeta"]["start"])
    dd_inject(new_super, combined, gpt["super"]["start"])

    # Structural readback.
    rebuilt_dump = run(str(args.lpdumps), str(new_super), capture=True)
    if "Name: system_ext" not in rebuilt_dump or "Name: product" not in rebuilt_dump:
        raise SystemExit("REBUILT_SUPER_INVALID")
    vbmeta_info = run("python3", str(args.avbtool), "info_image",
                      "--image", str(vbmeta), capture=True)
    if "Flags:                    3" not in vbmeta_info:
        raise SystemExit("LAB_VBMETA_FLAGS_NOT_3")
    if f"Public key (sha1):        {avb_key_sha1}" not in vbmeta_info:
        raise SystemExit("LAB_VBMETA_SIGNING_IDENTITY_CHANGED")

    source_head = args.source_head or run("git", "-C", str(repo_root), "rev-parse", "HEAD", capture=True).strip()

    receipt = {
        "schema": "prime.mobile.aosp15.emulator-image.lab.v1",
        "source_head": source_head,
        "lab_only": True,
        "physical_flash_authorized": False,
        "selinux_expected": "Enforcing",
        "avb": {
            "lab_only": True,
            "verification_disabled": True,
            "hashtree_disabled": True,
            "flags": 3,
            "base_signing_key_sha1": avb_key_sha1,
            "top_vbmeta_size": vbmeta_top_size,
            "top_vbmeta_digest": vbmeta_top_digest,
        },
        "inputs": {
            "base_image": {"path": str(args.base_image), "sha256": sha256(args.base_image)},
            "apk": {"path": str(args.apk), "sha256": sha256(args.apk)},
            "core_x86_64": {"path": str(args.core_x86_64), "sha256": sha256(args.core_x86_64)},
            "lpunpack": {"sha256": sha256(args.lpunpack)},
            "lpmake": {"sha256": sha256(args.lpmake)},
            "lpdumps": {"sha256": sha256(args.lpdumps)},
            "avbtool": {"sha256": sha256(args.avbtool)},
            "avb_key": {"sha256": sha256(args.avb_key)},
            "apksigner": {"sha256": sha256(args.apksigner)},
            "apk_signing_cert_sha256": hashlib.sha256(bytes.fromhex(apk_cert_hex)).hexdigest(),
        },
        "logical_partition_sizes": sizes,
        "outputs": {
            "combined": {"path": str(combined), "size": combined.stat().st_size,
                         "sha256": sha256(combined)},
            "super": {"path": str(new_super), "size": new_super.stat().st_size,
                      "sha256": sha256(new_super)},
            "vbmeta": {"path": str(vbmeta), "size": vbmeta.stat().st_size,
                       "sha256": sha256(vbmeta)},
            "verified_boot_params": {"path": str(verified_boot_params),
                                     "sha256": sha256(verified_boot_params)},
        },
        "expected_runtime_proof": {
            "boot_completed": True,
            "selinux_enforcing": True,
            "prime_core_service_running": True,
            "prime_core_domain": "u:r:prime_mobile_core:s0",
            "prime_shell_domain": "u:r:prime_mobile_shell:s0",
            "socket_label": "u:object_r:prime_mobile_core_socket:s0",
            "restart_after_kill": True,
            "survives_reboot": True,
        },
    }
    (out / "receipt.json").write_text(json.dumps(receipt, indent=2, sort_keys=True) + "\n")
    print(json.dumps(receipt["outputs"], indent=2))
    print("PRIME_MOBILE_AOSP15_EMULATOR_IMAGE_BUILT_LAB_ONLY")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
