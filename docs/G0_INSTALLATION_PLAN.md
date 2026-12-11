# G0 installation plan: hardware validation (Waydroid + waydroid-nvidia)

Status: **revision 2 (2026-12-11), awaiting approval. Nothing in this plan
has been executed.** No sudo command has run, and nothing has been
installed, initialized or built.

Each command carries its own label:

- `[user]` runs as your normal user and changes nothing outside your home
  directory and the build/cache folders named in the step;
- `[root]` needs `sudo`. You run it yourself, only after approving that step.

Evidence labels: **verified** (checked on this host or by hash), **sourced**
(from the cited project, not tested here) and **untested**.

---

## 1. Decisions

| Item | Pinned choice | Pin |
|---|---|---|
| GPU stack | waydroid-nvidia **v0.4.0**, AUR `waydroid-nvidia-bin` **0.4.0-1** | AUR git commit `846f6b164f9ce8f4d3f570e2d727bf4f15610e0f`; GitHub tag `v0.4.0` = commit `08dbccf378d0a24e6e56dc9d406a87c39c6e38c3`; every source pinned by SHA-256 in the PKGBUILD (§2.3) |
| Fallback GPU stack | waydroid-nvidia v0.3.0 (AUR 0.3.0) | AUR commit `72f69e295af1889179bf4f612a98593a3dd66801`; tag `v0.3.0` = commit `c42f12c3685d81a2fb5b1ef3f79b1fc2ea5dd487` |
| Driver mode | `nvidia-prolapse` (default), GLES via ANGLE (`--native-gl off`, default) | — |
| Android image | Official Waydroid LineageOS 20 (Android 13) x86_64 **GAPPS** system + MAINLINE vendor | Approved zip SHA-256 values in §2.4, installed as **preinstalled images** so `waydroid init` downloads nothing. **Not yet established as pinned:** this depends on the P2 source check and the I3 checks (§2.4) |
| Patched Waydroid | Built by the PKGBUILD from upstream waydroid commit `a33a5c0b31d89d6ce687381104b30aff4dd2d330` | SHA-256 in PKGBUILD |
| ARM translation | **libhoudini (Android 13)** first; **libndk (Android 13)** as the A/B alternative | waydroid_script commit `4a50dabd97fcb632a608b1421105258862a5b994`; archives pinned by git commit plus the SHA-256 recorded in §5 |
| Game source | Google Play Store, Standoff 2 **1.1.0** (`com.axlebolt.standoff2`) | Version recorded at install time with `pm dump` |

Why v0.4.0 and not v0.3.0 or v0.2.0:

- **v0.2.0 is excluded.** NVIDIA 620.x driver profiles (including our
  **620.85.02**) were added in v0.3.0, and issue #41 shows v0.2.0 refusing a
  620 driver.
- **v0.4.0 is preferred over v0.3.0** because:
  - it is what the AUR ships now;
  - its release notes list an **RTX 5060 Ti** among the tested GPUs. That is
    a different card from our **RTX 5060** (Vulkan device ID `0x2d05` on this
    host), so it counts only as same-generation evidence (§2.1);
  - issue #42 reports v0.4.0 on **driver 620.85.02** (our driver version)
    with LineageOS 20 GAPPS and libhoudini running 3DMark Wild Life Extreme.
    That report is from an **RTX 3060 Laptop on KDE Plasma 6**, so it matches
    our driver version, not our GPU or compositor.
- **The risk:** v0.4.0 is a complete Rust rewrite of the driver stack, only 6
  days old. v0.3.0 stays pinned as the fallback; its known crash affects only
  pre-RTX 3000 GPUs.

---

## 2. Release review (waydroid-nvidia)

### 2.1 Claims, checked against evidence

| Claim (project README / release notes) | Status |
|---|---|
| RTX 50 (Blackwell) ✅ in the default mode | Sourced (project matrix, per GPU family). Not tested here |
| v0.4.0 "tested and verified" on RTX 5060 Ti and RTX 5090 | Sourced. **No source names the RTX 5060 (non-Ti) as tested.** Our RTX 5060 is **untested** until gate I3c passes on this host and level 3 is reached in I8 |
| "Driver 570–621, open module: ✅ on 615 and 620" | Sourced. Our driver is 620.85.02, open module (verified) |
| 620.85.02 exact ABI profile (v0.3.0 notes) | Sourced |
| "475 FPS Wild Life Extreme on RTX 5090, 93 % of NVIDIA's driver" | Project's own benchmark (v0.2.0). Not independently reproduced, and a different GPU |
| Tested on Arch and CachyOS, "tested on KDE Plasma 6" | Sourced. **Hyprland: untested** (not listed by the project, no report found). It stays untested until I4/I8 show it working (§10) |
| "Only the official Android 13 image (LineageOS 20) is supported" | Sourced. This determines the ARM-translation choice (Android 13 builds) |
| Every asset built by CI and signed (SLSA provenance) | Partly verified: the AUR SHA-256 sums match the release `SHA256SUMS` and GitHub's asset digests (three sources agree, §2.3). Provenance signatures not checked (optional P3) |
| Setup gates the vendor image on this GPU before activating it, keeps the official vendor image, and undoes the switch on failure | Verified by reading `vendor_image.py` (`install`, `restore_official`) at the pinned commit |
| Setup supports already-initialized installs that use preinstalled images (`system_ota = None`) | Verified by reading `waydroid-nvidia-setup` at the pinned AUR commit. Without `-s` it skips `waydroid init` and keeps the installed `system.img`; with `-s` it refuses. Not documented as tested upstream, so **untested** in practice |

### 2.2 What `sudo waydroid-nvidia-setup` does (read from the pinned script)

In this plan it runs **after** our own `waydroid init` with preinstalled
images and **without `-s`** (I3). It then:

1. Checks for an NVIDIA render node and `nvidia-drm.modeset=Y`.
2. Sees `/var/lib/waydroid/waydroid.cfg` already exists, so it **does not run
   `waydroid init`** (and so downloads no Android image).
3. Writes `waydroid.cfg`:
   - Properties it sets: `debug.hwui.renderer=skiavk`,
     `persist.waydroid.use_subsurface=true` and SurfaceFlinger vsync
     offsets.
   - Waydroid settings: `suspend_action=none`, `drm_device=/dev/dri/renderD128`
     and `nvidia_driver_mode`.
   - It removes only stale `gralloc` overrides and **keeps other properties**,
     so the ARM-translation properties survive a re-run.
4. Gates its vendor image on the GPU and kernel module. This takes a few
   minutes; logs go to `/var/lib/waydroid-nvidia/gate-*`.
5. Moves the official vendor image from `images_path` (here
   `/etc/waydroid-extra/images`) to
   `/var/lib/waydroid-nvidia/vendor-image/official/`, puts its own
   `vendor.img` in `images_path`, and backs up the previous cfg to
   `/var/lib/waydroid/before-vendor-image-<time>/`.
6. Activates the vendor image and **enables and starts
   `waydroid-container.service`** (currently disabled on this host).
7. Writes a container drop-in in
   `/etc/systemd/system/waydroid-container.service.d/`. The package itself
   installs udev rules for the render node and `/dev/udmabuf`.

It does **not** touch Android user data (`/var/lib/waydroid/data`,
`~/.local/share/waydroid`).

### 2.3 Pinned artifacts (verified 2026-12-11)

AUR files at commit `846f6b16…` (full values are in P2):

```
e8846269c8d919b1ed73ece5550c0031f2095d72f7d69c60cf28ab5c9ed00b03  PKGBUILD
159de47f1053dcf50f8dbf1a54b0b48023fb1a82ef7565b73cc23ccc3fc66f0f  .SRCINFO
3c2baa9fccd224c596764bb829b7d4857fed5746e3ac2f5f50e91ae8c09fd21b  waydroid-nvidia-setup
0bb268044c08ef3bd3f51d575c89c40ad2ebb3d9647def0da50cc375474b2b00  waydroid-nvidia.install
```

The PKGBUILD's own `sha256sums` array also covers its other local files
(`wd-venus.service`, `waydroid-venus.tmpfiles`, `waydroid-nvidia.rules`,
`waydroid-nvidia-gpu.rules`, `waydroid-nvidia-driver.hook`,
`driver-update-note`). `makepkg` checks them, and the git commit pins them.

Release assets named by the PKGBUILD, cross-checked against v0.4.0
`SHA256SUMS` and the GitHub API asset digests (all three agree):

```
a228fc3dc20bb7740bcc3f5c08da11d2c60117e9bb66a637f13261d687362f5f  waydroid-nvidia-host-x86_64-v0.4.0.tar.zst
6c2546ef10b08ddfb2b97ee134a08baf20f06003550b78e70d6d21694c4fbb03  waydroid-nvidia-guest-android-x86_64-v0.4.0.tar.zst
afcd878dfe17f822205aa1803a47b71e198271f9dbec4a7c7e917ac56b746290  waydroid-nvidia-guest-prebuilts-v0.4.0.tar.zst
b6ee503c77518e2723258f0cb9c859a281f7082cae559adcca01cc603974c48a  waydroid-nvidia-native-x86_64-v0.4.0.tar.zst
c489995c0f079f4202571ccc7913909536161b80c807c19723940a0920a8e56d  waydroid-nvidia-vendor-x86_64-v0.4.0.zip   (207 MB)
24c2a1e6cc11987a2a9acc716f6a6c069d0399b24c64f25aa5d297cdc0655d79  waydroid-nvidia-vendor-ota-v0.4.0.json
```

The PKGBUILD also pins the v0.4.0 source tarball (`97aba82b…`) and the
upstream waydroid tarball at `a33a5c0b…` (`e7817bea…`). `makepkg` refuses
any mismatch.

**Rejected:** the project's documented one-liner
`curl …/main/packaging/install.sh | sudo bash` fetches the installer from the
moving `main` branch and runs it as root. That is an unpinned download.

### 2.4 Android images: closing the OTA time-of-check/time-of-use gap

**Problem (verified by reading Waydroid 1.6.3, `/usr/lib/waydroid/tools`):**

- `waydroid init` without preinstalled images calls `helpers.images.get()`.
- That function **fetches the OTA channel JSON again at that moment**,
  downloads the newest entry, and checks the file's SHA-256 **against the
  JSON it just fetched**.
- An approved hash checked earlier (the old P4) is never consulted, so the
  channel could change between the check and `init`.
- `-i/--images_path` does not help: any path outside the preinstalled
  locations still goes through `images.get()`.
- The previous revision's "re-check right before init" therefore did **not**
  pin the images.

**Supported mechanism (Waydroid 1.6.3, `initializer.setup_config`):**

- If `/etc/waydroid-extra/images` (or `/usr/share/waydroid-extra/images`)
  contains both `system.img` and `vendor.img`, `init` uses them as
  **preinstalled images**: it sets `images_path` to that folder and
  `system_ota = vendor_ota = None`, and **skips `images.get()` entirely** (no
  OTA request, no download).
- waydroid-nvidia's setup recognizes this state (`system_ota = None`, "images
  it does not download") and proceeds when run without `-s` (§2.1).

**Plan:**

- P6 `[user]` downloads the two approved zips, selected **by their approved
  SHA-256 `id`** (not "newest"), checks them with `sha256sum -c`, extracts
  `system.img` and `vendor.img`, and records the image hashes.
- I3 `[root]` installs those exact files into `/etc/waydroid-extra/images`,
  re-checks them, runs `waydroid init` (no download), and confirms
  `system_ota = None` before running the setup.

Approved zips (OTA entries recorded on 2026-12-11):

| Image | File | SHA-256 (OTA `id`) | Size |
|---|---|---|---|
| System, GAPPS | `lineage-20.0-20260927-GAPPS-waydroid_x86_64-system.zip` | `1d79df0b17ab8f79d66fd3b5f94500cc02f1abe149cf8caa391380092ede6e2a` | 1.19 GB |
| Vendor, MAINLINE | `lineage-20.0-20261022-MAINLINE-waydroid_x86_64-vendor.zip` | `91663c337013145208b6c533d7e1fa2a915a9864ddc8fc56966f40cd759648ac` | 190 MB |

**Pin status: not yet established.** Two things are still open:

1. The installed Waydroid will be the **patched** build from upstream commit
   `a33a5c0b` + waydroid-nvidia patches, not the 1.6.3 code I read. P2
   inspects `tools/actions/initializer.py` and `tools/helpers/images.py` in
   the prepared source tree. **STOP** if the preinstalled-image branch or the
   `images_path not in preinstalled_images_paths` guard differs.
2. I3 must show no download, `system_ota = None`, and `system.img` /
   `vendor.img` hashes equal to the P6 record.

Only when both hold are the Android images pinned. Consequences:

- Android system updates stop arriving through `waydroid upgrade`. Any update
  becomes a repeat of P6 and I3 with newly approved hashes, which is
  intended.
- The waydroid-nvidia troubleshooting note ("Waydroid prefers images in
  `/etc/waydroid-extra/images`") is expected behaviour here, not a fault.
- Preinstalled-image mode with waydroid-nvidia is supported by the code paths
  read but **untested** upstream and here.

**Rejected alternatives:**

- A localhost OTA channel (`waydroid init -c/-v`): more moving parts, and the
  setup's `-s` logic expects upstream channel paths.
- Verifying after a normal OTA init: that only *detects* a different image
  after it is installed.

---

## 3. Host prerequisites (verified read-only, 2026-12-11)

| Requirement | Found | Status |
|---|---|---|
| NVIDIA open kernel module, supported driver | `NVIDIA UNIX Open Kernel Module 620.85.02` (CachyOS build) | ✅ |
| `nvidia-drm.modeset=Y` | `/sys/module/nvidia_drm/parameters/modeset` = `Y` (fbdev = `Y`) | ✅ |
| NVIDIA render node | `/dev/dri/renderD128`, vendor `0x10de`, driver `nvidia`, mode `crw-rw-rw-` | ✅ |
| GPU model | **RTX 5060**, Vulkan device ID `0x2d05` (not the 5060 Ti named in release notes) | ✅ detected; waydroid-nvidia support **untested** |
| Wayland desktop on the NVIDIA GPU | Hyprland 0.57.2 on the only GPU (Ryzen 5 8400F has no iGPU) | ✅ requirement met; **Hyprland compatibility untested** (§4) |
| binder | `binder` filesystem supported by the kernel (`/proc/filesystems`) | ✅ |
| PKGBUILD dependencies | lxc 7.0.0, python-gbinder 1.3.1, python-gobject, nftables, dnsmasq, gtk3, python-dbus, binutils, e2fsprogs, util-linux, libepoxy, libdrm, mesa, libx11, expat, vulkan-icd-loader, pipewire-pulse: **all installed** | ✅ |
| 32-bit NVIDIA libraries (only for the `glibc-shim` fallback mode) | `lib32-nvidia-utils 620.85.02` | ✅ |
| Build tools | git, makepkg, zstd, bsdtar present | ✅ |
| Provenance verification | `gh` present but not logged in; `cosign` missing | ⚪ optional (P3) |
| Free space | 212 GB free on `/` (needs ~9 GB: zips + extracted images, vendor zip, ~2 GB game) | ✅ |
| Existing Waydroid state | `/var/lib/waydroid`, `~/.local/share/waydroid`, `/etc/waydroid-extra` and `/usr/share/waydroid-extra` absent; `waydroid-container.service` disabled/inactive | ✅ clean slate |
| Stock Waydroid for rollback | `/var/cache/pacman/pkg/waydroid-1.6.3-1-any.pkg.tar.zst` (+ `.sig`) present | ✅ |
| Firewall | **ufw enabled and active** | ⚠️ may block Android DHCP/DNS (step I6) |
| `XDG_CACHE_HOME` | unset in your environment | ✅ (I5 sets the cache path explicitly anyway) |

---

## 4. Conflicts and risks with the existing NVIDIA and Waydroid setup

1. **`waydroid` is replaced.** `waydroid-nvidia-bin` has
   `provides/conflicts=waydroid`; pacman removes `extra/waydroid 1.6.3-1`
   and installs a patched Waydroid built from upstream commit `a33a5c0b`.
   SUPRABBYS's Waydroid status parser was tested against 1.6.3 output, so it
   must be rechecked after the switch (step I8).
2. **The container stops working after NVIDIA updates.** The vendor image is
   gated on the loaded kernel module. After an NVIDIA update the container
   refuses to start until `sudo waydroid-nvidia-setup` runs again, and a
   brand-new driver may be refused until a later waydroid-nvidia release
   supports it. **Do not update NVIDIA packages during G0.**
3. **The CachyOS module packages are not watched by the project's hook.** The
   pacman hook watches `nvidia-utils`, `nvidia-open*` and similar, but not
   CachyOS's prebuilt `linux-cachyos*-nvidia-open` packages. In practice
   `nvidia-utils` moves in lockstep with them, so the hook still fires. The
   worst case is a container that refuses to start, never corruption.
4. **Three kernels are installed** (`linux-cachyos-eac`, `linux-cachyos`,
   `linux-cachyos-lts`), each with a 620.85.02 module. The gate is keyed on
   the module reported by `native.driver_version()`; I did not review that
   function. After booting a different kernel, check `waydroid status` and
   re-run the setup if the container refuses to start.
5. **Hyprland compatibility is untested.** The project lists KDE Plasma 6,
   and issues #21 (GNOME: SurfaceFlinger aborts on the direct-subsurface
   path) and #29 (KWin repaint) are compositor-specific. No report for
   Hyprland was found. It stays **untested** until the §10 criteria are
   demonstrated on this host. If the window is black or freezes, the first
   suspect is `persist.waydroid.use_subsurface=true`; any change to it needs
   review first.
6. **A heavy Vulkan workload has failed on our driver version.** Issue #42
   (open, v0.4.0, driver 620.85.02, RTX 3060 Laptop): 3DMark Steel Nomad
   Light fails with `VK_ERROR_OUT_OF_DEVICE_MEMORY` after a Rust RM
   allocation error, while Wild Life Extreme works. If Standoff 2 uses
   Vulkan, it might hit the same path. Record the logcat and try
   `--native-gl` or the v0.3.0 fallback only after review.
7. **A performance-decay leak exists in Venus mode only.** Issue #14 (a Unity
   game decaying from 180 to under 60 FPS) is attributed to a Venus-mode Mesa
   leak. The default mode is not Venus. Keep Venus only as the last fallback,
   and run long captures to detect decay.
8. **ufw** may block Waydroid's DHCP/DNS (step I6, scoped rules only).
9. **Suspend.** The setup sets `suspend_action=none`. Your
   `NVreg_PreserveVideoMemoryAllocations=1` setting is unaffected.
10. **Boot-time service.** `waydroid-container.service` becomes enabled at
    boot (rollback R3 disables it again).
11. **The waydroid-nvidia vendor image lives under `/etc`.** In
    preinstalled-image mode it is placed in `/etc/waydroid-extra/images`,
    outside pacman's control. If the setup's vendor swap were ever
    interrupted, that folder could hold `system.img` without `vendor.img`.
    A later `waydroid init` would then ignore the folder and fall back to an
    OTA download. Never run `waydroid init` again without first re-checking
    that both images are present with approved hashes.

---

## 5. ARM translation

**Standoff 2 needs it.** The Play Store build 1.1.0 is arm64-v8a only
(APKPure listing; APKMirror shows the same ABI pattern for 0.3x builds). The
Android 13 image is x86_64 and contains no ARM translation; waydroid-nvidia
does not ship one either (issue #8, unanswered).

**Tool:** `casualsnek/waydroid_script` at commit
`4a50dabd97fcb632a608b1421105258862a5b994` (2026-11-14, GPL-3.0, Android 11
and 13 support). Reviewed files:

```
7e59304b8b94cf7a4a53eeb6c8758d833b4aea389def8f68161e69a01e2f0602  main.py
b0a5539e15a92e96968cb3af853d8a4357047094f6ac0f4c006b8b926e525a49  stuff/houdini.py
ec153b68c8e6a7413e28e8b6c0c6907257ffbbb5c8fe1661f78a85593be541c2  stuff/ndk.py
945b52c7be9339b1f8fff912f79d32aaa9d01ff84a1cc0356848c1b425069787  stuff/general.py
```

**Download behaviour** (verified by reading `stuff/general.py` and
`tools/helper.py` at the pinned commit):

- **Cache location.** `get_download_dir()` uses `$XDG_CACHE_HOME/waydroid-script/downloads`
  if `XDG_CACHE_HOME` is set. Otherwise it uses
  `/home/$SUDO_USER/.cache/waydroid-script/downloads`, which under `sudo` is
  your home. Whether sudo passes `XDG_CACHE_HOME` through depends on sudoers
  `env_keep`, which can't be read without root. I5 therefore **sets it
  explicitly**:
  `sudo env XDG_CACHE_HOME="$HOME/.cache" …`. Your own (non-root) shell
  expands `$HOME` before `sudo` runs, so the value passed to root is your
  home directory, and the cache always resolves to
  `$HOME/.cache/waydroid-script/downloads` of your user (for example
  `/home/<you>/.cache/waydroid-script/downloads`).
- **When it downloads.** `install()` always calls `download()`.
  `download()` always prints `Downloading <file> now to <path>`, even when
  nothing is downloaded. It reads the cached file and contacts the network
  **only if the file is missing or its MD5 differs** from the reviewed
  value (`37fe0899…` libhoudini, `0b2207c4…` libndk). On a mismatch it
  logs `md5 mismatches, redownloading now ....`; a real download shows a
  `tqdm` progress bar. Re-downloads use only the commit-pinned URL and loop
  until the MD5 matches.
- **What it extracts.** It extracts the cached file
  (`libhoudini.zip` / `libndktranslation.zip`) after that check, so the
  installed files come from the archive that passed it.
- **Why MD5 alone isn't enough.** MD5 is weak against deliberate collisions,
  so I5 checks the cached archive's **SHA-256 before and after** the run. A
  silent replacement would fail the after-check.
- **Extraction folder.** It extracts as root into **fixed** folders
  `/tmp/houdiniunpack` / `/tmp/libndkunpack`. A pre-existing folder could mix
  stale files into the copy, so I5 requires them to be absent first
  (verified absent today).

**What it changes:** it copies the files into
`/var/lib/waydroid/overlay/system/`, writes native-bridge properties to
`[properties]` in `waydroid.cfg`, then runs `waydroid upgrade -o` (offline;
data kept). It rewrites `waydroid.cfg` with Python's default
`configparser`, which **lowercases keys**; every key the NVIDIA setup writes
is already lowercase (checked in I5).

**Android 13 archives** (downloaded and checked on 2026-12-11; the MD5 matches
the script):

| Layer | Archive (pinned commit) | MD5 (script) | SHA-256 (recorded) |
|---|---|---|---|
| libhoudini (Intel) | `supremegamers/vendor_intel_proprietary_houdini/archive/2f8f088671182e17e67321e098e8411a3972a628.zip` (75 MB) | `37fe0899f1e4da7f9a724cca1c1ab1ea` | `2e82cdc88ddc4d418f7fb861aeebb7c49c83a91b97f57da10510b5e1146a4ed5` |
| libndk (Google) | `supremegamers/vendor_google_proprietary_ndk_translation-prebuilt/archive/68734c52556d3d7a6db34c603dd9276915c29f2f.zip` (18 MB) | `0b2207c490fcb400aa5c87fcf0d52d38` | `a142d1586c9eafb5edf62277110f2128bc03066179a6783bcaa33ee322e1cbd0` |

**Why libhoudini first:**

- It is the configuration reported working with this stack and our driver
  version (issue #42; different GPU).
- It is the translator family commercial game emulators use.

**Why libndk is still tested:**

- The Arch Wiki suggests libndk on AMD CPUs and notes that games may work on
  only one of the two layers. Both get tested, **one at a time**, and the
  faster working one is chosen by measurement.
- libhoudini builds carry an expiry date (waydroid_script commit `48dbfaf3`
  extended it to 2028-07-01), which is a long-term maintenance risk.

**Licensing:** both are proprietary binaries redistributed by third parties.
SUPRABBYS must never bundle or auto-download them; the user installs them.

Python dependencies (all pinned):

- `requests` and `tqdm` come from pacman (already installed).
- `InquirerPy` (imported at the top of `main.py`) and its dependencies are
  not in the Arch repos, so they go into a private virtualenv with
  hash-locked wheels (P5). No system Python packages are installed.

---

## 6. Standoff 2 requirements

| Item | Value | Status |
|---|---|---|
| Current version | 1.1.0 (Google Play page, 2026-12-11) | Verified (page data) |
| ABI | arm64-v8a only (newer builds split arm64-v8a / armeabi-v7a; no x86) | Sourced (APKPure, APKMirror history). **Confirmed in I8** with `pm dump` |
| Minimum Android | 7.1+ (APKPure; not shown on the Play page) | Sourced. Android 13 satisfies it |
| Size | ~2 GB | Sourced |
| In-game Target FPS options | 60/90/120 in guides (possibly 144) | Sourced. **Recorded in I8**, including whether the 165 Hz display changes them |
| Emulator / integrity policy | Developer does not support emulators; Play Integrity requirement unknown | Risk. Observe and record; **never spoof, hide or patch** |

**Source:** the Google Play Store on the GAPPS image (step I7), so the APK is
the developer-signed build delivered for the device ABI. Installing from
APKMirror split bundles (`adb install-multiple`) is the alternative if Play
refuses the device. Its signature must match Axlebolt's certificate.

**Anti-cheat boundary:** use none of waydroid_script's `magisk`,
`nodataperm` or `hidestatusbar` options, no property spoofing, no Play
Integrity workarounds, and no game-file changes. If the game refuses the
runtime, that is a G0 result, not a problem to work around.

**Account:** link the Standoff 2 account (Axlebolt or Google) before playing
on Waydroid. Use an account whose risk you accept, because emulator handling
is not officially documented.

---

## 7. Steps that can erase data

Today **there is no Waydroid data on this host**, so nothing can be lost
until Android is set up and used.

| Action | Erases | When it appears |
|---|---|---|
| `sudo rm -rf /var/lib/waydroid ~/.local/share/waydroid` | **All Android data, apps and Waydroid config** | Only rollback R4 |
| Android Settings → System → Reset → Erase all data | **All Android data** | Never part of this plan |
| Uninstalling Standoff 2 (`adb uninstall`, Play Store or Android settings) | The game's local data. Progress lives server-side once the account is linked | Avoid during G0 |
| `sudo rm -rf /var/lib/waydroid-nvidia` **before** `--restore-official-vendor` | The official vendor backup. Recover with a fresh copy of the approved vendor image from P6 (do **not** use `waydroid init -f`, which would download from OTA) | R3 order matters (restore first) |
| `sudo rm -rf /etc/waydroid-extra` | No app data, but Waydroid can no longer start, and a later `waydroid init` would download from OTA | Only R4 |
| `sudo waydroid init -f [-s GAPPS]` | No app data (project and Waydroid docs). Replaces images, **deactivates the NVIDIA vendor image** until setup is re-run, and **may download from OTA**, defeating the image pin | Not used in this plan; recovery only after review |
| `waydroid upgrade -o` (run by waydroid_script) | No app data | I5 |
| `main.py remove libhoudini` / `libndk` | No data. ARM apps stop launching until a translator is back | A/B switch, R1 |
| `pacman -R waydroid-nvidia-bin` / `pacman -U waydroid-…` | No data (`/var/lib/waydroid` is not package-owned) | R3 |

---

## 8. Procedure

Each step lists the command, the expected result and a **STOP** condition. If
any output differs from what is expected: stop, keep the terminal output and
report back. Do not improvise fixes.

### Phase P: preparation (every command `[user]`, nothing installed system-wide)

**P1. Pre-flight** (read-only)

```sh
cat /sys/module/nvidia_drm/parameters/modeset             # [user] Y
head -1 /proc/driver/nvidia/version                        # [user] ... Open Kernel Module ... 620.85.02 ...
pacman -Q waydroid nvidia-utils                            # [user] waydroid 1.6.3-1 / nvidia-utils 620.85.02-1
ls /var/lib/waydroid ~/.local/share/waydroid /etc/waydroid-extra /usr/share/waydroid-extra   # [user] all: No such file or directory
ls /var/cache/pacman/pkg/waydroid-1.6.3-1-any.pkg.tar.zst  # [user] exists
```

STOP if the driver version differs (re-check the support matrix) or any
Waydroid data or images now exist (back them up first).

**P2. Fetch, verify and inspect the pinned AUR package; build without root**

`makepkg` executes the PKGBUILD as bash, including `--verifysource`, which
evaluates the file's top level. So the PKGBUILD is inspected **before** any
`makepkg` call, and the code it runs from downloaded sources is inspected
before the build.

```sh
mkdir -p ~/Projects/g0 && cd ~/Projects/g0                                     # [user]
git clone https://aur.archlinux.org/waydroid-nvidia-bin.git                    # [user]
cd waydroid-nvidia-bin                                                         # [user]
git checkout --detach 846f6b164f9ce8f4d3f570e2d727bf4f15610e0f                 # [user]
git rev-parse HEAD                                                             # [user] 846f6b164f9ce8f4d3f570e2d727bf4f15610e0f
sha256sum -c <<'EOF'                                                           # [user]
e8846269c8d919b1ed73ece5550c0031f2095d72f7d69c60cf28ab5c9ed00b03  PKGBUILD
159de47f1053dcf50f8dbf1a54b0b48023fb1a82ef7565b73cc23ccc3fc66f0f  .SRCINFO
3c2baa9fccd224c596764bb829b7d4857fed5746e3ac2f5f50e91ae8c09fd21b  waydroid-nvidia-setup
0bb268044c08ef3bd3f51d575c89c40ad2ebb3d9647def0da50cc375474b2b00  waydroid-nvidia.install
EOF
# expected: four lines ending in ": OK"
```

STOP on any line that is not `OK`.

**P2a. Required inspection before any `makepkg` call** `[user]` (read with
`less`):

- `PKGBUILD`:
  - top-level code is only variable/array assignments; no command
    substitution or other commands run at source time;
  - the `source=()` URLs are only `github.com/Shiro836/waydroid-nvidia`
    (tag `v0.4.0` archive and release assets) and
    `github.com/waydroid/waydroid` at `a33a5c0b…`;
  - `sha256sums=()` matches §2.3;
  - `prepare()` only applies the two named patches, runs `cmp`, and
    extracts with `bsdtar`;
  - `package()` only installs into `$pkgdir` and calls
    `packaging/native/install-native.sh` (inspected in P2b).
- `waydroid-nvidia.install`: these scriptlets **run as root** under pacman
  (I1, upgrades, removal). Expect only `post_install`/`post_upgrade` messages,
  plus `pre_remove`, which runs `--restore-official-vendor` and removes the
  `source-native.conf` drop-in.
- `waydroid-nvidia-driver.hook` and `driver-update-note`: run **as root**
  after every NVIDIA package transaction. Expect a notice only.
- `waydroid-nvidia-setup`: the script run as root in I3. Compare it with the
  reviewed behaviour in §2.2.
- `.SRCINFO` agrees with the PKGBUILD (`pkgver = 0.4.0`, same sources and
  sums).

STOP on anything unexpected.

**P2b. Download and verify sources, then inspect the code they contain**

```sh
makepkg --verifysource      # [user] downloads all sources; each: "... Passed". No build, no sudo
makepkg --nobuild           # [user] extracts and runs prepare() (patches the waydroid tree). No sudo
```

Then inspect `[user]`:

- `src/waydroid-nvidia-0.4.0/packaging/native/install-native.sh`, which
  `package()` runs as your user into `$pkgdir` only;
- the two patches in `src/waydroid-nvidia-0.4.0/patches/waydroid/` and
  `src/waydroid-nvidia-0.4.0/waydroid/`;
- **for §2.4:**
  `src/waydroid-a33a5c0b31d89d6ce687381104b30aff4dd2d330/tools/actions/initializer.py`
  and `…/tools/helpers/images.py`. Required:
  - `setup_config()` still uses images in `/etc/waydroid-extra/images`
    (both `system.img` and `vendor.img`) and then sets
    `system_ota = vendor_ota = "None"`;
  - `init()` still calls `helpers.images.get()` **only** when `images_path`
    is not a preinstalled path.

STOP if either differs: the image pin then cannot be established and the
plan returns for review.

**P2c. Build** (only after P2a and P2b passed)

```sh
makepkg --noextract         # [user] builds from the inspected src/. All deps installed, so no sudo prompt
ls waydroid-nvidia-bin-0.4.0-1-x86_64.pkg.tar.zst      # [user]
sha256sum waydroid-nvidia-bin-0.4.0-1-x86_64.pkg.tar.zst > ../g0-package.sha256   # [user] record for I1
```

STOP if `makepkg` asks for sudo (that would mean a missing dependency) or
any step fails.

**P3. (Optional) Provenance check: not read-only, so skip unless you accept
the effects**

`gh attestation verify` needs a GitHub API token, and logging in changes
local configuration:

- `gh auth login` opens a browser/device-code OAuth flow. It stores a token
  with the scopes `gh` requests (by default `repo`, `read:org`, `gist`) in
  `~/.config/gh/hosts.yml` or your system keyring.
- It may offer to **configure git to use gh as a credential helper**, which
  writes to `~/.gitconfig`. Answer **No** if you want git unchanged.
- The token stays valid until you run `gh auth logout` (which removes it
  locally) or revoke it at github.com → Settings → Applications.
- `gh attestation verify` sends the files' digests to the GitHub API to fetch
  their attestations. The files themselves are not uploaded.

A lower-footprint option: create a **fine-grained personal access token
with read-only access to public repositories**, use it for a single command
via `GH_TOKEN` (not stored by `gh`), then delete it on GitHub:

```sh
cd ~/Projects/g0/waydroid-nvidia-bin                                         # [user]
read -rs GH_TOKEN && export GH_TOKEN                                         # [user] paste the token; not echoed
for f in waydroid-nvidia-{host,native}-x86_64-v0.4.0.tar.zst waydroid-nvidia-guest-{android-x86_64,prebuilts}-v0.4.0.tar.zst \
         waydroid-nvidia-vendor-x86_64-v0.4.0.zip waydroid-nvidia-vendor-ota-v0.4.0.json; do
  gh attestation verify "$f" --repo Shiro836/waydroid-nvidia || echo "FAILED: $f"   # [user]
done
unset GH_TOKEN                                                               # [user]
```

The expected result is "Verification succeeded" for each file. STOP on any
failure. `cosign` (no GitHub login) is not installed, and installing it is
out of scope. Skipping P3 leaves provenance unverified; the SHA-256
cross-check in §2.3 still applies.

**P4. OTA channel check** (informational only; it is no longer the pin)

```sh
for c in system/lineage/waydroid_x86_64/GAPPS vendor/waydroid_x86_64/MAINLINE; do      # [user]
  curl -fsS "https://ota.waydro.id/$c.json" | python3 -I -c 'import json,sys; e=json.load(sys.stdin)["response"][0]; print(e["filename"], e["id"])'
done
```

If newer entries appeared since 2026-12-11, record them for review. G0
still installs **only** the approved hashes (P6).

**P5. Prepare waydroid_script and the translation archives**

```sh
cd ~/Projects/g0                                                             # [user]
git clone https://github.com/casualsnek/waydroid_script.git                 # [user]
cd waydroid_script                                                           # [user]
git checkout --detach 4a50dabd97fcb632a608b1421105258862a5b994               # [user]
sha256sum -c <<'EOF'                                                         # [user]
7e59304b8b94cf7a4a53eeb6c8758d833b4aea389def8f68161e69a01e2f0602  main.py
b0a5539e15a92e96968cb3af853d8a4357047094f6ac0f4c006b8b926e525a49  stuff/houdini.py
ec153b68c8e6a7413e28e8b6c0c6907257ffbbb5c8fe1661f78a85593be541c2  stuff/ndk.py
945b52c7be9339b1f8fff912f79d32aaa9d01ff84a1cc0356848c1b425069787  stuff/general.py
EOF
python3 -m venv --system-site-packages venv                                  # [user]
cat > ../g0-requirements.txt <<'EOF'
InquirerPy==0.3.4 --hash=sha256:c65fdfbac1fa00e3ee4fb10679f4d3ed7a012abf4833910e63c295827fe2a7d4
pfzy==0.3.4 --hash=sha256:5f50d5b2b3207fa72e7ec0ef08372ef652685470974a107d0d4999fc5a903a96
prompt-toolkit==3.0.52 --hash=sha256:9aac639a3bbd33284347de5ad8d68ecc044b91a762dc39b7c21095fcd6a19955
wcwidth==0.2.14 --hash=sha256:a7bb560c8aee30f9957e5f9895805edd20602f2d7f720186dfd906e82b4982e1
EOF
venv/bin/pip install --no-deps --require-hashes --only-binary=:all: -r ../g0-requirements.txt   # [user]
venv/bin/python3 -c 'import InquirerPy, requests, tqdm; print("deps ok")'    # [user] deps ok

# Pre-seed the verified archives so the script never downloads them itself.
mkdir -p ~/.cache/waydroid-script/downloads && cd ~/.cache/waydroid-script/downloads   # [user]
curl -fL -o libhoudini.zip https://github.com/supremegamers/vendor_intel_proprietary_houdini/archive/2f8f088671182e17e67321e098e8411a3972a628.zip   # [user]
curl -fL -o libndktranslation.zip https://github.com/supremegamers/vendor_google_proprietary_ndk_translation-prebuilt/archive/68734c52556d3d7a6db34c603dd9276915c29f2f.zip   # [user]
cat > ~/Projects/g0/translation.sha256 <<'EOF'
2e82cdc88ddc4d418f7fb861aeebb7c49c83a91b97f57da10510b5e1146a4ed5  libhoudini.zip
a142d1586c9eafb5edf62277110f2128bc03066179a6783bcaa33ee322e1cbd0  libndktranslation.zip
EOF
sha256sum -c ~/Projects/g0/translation.sha256                                # [user] both: OK
md5sum libhoudini.zip libndktranslation.zip                                  # [user] 37fe0899… / 0b2207c4… (the script's values)
```

STOP on any hash failure.

**P6. Download and verify the approved Android images**

```sh
mkdir -p ~/Projects/g0/images && cd ~/Projects/g0/images                    # [user]
python3 -I - <<'EOF'                                                         # [user] select entries by approved id, not "newest"
import json, sys, urllib.request
approved = {
    "system/lineage/waydroid_x86_64/GAPPS": ("1d79df0b17ab8f79d66fd3b5f94500cc02f1abe149cf8caa391380092ede6e2a",
                                             "lineage-20.0-20260927-GAPPS-waydroid_x86_64-system.zip"),
    "vendor/waydroid_x86_64/MAINLINE": ("91663c337013145208b6c533d7e1fa2a915a9864ddc8fc56966f40cd759648ac",
                                        "lineage-20.0-20261022-MAINLINE-waydroid_x86_64-vendor.zip"),
}
ok = True
for channel, (digest, fname) in approved.items():
    entries = json.load(urllib.request.urlopen(f"https://ota.waydro.id/{channel}.json"))["response"]
    by_id = [e for e in entries if e["id"] == digest]
    by_name = [e for e in entries if e["filename"] == fname]
    print(f"{channel}: id matches={len(by_id)}, filename matches={len(by_name)}")
    if len(by_id) != 1 or len(by_name) != 1 or by_id[0] is not by_name[0]:
        print("STOP: not exactly one approved entry"); ok = False; continue
    print("  ", by_id[0]["filename"], by_id[0]["size"], by_id[0]["url"])
sys.exit(0 if ok else 1)
EOF
# expected: "id matches=1, filename matches=1" for both channels, exit status 0
curl -fL -o lineage-20.0-20260927-GAPPS-waydroid_x86_64-system.zip  '<system url printed above>'    # [user]
curl -fL -o lineage-20.0-20261022-MAINLINE-waydroid_x86_64-vendor.zip '<vendor url printed above>'   # [user]
sha256sum -c <<'EOF'                                                         # [user] both: OK
1d79df0b17ab8f79d66fd3b5f94500cc02f1abe149cf8caa391380092ede6e2a  lineage-20.0-20260927-GAPPS-waydroid_x86_64-system.zip
91663c337013145208b6c533d7e1fa2a915a9864ddc8fc56966f40cd759648ac  lineage-20.0-20261022-MAINLINE-waydroid_x86_64-vendor.zip
EOF
bsdtar -tf lineage-20.0-20260927-GAPPS-waydroid_x86_64-system.zip           # [user] exactly: system.img
bsdtar -tf lineage-20.0-20261022-MAINLINE-waydroid_x86_64-vendor.zip        # [user] exactly: vendor.img
bsdtar -xf lineage-20.0-20260927-GAPPS-waydroid_x86_64-system.zip system.img   # [user]
bsdtar -xf lineage-20.0-20261022-MAINLINE-waydroid_x86_64-vendor.zip vendor.img  # [user]
sha256sum system.img vendor.img > approved-images.sha256                     # [user] the image pins used in I3
cat approved-images.sha256
```

The URL comes from the channel, but the **SHA-256 is the pin**: a file with
any other content fails `sha256sum -c`. STOP unless, for each channel,
**exactly one** entry matches the approved SHA-256 **and exactly one** entry
matches the approved filename, and both are the same entry (the selection
prints `STOP` and exits non-zero otherwise; zero matches means the approved
image is no longer offered, more than one means the channel is ambiguous;
return for review in either case). Also STOP on any hash failure, or if a
zip contains anything besides the one image.

### Phase I: installation (approve each step; labels per command)

**I1. Install the package**

```sh
cd ~/Projects/g0/waydroid-nvidia-bin                                         # [user]
sha256sum -c ../g0-package.sha256                                            # [user] OK (the package built in P2c)
sudo pacman -U waydroid-nvidia-bin-0.4.0-1-x86_64.pkg.tar.zst                # [root]
pacman -Q waydroid-nvidia-bin                                                # [user] waydroid-nvidia-bin 0.4.0-1
```

Expected during `pacman -U`:
`:: waydroid-nvidia-bin-0.4.0-1 and waydroid-1.6.3-1 are in conflict. Remove waydroid? [y/N]`
→ answer `y`. This is followed by the post-install message "waydroid-nvidia:
next steps …".

**I2. Re-verify the approved images** (immediately before I3)

```sh
cd ~/Projects/g0/images && sha256sum -c approved-images.sha256               # [user] system.img: OK, vendor.img: OK
ls -ld /tmp/houdiniunpack /tmp/libndkunpack 2>&1                             # [user] both: No such file or directory (needed in I5)
```

**I3. Initialize from the approved images, then gate**

```sh
sudo install -d -m 0755 /etc/waydroid-extra/images                          # [root]
sudo install -m 0644 ~/Projects/g0/images/system.img ~/Projects/g0/images/vendor.img /etc/waydroid-extra/images/   # [root]
(cd /etc/waydroid-extra/images && sha256sum -c ~/Projects/g0/images/approved-images.sha256)   # [user] both: OK
sudo waydroid init                                                          # [root] (I3a)
grep -E '^(images_path|system_ota|vendor_ota) ' /var/lib/waydroid/waydroid.cfg   # [user]
#   images_path = /etc/waydroid-extra/images
#   system_ota = None
#   vendor_ota = None
```

STOP if `waydroid init` prints any download or "Validating system image"
line (those come only from the OTA path), or if the three values differ.
**The image pin is established only when these checks pass.**

In preinstalled-image mode the NVIDIA settings may be absent from the cfg at
this point: the patched `setup_config()` returns at its preinstalled branch
(`initializer.py` line 75, inspected in P2b) **before** the waydroid-nvidia
hook (`nvidia_native.init_defaults`, line 121) that writes them on an OTA init.
The setup then falls back to its default (`waydroid-nvidia-setup` line 297).
Check the actual cfg before and after:

```sh
grep -E '^nvidia_' /var/lib/waydroid/waydroid.cfg                           # [user] (I3b) expected: no output
sudo waydroid-nvidia-setup                                                  # [root] (I3c) NO -s: the images are already chosen
grep -E '^nvidia_(driver_mode|native_gl) ' /var/lib/waydroid/waydroid.cfg   # [user] (I3d) record both values as written
```

Expected:
- **no** `waydroid init` line (cfg exists);
- `nvidia-drm.modeset: Y`;
- `no nvidia_driver_mode in the cfg: using the default nvidia-prolapse`,
  followed by a line `nvidia_driver_mode = nvidia-prolapse, nvidia_native_gl = <value> (activated below)`.
  Record `<value>` as printed. It is the setup's choice, not yet proof of
  what the cfg holds;
- the gate runs for a few minutes and passes;
- I3d shows `nvidia_driver_mode = nvidia-prolapse` and an explicit
  `nvidia_native_gl` line. GLES via ANGLE (`nvidia_native_gl = off`) counts
  as confirmed **only if I3d shows exactly that line**;
- the output ends with "Official vendor image and stock configuration back:
  sudo waydroid-nvidia-setup --restore-official-vendor".

```sh
(cd /etc/waydroid-extra/images && sha256sum system.img)                     # [user] still equals approved-images.sha256
sudo sha256sum /var/lib/waydroid-nvidia/vendor-image/official/vendor.img     # [root] equals the approved vendor.img (dir is mode 0700)
```

The absent-setting fallback is expected **only** if the actual behaviour
matches the inspected code. STOP if:

- I3b prints any `nvidia_` key;
- the setup does not print the default-mode line;
- I3d does not show `nvidia_driver_mode = nvidia-prolapse`;
- I3d shows no `nvidia_native_gl` line, or a value other than the one the
  setup printed.

STOP on any `waydroid-nvidia-setup:` error. A failing gate names a log in
`/var/lib/waydroid-nvidia/gate-*`: keep it, and do **not** switch to
`--mode venus` or `glibc-shim`, run `waydroid init -f`, or use `-s` without
review. Passing the gate is the first RTX 5060 evidence for this stack;
record it.

**I4. First boot**

```sh
waydroid session start &                                                    # [user] (or: suprabbys start)
waydroid show-full-ui                                                       # [user]
sudo waydroid shell dumpsys SurfaceFlinger | grep GLES                      # [root]
sudo python3 /usr/lib/waydroid-nvidia/native/packaging/native/vendor_image.py status   # [root]
```

Expected:
- the Android UI appears in a Hyprland window;
- the `GLES:` line names the **NVIDIA GeForce RTX 5060**, most likely inside
  an ANGLE string;
- the status command reports PASS for every check.

STOP on a black or frozen window (§4, item 5), or if the GLES line names
SwiftShader or llvmpipe. A visible UI here is only the first Hyprland
data point, not "compatible" (§10).

**I5. ARM translation: libhoudini**

```sh
waydroid session stop                                                       # [user]
cd ~/.cache/waydroid-script/downloads && sha256sum -c ~/Projects/g0/translation.sha256   # [user] both: OK (pre-run)
ls -ld /tmp/houdiniunpack 2>&1                                              # [user] No such file or directory
cd ~/Projects/g0/waydroid_script                                            # [user]
sudo env XDG_CACHE_HOME="$HOME/.cache" venv/bin/python3 main.py -a 13 install libhoudini   # [root]
cd ~/.cache/waydroid-script/downloads && sha256sum -c ~/Projects/g0/translation.sha256   # [user] both: OK (post-run: unchanged)
grep -E 'native\.bridge|abilist' /var/lib/waydroid/waydroid.cfg             # [user]
grep -E '^(drm_device|nvidia_driver_mode|suspend_action|images_path|system_ota) ' /var/lib/waydroid/waydroid.cfg   # [user] all still present and unchanged
waydroid session start &                                                    # [user]
sudo waydroid shell getprop ro.product.cpu.abilist                          # [root] x86_64,x86,arm64-v8a,armeabi-v7a,armeabi
sudo waydroid shell getprop ro.dalvik.vm.native.bridge                      # [root] libhoudini.so
sudo waydroid shell dumpsys SurfaceFlinger | grep GLES                      # [root] still NVIDIA
```

The script's `Downloading libhoudini.zip now to /home/<you>/.cache/waydroid-script/downloads/libhoudini.zip`
line is printed **even without a download** (§5). STOP if:

- the path in that line is not under your own `$HOME/.cache/` (check with `echo "$HOME/.cache/"` as your user, not root);
- `md5 mismatches, redownloading` or a download progress bar appears;
- the post-run SHA-256 check fails;
- the NVIDIA keys changed or disappeared;
- the container refuses to start. In that case run
  `sudo waydroid-nvidia-setup` `[root]` once; it is idempotent and reports
  "already gated".

**I6. Network (only if Android has no network).** With ufw active, allow
only Waydroid's interface:

```sh
sudo ufw allow in on waydroid0 to any port 67 proto udp    # [root] DHCP
sudo ufw allow in on waydroid0 to any port 53              # [root] DNS
sudo ufw route allow in on waydroid0                       # [root] forwarding from the container only
```

This replaces the broader `ufw default allow FORWARD` advice found online.

**I7. Google Play and the game** (no root except where marked)

- Optional: register the device for Play. Running
  `sudo venv/bin/python3 main.py -a 13 certified` `[root]` (inside
  `~/Projects/g0/waydroid_script`) prints an Android ID, which you register
  at google.com/android/uncertified with your Google account `[user]`. This
  is your decision, because it sends that ID to Google.
- `[user]` Sign in to the Play Store, install **Standoff 2**, and link the
  game account before playing.

**I8. Evidence collection** (no game or system modification)

```sh
cd ~/Projects/SUPRABBYS                                                     # [user]
cargo run -q -- status                                                      # [user] re-check parser vs the patched Waydroid
adb connect <Container IP from status>:5555                                 # [user]
cargo run -q -- validate                                                    # [user] levels 1-3
adb shell pm dump com.axlebolt.standoff2 | grep -E 'primaryCpuAbi|versionName'   # [user]
#   primaryCpuAbi=arm64-v8a   versionName=1.1.0   <- confirms the ABI and translation path
adb shell dumpsys SurfaceFlinger --list                                     # [user] find the game layer (SurfaceView[...])
```

In the game `[user]`, record the full **Target FPS option list** (does 165 Hz
change it?) and the graphics API if it is shown. Play a full match.

```sh
cargo run -q -- bench capture '<game layer>' 120 --target-fps 120 --package com.axlebolt.standoff2   # [user]
cargo run -q -- validate --interactive                                     # [user] level 4, operator-reported
```

Save raw `dumpsys SurfaceFlinger --latency '<layer>'` output `[user]` as real
test fixtures (stripped of personal data), replacing the hand-written ones
from M1. Then repeat I5 through I8 with **libndk** instead, with the same
pre-run and post-run checks and `/tmp/libndkunpack` absent:

```sh
waydroid session stop                                                       # [user]
sudo env XDG_CACHE_HOME="$HOME/.cache" venv/bin/python3 main.py -a 13 remove libhoudini   # [root]
sudo env XDG_CACHE_HOME="$HOME/.cache" venv/bin/python3 main.py -a 13 install libndk      # [root]
```

---

## 9. Rollback

Pick the smallest level that solves the problem.

| Level | Returns to | Commands |
|---|---|---|
| **R1** Translation off | Android without ARM support (data kept) | `waydroid session stop` `[user]`; `cd ~/Projects/g0/waydroid_script && sudo env XDG_CACHE_HOME="$HOME/.cache" venv/bin/python3 main.py -a 13 remove libhoudini` `[root]` (or `libndk`) |
| **R2** Stock vendor image | Official vendor image (the approved one) and stock cfg (data kept; no NVIDIA acceleration) | `waydroid session stop` `[user]`; `sudo waydroid-nvidia-setup --restore-official-vendor` `[root]` |
| **R3** Stock Waydroid package | `extra/waydroid 1.6.3-1`, the exact build installed today (data kept) | see below |
| **R4** Pre-G0 state | Waydroid installed but never initialized (**destroys all Android data**) | R3, then see below |

R3:

```sh
waydroid session stop                              # [user]
sudo systemctl stop waydroid-container.service     # [root]
sudo pacman -R waydroid-nvidia-bin                 # [root] pre_remove restores the official vendor image into /etc/waydroid-extra/images and removes the drop-in
(cd /etc/waydroid-extra/images && sha256sum -c ~/Projects/g0/images/approved-images.sha256)   # [user] both OK: stock images back in place
sudo pacman -U /var/cache/pacman/pkg/waydroid-1.6.3-1-any.pkg.tar.zst   # [root]
sudo systemctl disable waydroid-container.service  # [root] it was disabled before G0
sudo udevadm control --reload                      # [root]
sudo rm -rf /var/lib/waydroid-nvidia               # [root] only after the hash check above passed
```

R4 (irreversible, so confirm a backup first):

```sh
sudo rm -rf /var/lib/waydroid /etc/waydroid-extra  # [root]
rm -rf ~/.local/share/waydroid                     # [user] (owned by you; use sudo only if rm reports permission denied)
rm -f ~/.local/share/applications/waydroid.*.desktop   # [user]
sudo ufw delete allow in on waydroid0 to any port 67 proto udp   # [root] only if I6 ran
sudo ufw delete allow in on waydroid0 to any port 53             # [root]
sudo ufw route delete allow in on waydroid0                      # [root]
rm -rf ~/Projects/g0 ~/.cache/waydroid-script      # [user]
gh auth logout                                     # [user] only if P3 used `gh auth login`
```

---

## 10. What G0 decides (hardware results only)

- **RTX 5060 support:** the gate passes on this card (I3c) and Android
  reports the NVIDIA renderer, level 3 (`suprabbys validate`, I8). Until
  then, RTX 5060 support is inferred only from RTX 5060 Ti / RTX 50 family
  reports.
- **Hyprland compatibility** stays **untested** until all of these are
  demonstrated on Hyprland 0.57.2:
  - the Android UI and the game render without black or frozen frames;
  - window resize, focus changes and mouse/keyboard input reach Android;
  - one full match plus a 30-minute session run without a display stall,
    SurfaceFlinger restart or compositor error. Record
    `sudo waydroid logcat -d` `[root]` and `journalctl --user -b` `[user]`.
- **Standoff 2:** installs (`primaryCpuAbi=arm64-v8a`), launches and plays a
  match under libhoudini and under libndk.
- **Target FPS options:** the in-game list, and whether 165 Hz changes it.
- **Frame times:** a first capture with p50/p95/p99, labelled UNVERIFIED
  until the SurfaceFlinger source is cross-checked.
- **Long-session stability:** watch for issue #14-style decay.

If Standoff 2 cannot reach level 4 on either translator, the fallback
(per the Phase 1 proposal) is a separate review of the Android Emulator
path, not workarounds on this one.

## Sources

- waydroid-nvidia: [README at v0.4.0](https://github.com/Shiro836/waydroid-nvidia/blob/08dbccf378d0a24e6e56dc9d406a87c39c6e38c3/README.md), [install-manual](https://github.com/Shiro836/waydroid-nvidia/blob/08dbccf378d0a24e6e56dc9d406a87c39c6e38c3/docs/install-manual.md), [troubleshooting](https://github.com/Shiro836/waydroid-nvidia/blob/08dbccf378d0a24e6e56dc9d406a87c39c6e38c3/docs/troubleshooting.md), [v0.4.0](https://github.com/Shiro836/waydroid-nvidia/releases/tag/v0.4.0), [v0.3.0](https://github.com/Shiro836/waydroid-nvidia/releases/tag/v0.3.0), issues [#8](https://github.com/Shiro836/waydroid-nvidia/issues/8), [#14](https://github.com/Shiro836/waydroid-nvidia/issues/14), [#21](https://github.com/Shiro836/waydroid-nvidia/issues/21), [#41](https://github.com/Shiro836/waydroid-nvidia/issues/41), [#42](https://github.com/Shiro836/waydroid-nvidia/issues/42)
- [AUR waydroid-nvidia-bin](https://aur.archlinux.org/packages/waydroid-nvidia-bin) ([commit 846f6b16](https://aur.archlinux.org/cgit/aur.git/commit/?h=waydroid-nvidia-bin&id=846f6b164f9ce8f4d3f570e2d727bf4f15610e0f))
- [waydroid_script at 4a50dabd](https://github.com/casualsnek/waydroid_script/tree/4a50dabd97fcb632a608b1421105258862a5b994)
- Waydroid 1.6.3 source as installed on this host: `/usr/lib/waydroid/tools/actions/initializer.py` (`setup_config`, `init`), `/usr/lib/waydroid/tools/helpers/images.py` (`get`), `/usr/lib/waydroid/tools/config/__init__.py` (`preinstalled_images_paths`)
- Waydroid OTA channels: `https://ota.waydro.id/system/lineage/waydroid_x86_64/GAPPS.json`, `https://ota.waydro.id/vendor/waydroid_x86_64/MAINLINE.json`
- [Arch Wiki: Waydroid](https://wiki.archlinux.org/title/Waydroid)
- Standoff 2: [Google Play](https://play.google.com/store/apps/details?id=com.axlebolt.standoff2), [APKPure 1.1.0](https://apkpure.com/standoff-2-app/com.axlebolt.standoff2/download), [APKMirror history](https://www.apkmirror.com/apk/axlebolt/standoff-2/)
