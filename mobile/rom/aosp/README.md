# Prime Mobile AOSP system-image integration

The existing repository contains the shared Linux Prime Core plus a new native Android HOME application. This directory provides **only an AOSP build integration fragment** for the Prime graphical shell. It is not a ROM or an installable image.

A properly built Android system image must select and pin a complete AOSP/GSI framework, preserve its applicable SELinux file-contexts and AVB chain, and pair with an actually compatible SM-A145P kernel/vendor/HAL/partition layout. The phone currently runs TWRP only; no Android installation is required to compile this module. No automatic flashing, vbmeta disable, stock firmware downgrade, bootloader mutation or generic GSI-as-ready claim is permitted.

The `prime-mobile-shell.mk` fragment adds the ordinary `PrimeMobileShell` Android application to the **product image** of an authorized, otherwise complete AOSP product build. The matching `mobile/shell/Android.bp` provides a Soong module from the same sources as the independently built APK. This app is not platform-privileged. Calling it Prime Mobile does not make it a complete OS.

**Admission before a real image**: (1) pinned complete AOSP build artifacts or source, (2) exact device vendor interface/partition geometry, (3) concrete Android-compatible Prime Core service bridge, (4) SELinux/AVB and installer/recovery chain, (5) boot/UI and phone functions in actual guest or device tests. Until then **no TWRP ZIP** is generated and **no phone is modified**. Device vendor and signing materials must be handled according to their licenses; copying Samsung/Google proprietary blobs from public dumps without redistribution rights is prohibited.

## 2026-12-21 CURRENT Android 15 emulator acceptance

This section supersedes earlier statements in this file that described this directory as source-only or said no complete emulator image had been built. It does not supersede any physical SM-A145P safety gate.

Exact source head: 89d18f1ca44c68e686a359ec7f0c4ae5a5a8f1bf.

The bounded lab builder produced and booted a complete Android 15 emulator combined image from the pinned API-35 default x86_64 base, Android/Bionic Prime Core and current Prime Mobile HOME/Prime Files APK. The generated lab vbmeta uses flags=3 to disable verification/hashtree for emulator qualification only. That AVB configuration must never be transferred to the Samsung device.

Frozen evidence:
- base image SHA256 8d7b29ad96c15adb663a5a8ced7f3ea40552019626f6a4420c54dc061f569970
- HOME/Prime Files APK SHA256 c706049b73c4ae1daa23d026dc994554e795f4d8b1defdaf4aebc08bd3e0697d
- x86_64 Android/Bionic Core SHA256 9572088b797539de8d40fdda7bc23411d8ed21009443002845b96bfb5d7ace1b
- final combined image SHA256 772330aba283167e7d20be62f207ce4b58f42468a9d85148d87c776d3aa4d52f
- final super image SHA256 ee81e0e47ae4d89ec4f8b73e9fe465a4480183cb2b1b2df1339545dba70abdf3
- lab vbmeta SHA256 d48e47ad9d41b85e4b9d868d54225345da645859457763bee2a8b64b3cd4fe22
- verified-boot parameters SHA256 fec8544c54b15c4d640bbbac12e82c0f358d49b574780f1a747830692809ec0e
- runtime vbmeta digest 56dc8aa24963c0830e16cabba22c9e0dd0487c8021fbe7dba26f988f1171edef, size 5056

Mechanical runtime proof on KRATOS:
- Android reaches sys.boot_completed=1.
- SELinux remains Enforcing.
- init reports prime_mobile_core=running.
- Core runs as u:r:prime_mobile_core:s0.
- reserved socket is 0660 system:everybody with label u:object_r:prime_mobile_core_socket:s0.
- HOME runs in dedicated u:r:prime_mobile_shell:s0 with Android MCS categories.
- HOME negotiates the reserved LocalSocket and displays Core API 1 capabilities (unverified).
- Prime Files launches inside the same APK and begins in truthful scoped-storage-only state.
- no Prime-specific SELinux AVC denials remain after HOME/Core and Prime Files launch.
- killing Core causes init to restart it under a new PID and HOME reconnects successfully.
- after full emulator reboot, boot complete, Enforcing, Core/socket/domain and HOME/Core negotiation all return with no Prime-specific AVC denial.

A separate clean-stock Android 15 run proved the Prime Files DocumentsProvider loop: persisted document-tree grant, browse, current-folder filtering, create folder/file, rename, navigation/back-stack, delete, cleanup and grant survival across process death. Prime Files requests no broad external-storage permission.

This closes the Android 15 emulator product/lifecycle gate. It does NOT qualify the physical SM-A145P, Samsung vendor/HAL compatibility, handset AVB or rollback, telephony, display/touch, suspend/thermal behavior or release signing.
