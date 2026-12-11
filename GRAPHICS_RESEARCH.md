# Graphics research: NVIDIA RTX 5060

**Status: no acceleration claim.** Host update (2026-12-11, CachyOS kernel
7.3.8, NVIDIA open kernel module 620.85.02): `nvidia-smi` now reports the
RTX 5060, `glxinfo -B` reports OpenGL 4.6 on the RTX 5060 with direct
rendering, and `vulkaninfo --summary` lists the RTX 5060 as a discrete
Vulkan 1.4.357 device. (Earlier, `nvidia-smi` could not communicate with the
driver.) Host enumeration is not rendering proof, and Waydroid is installed
but not initialized, so the Android runtime, GPU device path, rendering API,
frame rate, and frame pacing remain untested.

## Findings

| Approach | NVIDIA path | Performance and compatibility implications | Assessment |
|---|---|---|---|
| Stock Waydroid | Shares host kernel and Wayland compositor; stock Android graphics stack does not include a compatible proprietary NVIDIA Android vendor driver. Official workaround for unsupported NVIDIA is SwiftShader (software rendering). | Low container overhead, but software graphics is not appropriate for the target game. Native NVIDIA OpenGL/Vulkan on the Linux host does not automatically bridge the Android bionic ABI, gralloc buffers, fences, or Android Vulkan HAL. | Do not select stock configuration for gaming on the single NVIDIA GPU. |
| Waydroid + community `waydroid-nvidia` | Custom Android vendor image and multiple NVIDIA paths (community NVK/RM backend, glibc shims, or Venus/virgl route). The project lists RTX 50 and recent driver combinations as supported, with per-mode caveats. | Potentially the lowest-overhead candidate because it remains a container and shares buffers with Wayland. It is third-party integration code, has strict driver/Wayland/kernel prerequisites, and needs validation against the exact RTX 5060, driver, Android image, and Standoff 2 build. | Preferred experiment after repairing the host NVIDIA driver. Not a SUPRABBYS verified capability. Review/ pin the project version and image before installing. |
| QEMU/KVM + virtio-gpu (VirGL/Venus) | Host `virglrenderer`/Vulkan replays guest graphics calls on host GPU. Waydroid documents QEMU as its known VM route for 3D on unsupported host GPUs. | Adds guest device, synchronization, and display composition layers; graphics backend and guest image compatibility matter. QEMU describes 3D as evolving and notes the security implications of exposing GPU access. Android guest support is less certain than a typical Linux guest. | Useful isolated fallback experiment. Do not presume it is faster or compatible with Standoff 2. |
| QEMU/KVM + PCI GPU passthrough | Guest owns the physical NVIDIA GPU using VFIO. | Closest to direct GPU access, but requires IOMMU grouping and generally dedicating the device to the guest. Target Ryzen 5 8400F has no integrated display GPU (F-series), so passing the RTX 5060 through would remove the host's only display GPU unless a second GPU is added. | Not practical as the default for this single-GPU workstation. |
| Android-x86 image | Android x86 guest with virtual or passed-through GPU. | Android-x86's published release history is old (Android 9.0 release page); modern mobile games can require ARM translation, newer Android APIs, Play Integrity, or device services. Image and game compatibility are significant risks. | Not selected without a specific maintained image and game compatibility evidence. |

NVIDIA's Linux driver supports OpenGL and Vulkan on supported GeForce hardware.
That says nothing by itself about Android graphics integration: Android apps
also depend on compatible GLES/Vulkan HALs, allocator/compositor buffer formats,
and cross-process synchronization. Keep these evidence levels distinct:

1. Host driver installed and module loaded.
2. Host OpenGL/Vulkan can enumerate and render on the RTX 5060.
3. Android reports the intended hardware renderer and API.
4. The game renders correctly and sustained load is stable.
5. Measured frame times and input-to-photon latency meet targets.

On the development host, level 1 is met and level 2 is met for enumeration
only (no render test has been run). Levels 3-5 are not met.

## Frame pacing and latency plan

Average FPS alone misses uneven delivery. Benchmark records should include
runtime/image/driver/game versions, resolution, refresh rate, a warm-up period,
frame-time median/p95/p99, dropped or late frames, CPU/GPU utilization, and a
repeatable scene/duration. Record the source and sampling interval for every
metric. Android `dumpsys gfxinfo` may not expose reliable game-engine frame
times for every title; SurfaceFlinger/frame-timeline or game-specific timing
must be evaluated before enabling FPS fields. Unknown values stay unavailable,
not zero.

Input latency also includes key/mouse capture, mapping/injection, Android input
dispatch, game simulation, render queue depth, GPU submission, compositor
composition, and monitor scanout. Waydroid avoids a guest VM but its custom
graphics path and compositor can still add synchronization and queueing. QEMU
adds a virtual device/display path. Measure latency with an external
high-speed-camera or hardware input-to-photon method; do not infer it from
container architecture or reported FPS.

## Recommendation

Repair and verify the host NVIDIA driver first. Then evaluate stock Waydroid
only as a negative/control baseline and test the community NVIDIA vendor path
in a disposable/reversible setup after reviewing its installation and rollback
instructions. Confirm Vulkan/GLES renderer in Android, run Standoff 2 without
changing game files or anti-cheat behavior, then collect repeatable frame-time
and latency measurements. Keep QEMU/VirGL as a separate fallback benchmark.
Until these steps pass, the UI and CLI must display acceleration/FPS as
**unverified or unavailable**.

## Sources

- [Waydroid: unsupported GPU / QEMU 3D guidance](https://docs.waydro.id/faq/get-waydroid-to-work-through-a-vm)
- [Waydroid command-line reference](https://docs.waydro.id/usage/waydroid-command-line-options)
- [NVIDIA Linux Vulkan driver support](https://developer.nvidia.com/vulkan-driver)
- [AMD Ryzen 5 8400F specifications](https://www.amd.com/en/products/processors/desktops/ryzen/8000-series/amd-ryzen-5-8400f.html) (discrete graphics card required)
- [QEMU virtio-gpu documentation](https://www.qemu.org/docs/master/system/devices/virtio/virtio-gpu.html)
- [Mesa VirGL documentation](https://docs.mesa3d.org/drivers/virgl.html)
- [Community Waydroid NVIDIA support matrix](https://github.com/Shiro836/waydroid-nvidia)
- [Community integration architecture](https://github.com/Shiro836/waydroid-nvidia/blob/main/docs/architecture.md)
- [Android-x86 releases](https://www.android-x86.org/releases)
