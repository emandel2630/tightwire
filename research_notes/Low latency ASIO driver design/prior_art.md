# Prior art: ASIO4ALL v2 and alternative universal ASIO drivers (state as of 24 Dec 2026)

Evidence labels used below: **[Official]** = vendor/maintainer documentation, code or statement. **[User]** = forum, comment or issue report, not independently verified. **[Self-reported measurement]** = numbers a project published about itself. Quotes from ASIO4ALL release-page comments signed "admin" / "Michael Tippach" are treated as developer statements.

**Read first: most web material on ASIO4ALL describes 2.14-2.16. The 2026 releases (2.17-2.22) removed Hardware Buffer, Kernel Buffers and Force-16-bit, replaced "Allow Pull Mode", and added clock measurement, hot-unplug recovery and native ARM64. The target to beat is 2.22, not 2.15.**

## 1. ASIO4ALL v2 architecture, options, latest version

### Takeaway
ASIO4ALL is a closed-source, user-mode in-process COM ASIO DLL that opens WDM/KS pins directly and bypasses audiodg. The latest version is 2.22 (23 July 2026). Its buffering changes at about 10 ms and 4 ms ASIO buffer duration, and it adds almost a full driver packet of delay whenever the ASIO size does not equal the WaveRT packet size.

### Cited Findings

**Version and platform**
- [Official] Latest is 2.22, released 23 July 2026, minimum OS Windows 10 — [Download page](https://asio4all.org/about/download-asio4all/)
- [Official] 2026 cadence: 2.17 (4 Mar), 2.18 (28 Mar), 2.19 (19 Apr), 2.20 (27 Apr), 2.21 (10 Jun), 2.22 (23 Jul) — [Version history](https://asio4all.org/about/version-history/). Earlier: 2.14 in May 2017, and 2.15 betas during 2021 — [Version history, page 2](https://asio4all.org/category/version-history/page/2/)
- [Official] 2.22 adds native ARM64 and ARM64EC, "improve[s] audio drop out prevention in certain edge cases", and fixes COM refcounting. Known issue: native ARM64 apps share one global config — [2.22](https://asio4all.org/version-2-22/)

**Structure**
- [Official] ASIO is exposed as a COM in-process server. A private COM interface (IA4APRIVATE, v2.9+) exposes the object model Device > Interface (KS filter) > Pin, with per-pin max channels, bits and sample-rate range, and an "instance available" flag — [Private API](https://asio4all.org/about/developer-resources/private-api-v2-0/)
- [Official] It is not a hardware driver and never appears in Device Manager. It sits on the existing driver, e.g. in-box usbaudio.sys — [developer comment](https://asio4all.org/troubleshooting-sst-issues/)
- [Official] It does not need the Windows audio engine; the manual even suggests killing audiodg.exe if a device is stuck — [Troubleshooting](https://asio4all.org/troubleshooting/)
- [Official] ASIO-side sample format is always Int32LSB, regardless of WDM bit depth. The device runs at the highest available depth — [Registry settings](https://asio4all.org/about/developer-resources/user-registry-settings/)
- [Official] Settings are stored per user and per host executable (HKCU, keyed by hashes of exe path, PnP ID and interface path) — [Registry settings](https://asio4all.org/about/developer-resources/user-registry-settings/)

**WaveRT / WaveCyclic / WavePci**
- [Official] WaveRT had two methods. "Push" (polling) was the default because it is "the most compatible". "Pull" (event) was opt-in, and WDM drivers may refuse event-mode buffers for small sizes or sizes that are not multiples of 32, in which case it silently fell back to polling — [Allow Pull Mode (obsolete)](https://asio4all.org/allow-pull-mode-wavert/)
- [Official] Since 2.17 this is "Alternative Buffer Synchronization". ASIO4ALL picks the "most suitable" scheme per device and the option selects another. The manual says the WaveRT ecosystem is now "more complex" than pull versus polling — [Manual](https://asio4all.org/alternative-buffer-synchronization/)
- [Official] WaveRT *packet mode* is in use: 2.20 fixed "WaveRT packet mode output latency calculation" — [2.20](https://asio4all.org/version-2-20/)
- [Official] 2.18 stopped ignoring the position register on "plain Azalia" WaveRT devices that report accuracy 0 — [2.18](https://asio4all.org/version-2-18/)
- [Official] Hardware Buffer worked only with WavePCI miniports; on unsupported devices it added "a couple hundred milliseconds". Removed in 2.17 — [Hardware Buffer (obsolete)](https://asio4all.org/hardware-buffer-on-off/)
- [Official] Kernel Buffers: the queue was 2, 3 or 4 KS buffers, each extra one adding one buffer of output latency. Removed in 2.17 as unnecessary on modern PCs — [Kernel Buffers (obsolete)](https://asio4all.org/kernel-buffers-buffer-offset/), [registry values](https://asio4all.org/about/developer-resources/user-registry-settings/)
  - [User] One user objected that some virtual audio devices need 3-4 buffers at low latency — [2.17 comments](https://asio4all.org/version-2-17/)
- [Official] WaveCyclic was still described as "next on the list" for improvement in May 2026 — [2.19 comments](https://asio4all.org/version-2-19/); 2.21 then improved USB Audio Class 1 stability and round-trip latency, especially at 44.1 kHz — [2.21](https://asio4all.org/version-2-21/)

**Buffering: the most design-relevant facts**
- [Official] Default ASIO buffer is 512 samples. At **>= 10 ms** "internal processing is running a fail safe buffering scheme"; **below 4 ms** processing is "even more tight". "Overall latency is not a linear function of the ASIO buffer size" — [ASIO Buffer Size](https://asio4all.org/asio-buffer-size/)
- [Official] Below 4 ms the internal scheme aims "for lowest latency vs. anything else" — [developer comment, 2.17](https://asio4all.org/version-2-17/)
- [Official] If ASIO size **exactly equals the driver packet size, no additional buffering is needed**. If not, "we have to add a full packet size to the ASIO buffer duration (minus 1 sample, in theory)", and the input case differs — [developer comment, 2.19](https://asio4all.org/version-2-19/)
- [Official] On one AMD + Realtek "with HAP" system the driver reported MIN block 256 and MAX 96000 samples, but 512 was the smallest packet that worked — [2.19 comments](https://asio4all.org/version-2-19/). 2.20 shipped a workaround defaulting to 512 — [2.20](https://asio4all.org/version-2-20/)
- [Official] Buffer Offset (historic): clearance in ms between ASIO4ALL's access point and the estimated hardware cursor; last documented default was 1 ms — [Pull Mode page](https://asio4all.org/allow-pull-mode-wavert/). Now it shifts the cursor in the WaveRT circular buffer and should stay at its default — [Buffer Offset](https://asio4all.org/buffer-offset/)
- [Official] With several devices active, the largest per-device buffer size is returned as preferred — [Registry settings](https://asio4all.org/about/developer-resources/user-registry-settings/)

**Latency compensation**
- [Official] ASIO4ALL "can only guess the actual latencies involved". The sliders only change what ASIOGetLatencies returns and do not affect the audio path — [Latency Compensation](https://asio4all.org/latency-compensation/), [Registry settings](https://asio4all.org/about/developer-resources/user-registry-settings/)
- [Official] In multi-device setups the largest value is used for all, so placement is inaccurate for some devices — [Latency Compensation](https://asio4all.org/latency-compensation/)

**Resampling, threading, power**
- [Official] Real-time 44.1<->48 kHz resampling runs automatically if the device lacks 44.1 kHz; "Always Resample" forces it even when native 44.1 is claimed — [Always Resample](https://asio4all.org/always-resample-44-1-48-khz/)
- [Official] Low Power Mode (default on) controls how the main audio thread spends idle time — [Low Power Mode](https://asio4all.org/low-power-mode/). With it off, high CPU readings come from the audio thread not letting the OS enter lower power states — [developer comment, 2.17](https://asio4all.org/version-2-17/)
- [Official] Drop-out detection exists and triggers an *internal restart*, turning the tray icon red — [developer comment, 2.17](https://asio4all.org/version-2-17/)
- [Official] The older watchdog that paused and restarted audio when the thread used 100% CPU is unsupported from 2026 — [Registry settings](https://asio4all.org/about/developer-resources/user-registry-settings/)

### Inferences
- The one-packet penalty is the clearest place to beat ASIO4ALL. Query the driver's real packet constraints, advertise only ASIO sizes that map 1:1 to packets, and show the penalty for any other size. Worked example: a 480-sample packet at 48 kHz with a mismatched ASIO size costs up to about 10 ms extra.
- Always validate advertised packet sizes by streaming them; the Realtek/HAP case shows reported minimums can be wrong.
- With Low Power Mode off, the audio thread appears to spin or poll. An event/packet-driven design with MMCSS could match its latency at lower CPU cost. That is a hypothesis to measure.
- Drop the legacy WavePci path. Keep WaveCyclic/packet support, because usbaudio.sys (UAC1) devices are a common reason people use ASIO4ALL.

### Gaps
- Internal thread priority, MMCSS use, resampler algorithm and quality, and exact ring-buffer size are not publicly documented (closed source).
- **No official min/max ASIO buffer range was found.** The commonly quoted "64-2048 samples" could not be confirmed. A project did run it at 64 frames (section 4), and the developer called 64 a future goal for one problem machine — [2.19 comments](https://asio4all.org/version-2-19/).
- I could not retrieve the 2.15 or 2.16 changelogs from an official page. One user dates 2.16 to June 2024 — [User comment](https://asio4all.org/version-2-19/).
- No licence text was reviewed beyond the FAQ statement that it is free for end users, including commercial use — [FAQ](https://asio4all.org/help/frequently-asked-questions/).

## 2. Documented complaints and weaknesses

### Takeaway
Confirmed structural weaknesses in 2.22-era documentation are exclusive access, no clock-drift correction, guessed latency, one shared latency value for aggregates, and restart-based recovery. Regressions across the 2026 releases are widely reported but anecdotal.

### Cited Findings

**Exclusive access**
- [Official] Other apps cannot play while it is active, "by design" — [Troubleshooting](https://asio4all.org/troubleshooting/)
- [Official] 2.20 added right-click tray "pause", which releases the device; the developer says this "does not make ASIO4ALL multi-client" — [2.20](https://asio4all.org/version-2-20/)
- [Official] A browser tab that played video can hold the device even after stopping, giving "Unavailable" or "Beyond Logic" — [Troubleshooting](https://asio4all.org/troubleshooting/)

**Aggregation and clock drift**
- [Official] Multi-device setups require a common clock source. The manual cites consumer clocks at +/-50-100 ppm; 100 ppm is 360 ms per hour — [Device aggregation](https://asio4all.org/device-aggregation/)
- [Official] Drift correction was "not yet implemented" on 19 Apr 2026 — [developer comment, 2.19](https://asio4all.org/version-2-19/); the manual says "coming up soon" — [Device aggregation](https://asio4all.org/device-aggregation/). None of the 2.20, 2.21 or 2.22 changelogs list it — [2.20](https://asio4all.org/version-2-20/), [2.21](https://asio4all.org/version-2-21/), [2.22](https://asio4all.org/version-2-22/)
- [Official] Since 2.18 it measures each device's real rate against the system clock; a useful reading takes 5-10 minutes — [2.18](https://asio4all.org/version-2-18/). Developer example: a UMC202HD off by 7 Hz (~160 ppm) while a Scarlett tracked the system clock — [Device aggregation](https://asio4all.org/device-aggregation/)
- [Official] Mixing WaveCyclic output with polled WaveRT input distorted input until fixed in 2.19 — [2.19](https://asio4all.org/version-2-19/). [User] The reverse combination was reported still broken — [same page](https://asio4all.org/version-2-19/)

**Hotplug**
- [Official] Before 2.18, surprise removal of a USB device could crash it; 2.18 attempts reconnect and resume — [2.18](https://asio4all.org/version-2-18/)
- [Official] The manual still recommends restarting the host after device changes, because channel counts and names change — [Troubleshooting](https://asio4all.org/troubleshooting/)
- [User] In 2.18, changing the selected device could cause an endless start/stop loop — [2.18 comments](https://asio4all.org/version-2-18/). [Official] 2.19 fixed a sporadic host reset loop — [2.19](https://asio4all.org/version-2-19/)

**Windows 11, dropouts and regressions**
- [User] Windows 11 25H2 + Realtek (AMD): 2.19 final needed 768 samples, where 2.16 and a 2.19 test build ran at 512 — [2.19 comments](https://asio4all.org/version-2-19/)
- [User] PCM2902 USB guitar interface: progressive crackle after 3-5 minutes that cleared when the control panel was opened (input on USB, output on Realtek, i.e. two clocks) — [2.19 comments](https://asio4all.org/version-2-19/)
- [User] Hosts reported failing after upgrades: Cubase 5, Adobe Premiere and Audition with 2.20 — [2.20 comments](https://asio4all.org/version-2-20/). [Official] Early 2.20 downloads had a crash bug fixed in 2.20.1 — [2.20](https://asio4all.org/version-2-20/)
- [User] Crackling recordings on a Snapdragon Surface Pro with 2.22 — [2.22 comments](https://asio4all.org/version-2-22/)
- [Official] The manual blames laptop presence-detection software for DPC spikes and calls it the "#1 cause of dropouts" (developer's claim, no data given) — [Introduction](https://asio4all.org/introduction/)

**Latency reporting**
- [Official] The developer stresses that a DAW's latency figure is only what the driver reports — [2.19 comments](https://asio4all.org/version-2-19/). 2.17, 2.18 and 2.20 all changed latency reporting, so figures are not comparable across versions — [2.17](https://asio4all.org/version-2-17/), [2.18](https://asio4all.org/version-2-18/), [2.20](https://asio4all.org/version-2-20/)
- [User] An Audient iD14 user saw "3 ms" on 2.16 and "13 ms" later; these were DAW-displayed, not measured — [2.19 comments](https://asio4all.org/version-2-19/)

**UI, host control and distribution**
- [Official] The developer considers host-set buffer sizes "confusing and error prone"; 2.20 restored the override for Studio One — [2.19 comments](https://asio4all.org/version-2-19/), [2.20](https://asio4all.org/version-2-20/)
- [User] Complaints about an ad-heavy download page, including a user shown a card-payment page (the developer blamed an ad) — [2.20 comments](https://asio4all.org/version-2-20/)
- [Official, FlexASIO] Hosts such as Ableton and Pro Tools appear to initialise several ASIO drivers in parallel, which race for exclusive devices — [FlexASIO FAQ](https://github.com/dechamps/FlexASIO/blob/master/FAQ.md)

### Inferences
- Per-device adaptive resampling with one unresampled master would be a clear win, as ASIO4ALL has announced but not shipped it.
- Do not acquire the device in ASIOInit; defer to createBuffers or start, so host scans do not cause races.
- Per-stream recovery (re-prime one pin) should beat ASIO4ALL's internal restart. Measure "gap length after xrun" as well as xrun count.

### Gaps
- No controlled dropout-rate study of ASIO4ALL exists that I could find. All dropout reports are anecdotal.

## 3. Alternatives: architecture, licence, latency reached, limitations

### Takeaway
Open-source alternatives are nearly all WASAPI wrappers; almost none are a mature direct-KS driver. Microsoft's open-source (MIT) UAC2 + ASIO driver is the main strategic competitor. It covers only USB Audio Class 2 and, per its README, had no public release as of 24 Dec 2026.

### Cited Findings

#### Summary table

| Project | Path to hardware | Licence | Latest | Drift correction |
|---|---|---|---|---|
| ASIO4ALL | Direct KS | Closed, free | 2.22, Jul 2026 | No (announced) |
| FlexASIO | PortAudio: WASAPI/KS/DS/MME | MIT-style text (own code; ASIO SDK separate) | 1.10b, Jun 2024 | No |
| KoordASIO | FlexASIO fork, WASAPI | MIT-style text (own code; ASIO SDK separate) | 2.3.1, Sep 2026 | Not documented |
| ASIO2WASAPI | WASAPI | GPL-2.0 | 1.3.0, Oct 2026 | Not documented |
| Microsoft UAC2/ASIO | Own kernel ACX driver | MIT | No public release | No; needs a common clock |
| SAR | Kernel WaveRT virtual endpoints + another ASIO driver | GPL-3.0; kernel driver MIT | 0.13.2, Jan 2021 | Avoided by syncing to hardware |
| WineASIO | JACK on Linux | GPL-2.0 per GitHub | 1.3.0, Jul 2025 | n/a |
| WireASIO | WASAPI | MIT | 2026 | Yes |

Sources: [FlexASIO releases](https://github.com/dechamps/FlexASIO/releases), [KoordASIO releases](https://github.com/kormix-io/KoordASIO/releases), [ASIO2WASAPI](https://github.com/levmin/ASIO2WASAPI), [Microsoft repo](https://github.com/microsoft/low-latency-audio), [SAR](https://github.com/eiz/SynchronousAudioRouter), [WineASIO](https://github.com/wineasio/wineasio), [WireASIO](https://github.com/M4ndril/WireASIO); FlexASIO and ASIO4ALL drift rows are sourced elsewhere in these notes.

#### FlexASIO: the most useful documentation
- [Official] A "mere wrapper" over PortAudio, whose limitations it inherits — [FAQ](https://github.com/dechamps/FlexASIO/blob/master/FAQ.md)
- [Official] **Defaults are not low latency**: DirectSound backend, 20 ms preferred buffer (1 ms min, 1 s max), suggested latency of 3x the ASIO buffer, and nothing under 32 samples advertised because it confuses some apps. DirectSound input has an effective ~31.25 ms minimum — [CONFIGURATION](https://github.com/dechamps/FlexASIO/blob/master/CONFIGURATION.md), [BACKENDS](https://github.com/dechamps/FlexASIO/blob/master/BACKENDS.md)
- [Official] Suggested low-latency start: WASAPI exclusive both ways, 480 samples, `suggestedLatencySeconds = 0.0` — [CONFIGURATION](https://github.com/dechamps/FlexASIO/blob/master/CONFIGURATION.md)
- [Official] The shared engine has an observed 10 ms internal buffer, so only exclusive WASAPI and KS go below 10 ms actual. Single-digit ms was observed in WASAPI exclusive — [BACKENDS](https://github.com/dechamps/FlexASIO/blob/master/BACKENDS.md)
- [Official] Latency reports exclude hardware (e.g. Bluetooth); MME/DirectSound "grossly underestimate"; WASAPI and KS are more plausible — [FAQ](https://github.com/dechamps/FlexASIO/blob/master/FAQ.md)
- [Official] Two devices on different clocks make glitches "pretty much guaranteed"; on-the-fly resampling is the only workaround and is not supported — [FAQ](https://github.com/dechamps/FlexASIO/blob/master/FAQ.md)
- [Official] Full duplex tightens constraints and raises the lowest achievable latency versus half duplex, even on one device — [CONFIGURATION](https://github.com/dechamps/FlexASIO/blob/master/CONFIGURATION.md), [FAQ](https://github.com/dechamps/FlexASIO/blob/master/FAQ.md)
- [Official] Its logging does blocking file I/O on real-time paths and can cause glitches. No GUI, only a TOML file — [FAQ](https://github.com/dechamps/FlexASIO/blob/master/FAQ.md)
- [Official] 1.10 broke many hosts and needed two hotfixes, one for hosts that never signal `outputReady()` for the last buffer while stopping — [Releases](https://github.com/dechamps/FlexASIO/releases)
- Last repo push was June 2024 — [GitHub API](https://api.github.com/repos/dechamps/FlexASIO)

#### KS versus WASAPI exclusive (from FlexASIO BACKENDS.md)

| | WASAPI exclusive | Direct KS |
|---|---|---|
| Path | Nearly direct; bypasses mixer and APOs | Most direct; WASAPI itself uses KS |
| Results | "In principle, similar results" | Exposes hardware buffer sizes WASAPI exclusive would not use |
| Complexity | Simpler, less likely to fail | Enumeration, topology and buffer models vary per driver |
| Device in use | Fails if another exclusive client holds it | Usually fails if the Windows engine holds the pin at all |
| Microsoft's position | Supported API | FlexASIO says Microsoft does not recommend it |

Source: [BACKENDS](https://github.com/dechamps/FlexASIO/blob/master/BACKENDS.md), with failure conditions from the [FAQ](https://github.com/dechamps/FlexASIO/blob/master/FAQ.md)

- [Official] PortAudio KS/WaveRT bugs that a new driver should not repeat:
  - Assuming the host position is exactly 0 or half the buffer at event time, and mishandling ring wrap-around, which gave crackling capture — [PortAudio #752](https://github.com/PortAudio/portaudio/pull/752)
  - Failing to open WaveRT pins when requested latency is 0, because both notification and non-notification buffer requests were refused — [PortAudio #761](https://github.com/PortAudio/portaudio/issues/761)

#### KoordASIO
- [Official] FlexASIO derivative with a GUI. Defaults: WASAPI shared, 128 samples, float32; sizes 32-2048; 32- and 64-bit; the repo is now kormix-io/KoordASIO — [README](https://github.com/kormix-io/KoordASIO)
- [Official] 2.3.1 lesson: pinning devices by friendly name breaks when Windows renumbers endpoints, so the driver would not load. It now follows the default device or re-matches. It also shows a dialog when exclusive mode rejects the sample rate — [2.3.1 notes](https://github.com/kormix-io/KoordASIO/releases/tag/r2_3_1)

#### ASIO2WASAPI
- [Official] 1.3.0 (13 Oct 2026) added input, full duplex and automatic format conversion. 1.2.3.1 added a configurable low-latency shared buffer — [Releases](https://github.com/levmin/ASIO2WASAPI/releases)

#### Steinberg built-in ASIO Driver
- [Official] A universal driver for Windows 10/11 64-bit and Windows on Arm; no 32-bit version — [Steinberg help](https://helpcenter.steinberg.de/hc/en-us/articles/17863730844946-Steinberg-built-in-ASIO-Driver-information-download)
- [Competitor claims] ASIO4ALL's developer says it sits on the Windows audio stack with high latency — [2.17 comments](https://asio4all.org/version-2-17/). A rival project lists 1.0.9 (18 Dec 2024) as latest and found it runs shared — [WASAPI Driver for ASIO](https://github.com/irregbex/WASAPI-Driver-for-ASIO)

#### Microsoft in-box UAC2 + ASIO driver (with Yamaha and Qualcomm)
- **Release status:**
  - [Official] The README states "There is no public release of the driver, yet", to be updated when a preview ships in a Windows Insider build — [README, read 24 Dec 2026](https://github.com/microsoft/low-latency-audio)
  - [Official] Nov 2025 plan: public preview in 2026 via Insider Canary — [Microsoft devblog](https://devblogs.microsoft.com/windows-music-dev/fall-2025-windows-musician-technology-and-arm64-update/)
  - Pete Brown (Microsoft), 10 June 2026: optional installable preview "this fall", in-box later but not during preview — [KVR](https://www.kvraudio.com/forum/viewtopic.php?p=9259195)
  - On 18 Nov 2026 the Yamaha developers approved the installer PR and Brown asked for signed binaries to publish on GitHub — [PR #43](https://github.com/microsoft/low-latency-audio/pull/43). The GitHub releases list was empty when checked — [Releases](https://github.com/microsoft/low-latency-audio/releases)
- **Architecture:**
  - [Official] ACX/KMDF kernel driver plus user-mode `USBAsio.dll` and a WinUI control panel. Needs Windows 11 22H2 (22621)+, ACX 1.1; x64 and Arm64X, no 32-bit ASIO — [Installer README](https://github.com/microsoft/low-latency-audio/blob/main/src/installers/README.md)
  - [Official] The ASIO worker uses MMCSS "Pro Audio", and `getBufferSize` returns min = max = preferred, so the host cannot change size — [USBAsio.cpp](https://github.com/microsoft/low-latency-audio/blob/main/src/uac2-asio/USBAsio.cpp)
  - [Official] The period table runs 4-8192 frames — [AudioIsochronousEngine.cpp](https://github.com/microsoft/low-latency-audio/blob/main/src/uac2-driver/AudioIsochronousEngine.cpp); the property handler accepts 8-8192 — [PR #72](https://github.com/microsoft/low-latency-audio/pull/72). These are configuration limits, **not proven stable sizes**
  - [Official] Unlike ASIO4ALL it is designed to run ASIO and Windows audio on one device together; fixes for that landed in Nov 2026 — [PR #48](https://github.com/microsoft/low-latency-audio/pull/48)
- **Licence:** [Official] MIT code; the ASIO SDK is needed separately and Microsoft's Steinberg licence does not transfer to people building or deriving from it — [README](https://github.com/microsoft/low-latency-audio)
- **Known limitations:**
  - No UAC1, and no plans to add it — [#39](https://github.com/microsoft/low-latency-audio/issues/39)
  - ASIO unsupported on devices with several streaming endpoints per direction, or unsynchronised input/output clocks — [#42](https://github.com/microsoft/low-latency-audio/issues/42)
  - No aggregation, though a "top request" — [Pete Brown, KVR](https://www.kvraudio.com/forum/viewtopic.php?p=9259195). No concrete plans for on-board audio ASIO either — [devblog](https://devblogs.microsoft.com/windows-music-dev/fall-2025-windows-musician-technology-and-arm64-update/)
  - Shared mode offered only 10 ms in one report — [#22](https://github.com/microsoft/low-latency-audio/issues/22)
  - Open bugs include false overload notifications ([#74](https://github.com/microsoft/low-latency-audio/issues/74)) and a suspected recording regression ([#44](https://github.com/microsoft/low-latency-audio/issues/44)). Several BSODs were fixed during development ([#21](https://github.com/microsoft/low-latency-audio/issues/21), [#33](https://github.com/microsoft/low-latency-audio/pull/33))
- [Official] Microsoft says its *current* in-box UAC2 driver has higher latency and lacks both feedback modes and native ASIO — [devblog](https://devblogs.microsoft.com/windows-music-dev/fall-2025-windows-musician-technology-and-arm64-update/)

#### Synchronous Audio Router (SAR)
- [Official] Kernel driver that creates unlimited virtual WaveRT endpoints clocked by a physical ASIO device, so app audio reaches the DAW without drift. Claims 1-2 ms buffers are practical on a cheap USB 2.0 interface. It needs an underlying ASIO driver — [README](https://github.com/eiz/SynchronousAudioRouter)
- [Official] **Signing lesson:** 0.13.2 is unsigned and needs test-signing mode, which some anti-cheat systems reject — [Release 0.13.2](https://github.com/eiz/SynchronousAudioRouter/releases/tag/v0.13.2). Maintainers cited the EV certificate, registered-company requirement and administrative burden — [#86](https://github.com/eiz/SynchronousAudioRouter/issues/86)
- [Official] Active again: the C++ kernel driver was replaced by an MIT-licensed Rust one. Nothing in it runs per audio period, shared audio memory is locked, and no lock is held across blocking calls — [PR #162](https://github.com/eiz/SynchronousAudioRouter/pull/162). No new release since 2021 — [Releases](https://github.com/eiz/SynchronousAudioRouter/releases)

#### VoiceMeeter (VB-Audio)
- [Official] Donationware mixer with virtual devices, supporting MME, DX, KS, WaveRT, WASAPI and ASIO; version 1.1.3.4 dated Dec 2026 — [VB-Audio](https://vb-audio.com/Voicemeeter/)
- [Official] Output A1 sets the master rate and buffer. It calls 256 samples at 44.1/48 kHz (~5 ms) about the reliable minimum, with 512 usually stable — [VoiceMeeter guide](https://voicemeeter.com/?p=235265)
- [Official, via search extract only] Apps on its virtual ASIO driver add one more buffer (128 + 128) — [VB-Audio forum](https://forum.vb-audio.com/viewtopic.php?p=4232)

#### WineASIO and Linux successors
- [Official] ASIO-to-JACK bridge. Hard-coded limits 16-8192, preferred 1024; JACK owns the buffer size by default — [README](https://github.com/wineasio/wineasio). Newer: [PipeASIO](https://github.com/M0n7y5/pipeasio) (PipeWire, GPL-3.0). Not relevant to Windows hardware access

#### New Windows projects, 2025-2026 (young; claims are the authors')
- **WireASIO** (MIT): WASAPI. One unresampled master clock; other devices go through a FIFO with PI-controlled adaptive sinc resampling. Non-master devices cost about 10-20 ms — [README](https://github.com/M4ndril/WireASIO)
- **WASAPI Driver for ASIO** (GPL-3.0, 0.9.x beta): IAudioClient3 shared or exclusive, up to 3 extra devices with drift correction, Arm64X, not yet code-signed — [README](https://github.com/irregbex/WASAPI-Driver-for-ASIO)
- **OtonumaASIO** (MIT per GitHub): user-mode, switchable ASIO relay, WASAPI exclusive or KS (packet and WaveRT), with wake-up jitter and underrun display and blind A/B. The closest open reference for direct KS packet mode found — [README](https://github.com/Imaha486/OtonumaASIO)
- **uac1-asio**: Rust, event-driven WASAPI on usbaudio.sys. At 44.1 kHz a 3 ms period gave continuous discontinuities and needed 10 ms, while 48 kHz ran at 3 ms (author's finding) — [README](https://github.com/marcosbravin7/uac1-asio)
- **RustASIO** ([repo](https://github.com/ThinkInSound/RustASIO-Driver)), **dsd-asio** ([repo](https://github.com/dunkfordyce/dsd-audio-tools)), **Hovercraft Audio** (multi-client router, [repo](https://github.com/utpauldas/hovercraft-audio)) and **Simple Matrix** ([repo](https://github.com/Buronn/simple-matrix)) also exist. None had independent validation that I found

#### ASIO SDK licensing
- [Official, via search extract] In Oct 2025 Steinberg added GPLv3 alongside the royalty-free proprietary licence. Closed-source products should use the proprietary one — [Steinberg press release](https://ocl-steinberg-live.steinberg.net/_storage/asset/808575/storage/master/Press%20Release%20-%202025-10-15%20-%20OBS%20Partnership-%20EN.pdf), [Steinberg FAQ](https://forums.steinberg.net/t/asio-sdk-proprietary-licensing-faq/1044024)

### Inferences
- **Positioning:** once Microsoft's driver ships, UAC2 users will have a kernel-level option that no user-mode KS/WASAPI client can easily beat. The durable gaps are on-board audio, UAC1, mixed devices, aggregation, and odd UAC2 topologies.
- **A user-mode design avoids the signing barrier** that stalled SAR's distribution.
- **Suggested backend plan:** KS packet mode first, WASAPI exclusive as automatic fallback, IAudioClient3 shared as an opt-in coexistence mode. FlexASIO's analysis implies KS wins only where it exposes smaller buffers, so this should be measured per device.
- **Host-compatibility test cases** drawn from the bugs above: hosts that skip the last outputReady, probe rates while streaming, re-query getBufferSize after an override, stop and restart during open, or load several drivers in parallel.
- Identify devices by stable endpoint or PnP ID, never by friendly name.

### Gaps
- Licence texts read: [FlexASIO](https://github.com/dechamps/FlexASIO/blob/master/LICENSE.txt) and [KoordASIO](https://github.com/kormix-io/KoordASIO) use MIT wording for their own source, with the ASIO SDK licensed separately. Licences of the bundled third-party libraries were not checked.
- No official minimum latency is published for Microsoft's driver, SAR (beyond its 1-2 ms buffer claim), KoordASIO or ASIO2WASAPI.
- I found no announcement that Microsoft's preview shipped, but could not exhaustively check Insider release notes. **Re-check the repo's Releases page before relying on this.**
- ASIO2KS is named by FlexASIO as another KS driver; I did not research its status.

## 4. Published round-trip latency measurements

### Takeaway
There is no rigorous, independent comparison of these drivers on common hardware. The best available points are self-reported loopback tests in which ASIO4ALL at 64 frames beat WASAPI exclusive at 3 ms, but with unequal buffer sizes.

### Cited Findings

| Source | Hardware | Path | Round trip | Quality |
|---|---|---|---|---|
| [rt-audio 0.2.0](https://github.com/hhzks/rt-audio/releases/tag/v0.2.0) | Realtek ALC1220, 48 kHz, line loopback | ASIO4ALL 2, 64 frames | **6.18 ms** (10 repeats, 65 s, 0 xruns) | Best: muted-input control |
| same | same | WASAPI exclusive, 144 frames | **11.5 ms** (60 s, 0 xruns) | same |
| [tone-sphere PR #1](https://github.com/AvishakeAdhikary/tone-sphere/pull/1) | Audio Array AI-04 USB, cable loopback | ASIO4ALL, 64 frames | 15.58 ms | Self-reported |
| same | same | WASAPI exclusive, 3 ms | 17.92 ms | Self-reported |
| same | same | WASAPI shared | 76.9 ms | Self-reported |
| [Archimago 2021](http://archimago.blogspot.com/2021/11/rtl-utility-look-at-audio-interface.html) | RME ADI-2 Pro FS, RTL Utility, Win10 | RME native ASIO, 64 @ 44.1k | ~5.3 ms | Independent |
| same | same | ASIO4ALL (buffer not stated in text) | 15.8 ms | Not like-for-like |
| same | same | FlexASIO (WASAPI out) | 9.6 ms, flagged "Suspect" | Unreliable |
| [aux2note #1](https://github.com/resonance-lab-iiitr/aux2note/issues/1) | not stated | WASAPI exclusive, 256 @ 48k | 19.8-22.2 ms, crackled in 3 of 4 | Author says low confidence |
| [uac1-asio](https://github.com/marcosbravin7/uac1-asio) | Behringer UM2 | WASAPI exclusive, 144 @ 48k | 7.5 ms | **Estimated**, not measured |

- **A flawed but often-cited test:** FlexASIO #153 compared FlexASIO modes, ASIO4ALL 2.15 and Focusrite in Ableton and got "1 ms" and even -34 ms. FlexASIO's author explains that Ableton probably compensates using driver-reported latency, so the test shows *reporting error*, not latency — [FlexASIO #153](https://github.com/dechamps/FlexASIO/issues/153)
- [User, same issue] FlexASIO KS on that Realtek laptop was glitchy at 64, 128 and 512 samples, while ASIO4ALL at 512 had no noticeable pops — [FlexASIO #153](https://github.com/dechamps/FlexASIO/issues/153)
- [Self-reported] ASIO4ALL once started a 64-frame stream that delivered no callbacks until the buffer size was set again — [rt-audio 0.2.0](https://github.com/hhzks/rt-audio/releases/tag/v0.2.0)
- [Official] ASIO4ALL's developer recommends physical loopback with the Oblique Audio RTL Utility, which can also test WASAPI shared and exclusive — [Latency Compensation](https://asio4all.org/latency-compensation/)

### Inferences
- **ASIO4ALL is a strong baseline on Realtek.** 6.18 ms is about 297 samples at 48 kHz: 128 samples for two 64-frame buffers plus about 169 (~3.5 ms) of extra buffering, converter and driver delay. That residue is the realistic target for improvement, and part of it is hardware that no driver can remove.
- The WASAPI rows use larger buffers and a separate capture ring, so they do not prove KS is inherently ~5 ms faster.
- **Recommended benchmark:** same machine and codec, electrical loopback, matched sizes (64/128/256/512), ASIO4ALL 2.22 vs WASAPI exclusive vs the new driver. Record measured and reported round trip, smallest size with 0 xruns over 30+ minutes under CPU/DPC load, xrun recovery gap, and CPU use. Include on-board Realtek (Intel and AMD), UAC1 and UAC2 devices.

### Gaps
- No published loopback measurement found for ASIO4ALL 2.17-2.22 by exact version; rt-audio and tone-sphere do not state the 2.x release in the text I read.
- No published loopback numbers found for KoordASIO, ASIO2WASAPI, SAR, Steinberg's built-in driver or Microsoft's driver.
- Archimago's full tables are images and were not extracted; its ASIO4ALL buffer size is therefore unknown here.
