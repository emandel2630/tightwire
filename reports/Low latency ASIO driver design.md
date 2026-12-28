# Beating ASIO4ALL starts with measured buffers

Build a **user-mode ASIO driver DLL in Rust**, with WASAPI exclusive as its first and default audio path and direct kernel streaming (KS) as a second path that must win a measurement on each device before it is used. Do not write a kernel driver. Language will not decide the latency; buffer size, safety margin and thread wake-up jitter will. No controlled comparison shows that KS is faster than WASAPI exclusive at the same buffer size, so the plan tests that question before the driver depends on it. ASIO4ALL is also a stronger opponent than its reputation suggests: one self-reported loopback test measured **6.18 ms round trip at 64 frames** on a Realtek codec. "Vastly better" is therefore a realistic goal for clock-drift correction, honest latency reporting, buffer matching and recovery, but only a hypothesis for raw latency. Release the driver under GPLv3 and keep "ASIO" out of its name. No audio has been measured on your PC yet, so every latency target below is provisional.

*Evidence labels: "measured" means someone ran audio through hardware. "Derived" means arithmetic from cited values. "Estimate" and "inference" mean engineering judgement. Paths, APIs and licences were studied from documents and source code.*

## ASIO4ALL 2.22 is fast, but leaves four openings

The target is **version 2.22, released 23 July 2026** ([ASIO4ALL](https://asio4all.org/about/download-asio4all/)). Much online advice describes older releases. Hardware Buffer and Kernel Buffers, two settings that tuning guides still mention, were removed in 2.17 ([Hardware Buffer](https://asio4all.org/hardware-buffer-on-off/), [Kernel Buffers](https://asio4all.org/kernel-buffers-buffer-offset/)). ASIO4ALL already runs in user mode and opens the Windows driver's streaming pins directly, so "go lower level" is not an advantage by itself.

The published latency evidence is thin. The best data point is one project's loopback test on a Realtek ALC1220 at 48 kHz: ASIO4ALL at 64 frames measured 6.18 ms, and WASAPI exclusive at 144 frames measured 11.5 ms ([rt-audio](https://github.com/hhzks/rt-audio/releases/tag/v0.2.0)). The buffer sizes differ and the WASAPI path used a separate capture ring, so this does **not** show that KS is about 5 ms faster. The text read did not name the exact ASIO4ALL 2.x release, and no published loopback figure tied to a specific release from 2.17 to 2.22 was found.

That result also limits what is possible. Two 64-frame buffers account for 2.67 ms, leaving about 3.5 ms (derived) of extra buffering, driver delay and converter delay. Only part of that can be removed in software. A design stuck at 128-frame periods spends 5.3 ms on two buffers alone, and the notes estimate 6 to 7 ms in total. **It would probably not beat ASIO4ALL at 64 frames on similar hardware.**

The clearer openings are structural:

| ASIO4ALL behaviour | Evidence | What the new driver should do |
|---|---|---|
| Adds almost a full driver packet when the ASIO size differs from the packet size | [Developer comment](https://asio4all.org/version-2-19/) | Offer sizes that map cleanly to the device, and show the cost of any other size |
| Requires a common clock across devices; drift correction is announced, but absent from the 2.20 to 2.22 change lists | [Manual](https://asio4all.org/device-aggregation/), [2.22](https://asio4all.org/version-2-22/) | Resample every device except one master |
| "Can only guess" the actual latency, and uses the largest value for all devices | [Manual](https://asio4all.org/latency-compensation/) | Calibrate by loopback and report the result |
| Handles dropouts with an internal restart | [Developer comment](https://asio4all.org/version-2-17/) | Re-prime only the failed stream, and log why |

The first row can be large. With a 480-frame packet at 48 kHz, a mismatched size costs up to about 10 ms extra (derived).

Microsoft narrows the opportunity. Its MIT-licensed USB Audio Class 2 driver includes ASIO, but its README still listed no public release on 24 December 2026 ([Microsoft](https://github.com/microsoft/low-latency-audio)). Once it ships, a user-mode wrapper is unlikely to beat it easily on standard UAC2 interfaces (inference). Onboard audio, older USB Class 1 devices and mixed-device setups are safer ground: Microsoft plans no Class 1 support ([issue 39](https://github.com/microsoft/low-latency-audio/issues/39)) and has no concrete plans for onboard ASIO ([devblog](https://devblogs.microsoft.com/windows-music-dev/fall-2025-windows-musician-technology-and-arm64-update/)).

## Smaller safe buffers cut latency, not the API name

| Path | What sets its floor | Shares the device | Role |
|---|---|---|---|
| IAudioClient3 shared | Driver-declared minimum; 128 frames at 48 kHz on Microsoft's inbox HD Audio driver, plus 1.3 ms of render engine delay ([Microsoft](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/low-latency-audio)) | Yes | Opt-in coexistence mode |
| WASAPI exclusive | Minimum from `GetDevicePeriod`; one USB example was 3 ms ([Microsoft Q&A](https://learn.microsoft.com/en-gb/answers/questions/832677/wasapi-exclusive-mode-audio-becomes-distorted-at-l)) | No | Default |
| Direct KS (WaveRT) | Whatever the audio driver accepts and the thread can service | Usually no | Per-device, after it wins a test |
| Custom kernel driver | USB transfer design and signing | Design choice | Not planned |

FlexASIO's author expects KS and WASAPI exclusive to give similar results in principle, while noting that KS can expose hardware buffer sizes that exclusive mode would not use ([FlexASIO](https://github.com/dechamps/FlexASIO/blob/master/BACKENDS.md)). With WaveRT drivers, exclusive mode already shares the hardware buffer with the application ([Microsoft](https://learn.microsoft.com/en-us/windows/win32/coreaudio/exclusive-mode-streams)). At equal sizes with two half-buffers, both therefore have the same buffering delay (inference).

KS has one plausible advantage. The driver maps its circular buffer into the process, and sometimes a hardware position register that can be read without entering the kernel ([Microsoft](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/ksproperty-rtaudio-positionregister)). The new driver could then write just ahead of the hardware position instead of waiting for a half-buffer boundary. This report calls that **cursor mode**.

As an illustration, 64-frame host blocks with 24-frame margins each way total 176 frames, or 3.7 ms at 48 kHz. Two 144-frame periods total 6.0 ms. Both figures exclude hardware delay, and neither is a prediction. Cursor mode works only if the position register is accurate and the thread wakes on time. WaveRT notifications come only once or twice per buffer ([Microsoft](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ksmedia/ns-ksmedia-ksrtaudio_buffer_property_with_notification)), so a larger ring needs high-resolution timer wake-ups, whose jitter on this PC is unknown.

KS packet mode is not the shortcut either. Microsoft's sample driver accepts only the next packet while running ([sysvad](https://github.com/microsoft/Windows-driver-samples/blob/main/audio/sysvad/EndpointsCommon/minwavertstream.cpp)), which implies the same one-to-two-packet lead as double buffering (inference). Microsoft says packet mode mainly helps DSP-based designs rather than simple HD Audio ([Microsoft](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/low-latency-audio)). Test it on your Intel Smart Sound endpoints, but do not assume it wins.

A custom kernel driver is the wrong first step. For HD Audio, user-mode KS can already write the DMA buffer, and any ASIO design still has to wake the host's user-mode callback. For USB, a dedicated driver can help because it controls transfer sizing, but that is the area Microsoft is addressing. New kernel drivers also need signing through Microsoft's portal, which requires an EV certificate ([Microsoft](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/kernel-mode-code-signing-policy--windows-vista-and-later-)).

### Six unknowns still decide the design

| Unknown | Why it matters | How to settle it |
|---|---|---|
| KS versus exclusive on the same device and buffer | Decides whether KS earns its complexity | Stage 1 comparison |
| Smallest *stable* buffer on your Realtek, Intel and NVIDIA endpoints | Sets the latency floor; no trustworthy public table exists | Probe, then stream each size |
| Thread wake-up jitter on Windows build 26300 | Sets the safety margin; no published distribution was found | Record a histogram, idle and loaded |
| Whether ordinary processes can use every KS packet property | May rule out packet mode | Probe each driver |
| Whether the inbox USB event-mode fault still exists | One report saw 3 ms callbacks slow to 9 ms after minutes or hours ([Microsoft Q&A](https://learn.microsoft.com/en-gb/answers/questions/832677/wasapi-exclusive-mode-audio-becomes-distorted-at-l)) | Long run plus a watchdog |
| Which DAWs call `outputReady` or use the newer timed callback | Affects one block of output delay | Log host calls |

Reported minimums cannot be trusted alone. On one AMD and Realtek system the driver advertised 256 frames, but 512 was the smallest packet that worked ([ASIO4ALL](https://asio4all.org/version-2-19/)).

## Recommended architecture: one engine, swappable transports

```text
DAW
 └─ ASIO COM shell (x64 and x86 DLL)     ABI, state machine, host quirks
     └─ Real-time engine                 one master clock, conversion, margins
         ├─ WASAPI exclusive             default
         ├─ KS: cursor / event / packet  enabled per device by test results
         ├─ IAudioClient3 shared         opt-in, coexists with Windows sound
         └─ Slave device + resampler     only for devices on another clock
Control thread: probing, hot-plug, recovery, reset requests, logging
Separate control panel .exe: device choice, calibration, live diagnostics
```

**ASIO shell.** Hosts look for drivers under `HKLM\Software\ASIO` and pass the class ID as the interface ID ([ASIO SDK](https://www.steinberg.net/asiosdk)), so installation needs administrator rights. Do not open the audio device in `init`: Ableton Live and Pro Tools appear to initialise several drivers in parallel, which causes races for exclusive devices ([FlexASIO FAQ](https://github.com/dechamps/FlexASIO/blob/master/FAQ.md)). Answer early queries from a cached probe and acquire the device in `createBuffers`.

Expose one sample type, `ASIOSTInt32LSB`, on every channel. Prefer power-of-two sizes, because FlexASIO users saw Pro Tools fail with other sizes ([issue 89](https://github.com/dechamps/FlexASIO/issues/89)). If a device supports only another size, publish it as fixed. Implement `outputReady` so conversion starts as soon as the host finishes; the SDK says this saves one block when a driver must copy or convert ([ASIO SDK](https://www.steinberg.net/asiosdk)). Bound the wait, because some hosts skip the last call ([FlexASIO source](https://github.com/dechamps/FlexASIO/blob/master/src/flexasio/FlexASIO/flexasio.cpp)).

**Audio thread.** Use one event-driven thread per clock domain, registered as "Pro Audio" at critical priority. It must never allocate, lock, log or free memory. Preallocate and lock its buffers, pass data through single-producer, single-consumer queues, and swap in new configurations with an atomic pointer. Set the CPU's flush-denormals flags at thread start and after each host callback. Avoid process-wide priority or power changes, because the DLL lives inside the DAW. Stay within the scheduler quota too: a thread that exceeds it drops to priority 1-7 ([Microsoft](https://learn.microsoft.com/en-us/windows/win32/procthread/multimedia-class-scheduler-service)).

**Safety margin.** Run a calibration that raises the margin quickly after a near-miss and lowers it slowly after a clean period, then **lock it for the session**. Changing latency during a recording breaks track alignment. The starting constants in the notes are estimates to tune on hardware, and no shipping ASIO driver that adapts its margin at run time was found.

**Multiple devices.** ASIO4ALL's manual puts consumer clocks at ±50 to ±100 ppm; 100 ppm is 360 ms of drift per hour ([ASIO4ALL](https://asio4all.org/device-aggregation/)). Choose the most latency-critical device as master and leave it unresampled. For the others, use the zita-ajbridge structure: filtered timestamps, a continuous delay error and a slow control loop ([Adriaensen](https://kokkinizita.linuxaudio.org/papers/adapt-resamp.pdf)). Start with a 32-tap filter, which adds 16 samples or 0.33 ms at 48 kHz. Its quality and CPU results come from [synthetic tests in the research notes](../research_notes/Low%20latency%20ASIO%20driver%20design/realtime_engine.md), run under WSL2 without audio hardware. Slave devices will also need larger safety margins.

**Recovery.** Treat streams as disposable. WASAPI reports device loss through error codes, while PortAudio's KS path detects a silent device only by timeout ([PortAudio](https://github.com/PortAudio/portaudio/blob/628552cae0e9fefc3d035cc86ad93fa7574928cf/src/hostapi/wdmks/pa_win_wdmks.c#L5908-L6180)), so KS needs a watchdog. Rebuild on the control thread and send rate-limited reset requests from there. Identify devices by endpoint or hardware ID, never by display name.

## Language and licence: Rust, released under GPLv3

**Use stable Rust for the DLL, engine, probe tool and test host.** Rust and C++ should reach the same latency (inference), so the choice rests on correctness. Rust's thread-safety checks help with teardown and device-change bugs, although raw host pointers bypass them. It does not prevent allocation or locking on the audio thread, so a debug allocator trap is still needed.

The toolchain risk is now mostly closed. On your PC, Rust 1.100.1 under WSL2, linked with `rust-lld` against the installed MSVC 14.44.35207 and Windows SDK 10.0.26100.0 libraries, **produced x86_64 and i686 DLLs that both loaded and ran on Windows build 26300**. This does not yet prove COM registration, loading in a DAW or real-time audio.

C++ keeps two real advantages: direct reuse of Steinberg's SDK code and decades of DAW exposure. At least eight Rust ASIO drivers exist, but they are young and have few users. Three rules reduce the Rust-specific risk. Hand-write the function table, because 32-bit ASIO uses `thiscall` while the `windows-rs` interface macro emits `system`, which is `stdcall` on x86 ([Rust Reference](https://doc.rust-lang.org/reference/items/external-blocks.html)). Wrap every entry point in `catch_unwind`, because an escaped panic aborts the process ([Rust blog](https://blog.rust-lang.org/2024/09/05/Rust-1.81.0/)) and would take the DAW down. Assert every structure size at compile time. Use C++ only for Steinberg's test host and the ASIOTest wrapper. If a kernel driver is ever justified, choose C++ there: Microsoft's Rust driver kit says it is not yet recommended for production ([windows-drivers-rs](https://github.com/microsoft/windows-drivers-rs)).

**License the whole driver under GPLv3.** The SDK is available under GPLv3 or a free proprietary agreement that must be signed ([ASIO SDK](https://www.steinberg.net/asiosdk)). GPLv3 needs no signature and permits release once the source is available. The proprietary route requires a completed agreement before any external build, including a free beta ([Steinberg FAQ](https://forums.steinberg.net/t/asio-sdk-proprietary-licensing-faq/1044024)), and developers report waits of weeks ([forum](https://forums.steinberg.net/c/developer/asio/104.md)). If you might sell a closed version, settle this **before accepting outside code**, since relicensing would then need every contributor's consent.

Do not call this project clean-room. The research notes quote SDK headers directly, and the status of independently written ASIO headers is unresolved. Steinberg's own documents conflict on using "ASIO" in product names, so choose a neutral name, describe the driver as "compatible with ASIO", and add the trademark attribution. Whether loading a GPLv3 DLL into a closed DAW raises any issue is a question for a lawyer; this section is a reading of the documents, not legal advice.

## Staged build plan: settle the transport question first

| Stage | Build | Exit gate |
|---|---|---|
| **0. Baseline** | Device probe, loopback harness, and measurements of the installed ASIO4ALL and Realtek ASIO | Repeated runs agree closely enough to separate the drivers; exact versions recorded |
| **1. Transport comparison** | Standalone Rust program, no ASIO: WASAPI exclusive against KS event, cursor and packet modes | A per-device decision backed by loopback and wake-up data |
| **2. ASIO shell** | x64 and x86 DLLs, first with a simulated device, then WASAPI exclusive | Passes ASIOTest and the added host cases; records and plays in each target DAW |
| **3. Low-latency path** | KS modes that won stage 1, calibration, watchdog, automatic fallback | Beats this driver's own exclusive path at equal reliability; otherwise KS stays off |
| **4. Multiple devices** | Master and slave clocks, resampler, per-stream recovery | Delay stays bounded over long runs; unplugging one device does not hang the host |
| **5. Release** | Installer, control panel, IAudioClient3 mode, published benchmark | Full benchmark complete, including any losses |

Stage 1 comes before the ASIO shell because it is the cheapest way to disprove the central latency idea. If KS loses, the project drops its hardest component and still has a viable product.

Stage 2 needs more than the standard test. FlexASIO warns that a passing run does not clear a driver of fault ([FlexASIO](https://github.com/dechamps/FlexASIO/blob/master/README.md)). Add cases for `stop` and `Release` inside a callback, `getLatencies` before `createBuffers`, hosts that never call `outputReady`, rapid reopening, and two instances at once.

Reconsider a kernel driver only if a USB device you must support is limited by the inbox driver's transfer sizing *and* Microsoft's driver does not cover it. ARM64 stays out of the first release because it was not investigated.

## Benchmark plan: compare measured sound, not reported numbers

**Setup.** Use a physical cable from output to input. Your PC's usable analogue jacks have not been confirmed, and HDMI has no return path, so check this first. A USB interface would give a cleaner second test device. Record the ASIO4ALL version: if the installed copy is not 2.22, update it before claiming to beat the current release. Hold the device, cable, sample rate, channel count, power plan and background software constant.

**Contestants.** Test ASIO4ALL at defaults and in a tuned profile, Realtek ASIO, plain WASAPI exclusive, and each transport of the new driver. Tune ASIO4ALL with settings that still exist, such as Buffer Offset, Alternative Buffer Synchronization and Low Power Mode. ASIO4ALL stores settings per host executable ([registry documentation](https://asio4all.org/about/developer-resources/user-registry-settings/)), so configure it separately for every test program.

| Measure | Method |
|---|---|
| Round-trip latency | 64, 128, 256 and 512 frames where supported; at least 20 stream restarts; median, minimum and maximum |
| Smallest reliable buffer | Zero glitches in 60 minutes, idle and under CPU, GPU, disk and network load |
| Reporting error | Driver-reported latency minus measured latency |
| Recovery | Length of the audio gap after a forced dropout or unplug |
| Efficiency | CPU use and achievable DSP load at the same **measured** latency |
| Drift | Delay over long runs with two devices |

**Controls.** Use the same test host for every ASIO driver, and detect glitches in the recorded signal rather than relying on driver counters. Randomise the driver order and log LatencyMon with each run. Cross-check latency with RTL Utility, an independent tool with a command line and JSON output ([Oblique Audio](https://oblique-audio.com/rtl-utility.php)). If a driver refuses a size, report that instead of substituting another. Note that zero glitches in one hour only bounds the rate below roughly three per hour at 95% confidence, assuming independent events, so finalists need longer runs.

**Claim rule, fixed in advance.** Claim lower latency only for a named device and version, only when the median gap exceeds the restart-to-restart spread, and only when both drivers pass the same reliability test. Compare at equal buffer size *and* at each driver's smallest reliable size, because either view alone can flatter one side. Publish the raw data and the losses.

## Conclusion

The project's best asset may be its measurement harness rather than its transport code. Public evidence is too weak to say how fast ASIO4ALL 2.22 is, let alone what beats it, so the first trustworthy per-device results would be useful even if KS disappoints.

This also changes what "as fast as possible" means. The fastest safe setting belongs to a particular PC, device and workload, so a driver that finds, proves and holds that setting can beat one that leaves the user to guess. Start with stage 0 on the Realtek endpoint: its result will show how much latency software can still remove.
