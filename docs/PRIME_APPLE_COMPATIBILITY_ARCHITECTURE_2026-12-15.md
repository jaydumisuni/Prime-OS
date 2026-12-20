# Prime Apple Compatibility Architecture — 2026-12-15

**Status:** architecture decision / donor disposition. This closes the open-ended P6/P7 *architecture question*, not implementation, production qualification, Apple licensing, or release acceptance.

## Goal

Prime should support Apple workloads without making every use case pay for one heavyweight runtime and without duplicating mechanisms already demonstrated elsewhere.

The Prime-owned responsibility is orchestration:

`artifact + host truth + workload policy -> qualified Apple backend -> lifecycle/proof`

Prime Core remains Linux-based. Apple compatibility stays optional and dormant until a workload activates it.

## Recovered evidence

### iDroid / ikernel — userspace-personality donor

Upstream: https://github.com/tiann/iDroid
TTG fork: https://github.com/jaydumisuni/iDroid

Current iDroid evidence demonstrates a Linux-hosted Apple userspace route in which ARM64 Apple processes execute directly while `ikernel` supplies Mach/BSD/IOKit-style kernel contracts. The project supports iOS and has experimental macOS, iPad and Apple Watch paths, with Metal-to-Vulkan graphics work.

**Prime disposition: ADAPT / isolate.** Use it as the primary Apple Personality donor and behavior reference. GPL-3.0 code must not be copied indiscriminately into Prime Core; preserve a clean optional-component/provider boundary and perform a separate license review before code reuse.

### xnulinux — hosted-XNU donor

Upstream: https://github.com/AFK-surf/xnulinux

xnulinux demonstrates real XNU hosted inside an ARM64 Linux kernel through a foreign-kernel interface, with macOS userspace reaching loginwindow/WindowServer/Dock/Finder/Safari/Chrome and GPU bridging where supported.

Its host envelope is materially heavier than the personality route: ARM64, PAuth, 4K pages, substantial reserved RAM, kernel modules and Apple-provided system material.

**Prime disposition: ADAPT as a Hosted XNU backend candidate.** It is not the default for every Mach-O workload. Select it when fuller XNU/macOS semantics are required and the host is qualified.

### TTG Virtual Hardware Lab — exact-device evidence/provider

Repository: https://github.com/jaydumisuni/TTG-Virtual-Hardware-Lab

The Lab provides a different capability: device-level Apple execution, restore and firmware behavior rather than lightweight application compatibility.

Recovered local evidence on KRATOS includes:

- G124: genuine iOS 14.0 (18A373) virtual iPhone 11 reached Hello, completed Setup Assistant, restarted to lock screen, accepted touch, reached Home/SpringBoard UI and launched Settings;
- later iOS 18.5 work reached Darwin 24.5 + launchd and progressed through dyld cache, APFS and Cryptex integration;
- later G17x/G18x work developed Apple-compatible APFS write/interoperability mechanisms and encrypted-APFS/FDE research while preserving fail-closed boot acceptance.

**Prime disposition: ADAPT as a Specialized/Virtual Apple Device Provider and evidence source.** Do not duplicate its QEMU/device/restore machinery inside an application personality.

## Prime routing model

Prime should expose one logical Apple/Darwin compatibility family with distinct backend roles:

| Workload / need | Preferred route | Why |
| --- | --- | --- |
| Mach-O / Apple app that fits compatibility contracts | Apple Personality | lowest integration/resource cost; direct userspace route |
| iOS/iPadOS/watchOS userspace workload | Apple Personality | shared Darwin/Mach substrate where qualified |
| full macOS environment or XNU-specific semantics | Hosted XNU | real XNU + macOS userspace |
| exact iPhone boot, restore, DFU/Recovery, firmware/APFS device experiment | Virtual Apple Device Provider | device fidelity is a different abstraction from app execution |
| unsupported host, licensing constraint, missing local capability | Remote/official Provider | truthful fallback |

The routes are complementary, not cumulative requirements for each workload.

## X-Ray, PHI and Prime Exec

**X-Ray / Prime Hardware Graph** observes host facts: architecture, ISA/PAuth/LSE where exposed, page size, RAM, GPU/driver/Vulkan state, storage and relevant kernel capability.

**PHI** evaluates the resource/capability envelope and whether activating an Apple backend is appropriate under current memory, thermal, power and workload conditions.

**Prime Exec** recognizes Mach-O, `.app`, IPA and target architecture, then selects only a backend whose capability is present and healthy.

A backend that is installed but unqualified for the current host is not "supported". A backend that is unused should consume no persistent heavy runtime resources beyond bounded discovery metadata.

## Shared Apple substrate

P6 and P7 should share only mechanisms whose evidence supports reuse:

- Mach/BSD syscall semantics;
- Mach IPC/MIG;
- IOKit-style service contracts;
- Mach-O loading and architecture inspection;
- signing/entitlement/trust metadata;
- graphics translation/bridging;
- input/audio/network bridges;
- APFS/HFS+ understanding;
- lifecycle/resource-policy integration.

Target-specific services, UI, firmware, SEP/security behavior, modem/sensors and release acceptance remain separate.

## What is closed

The following roadmap question is closed:

> How can Prime provide local macOS/iOS-family compatibility without inventing a complete Apple OS stack from zero?

Answer: a Prime-owned routing/orchestration layer over an Apple Personality, Hosted XNU, exact-device Provider and remote/official fallback, selected from host/workload evidence.

This is an architecture closure only.

## What remains before P6/P7 release

1. Define later-phase Prime capability records for Apple backend availability without changing P1's frozen Prime Exec contract prematurely.
2. Qualify an Apple Personality adapter on a Prime ARM64 host.
3. Qualify Hosted XNU on a host that meets its real hardware/kernel/resource envelope.
4. Connect TTG Lab through a bounded SpecializedProvider contract rather than copying its device machinery into Prime.
5. Prove X-Ray/PHI-driven backend eligibility and dormant-resource behavior.
6. Prove representative macOS/iOS-family workloads, negative unsupported-host cases, lifecycle shutdown, rollback/recovery and failure reporting.
7. Complete license/distribution review for each donor/component and keep Apple firmware/system material outside Prime distribution where required.

## SIM comparison

A bounded TTG-Simulation comparison performed during the 2026-12-15 recovery favored the complementary multi-backend route over single-donor routes and remained the winner across the performed sensitivity sweep.

That run is **candidate reasoning evidence only** because its comparative dimension values were constructed from the recovered donor/Lab evidence for this decision. It does not certify P6/P7 or replace independent implementation proof.

## Decision

**Update existing documentation.**

P6 and P7 remain separate release/acceptance gates but share an Apple/Darwin foundation. Their architecture is no longer "research until a viable mechanism appears"; viable mechanisms exist. Prime's remaining task is integration, qualification, resource-aware routing and release proof.
