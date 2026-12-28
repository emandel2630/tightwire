# Real-time engine techniques for a multi-device low-latency audio driver

Notes as of 24 December 2026. Provenance tags used throughout:

- **[src]** links go to the page or source file that was read directly. Where only a search-result summary was seen, the line says so.
- **[own test]** = measured or simulated for these notes on an Intel Core Ultra 9 275HX under WSL2, gcc 13.3 `-O2`, one pinned thread, best-of-400 timing. No external source, no audio hardware involved. Treat as indicative and re-run on native Windows.
- **[derived]** = arithmetic from cited values. **[estimate]** = engineering judgement.

## 1. Clock drift between devices: how big is it, and how is it controlled?

### Takeaway
Design for up to about ±200 ppm relative drift between consumer devices. The proven structure is: timestamp each device with a slow delay-locked loop (DLL), compute a continuous delay error from those timestamps (not raw ring fill), and drive a variable-ratio resampler through a second-order loop that starts at about 1 Hz and drops to about 0.05 Hz.

### Cited Findings

**Drift magnitude**
- Mainstream audio cards typically have sample-rate errors of 50 to 100 ppm, and PC clocks 40+ ppm — [Baudline](https://baudline.com/solutions/sample_rate/index.html) (old page, practical measurements).
- ASIO4ALL lists consumer devices at ±50 to ±100 ppm, pro interfaces ±10 to ±25 ppm, master clocks under 1 ppm. 100 ppm is 360 ms of divergence per hour — [ASIO4ALL device aggregation](https://asio4all.org/device-aggregation/).
- One real pair: a Focusrite Scarlett ran at about the PC clock while a Behringer UMC202HD was off by 7 Hz, about 160 ppm — [ASIO4ALL](https://asio4all.org/device-aggregation/).
- ASIO4ALL requires aggregated devices to share a clock source. It describes drift compensation as "coming up soon" — [ASIO4ALL](https://asio4all.org/device-aggregation/). The 2.19 (April 2026), 2.20 and 2.21 change lists do not mention it — [2.19](https://asio4all.org/version-2-19/), [2.20](https://asio4all.org/version-2-20/), [2.21](https://asio4all.org/version-2-21/). Version 2.22 exists, but its change list was not captured.
- The same page says Windows' `usbaudio2.sys` sometimes appears to synchronise UAC2 device clocks to the USB host clock, which would remove drift. The author presents this as an observation, not documented behaviour — [ASIO4ALL](https://asio4all.org/device-aggregation/).

**DLL to clean up timestamps (Adriaensen, "Using a DLL to filter time")** — [paper](https://kokkinizita.linuxaudio.org/papers/usingdll.pdf)
- Second-order loop, with F = period rate (fs / period size) and B = bandwidth in Hz: `ω = 2πB/F`, `b = √2·ω`, `c = ω²`.
- Init: `e2 = tper; t0 = now; t1 = t0 + e2`. Each period: `e = now − t1; t0 = t1; t1 += b*e + e2; e2 += c*e`. The filtered sample period is `(t1 − t0)/nper`.
- Second order is needed because a first-order loop leaves a standing error whenever the real rate differs from nominal.
- Measured result: a USB card's ±2 ms wake-up jitter fell to about ±10 µs. Most PCI cards end up better than 1 µs.

**zita-ajbridge: the reference design for joining two clocks** — [paper "Controlling adaptive resampling"](https://kokkinizita.linuxaudio.org/papers/adapt-resamp.pdf); coefficients read from the [zita-ajbridge 0.8.4 source](https://kokkinizita.linuxaudio.org/linuxaudio/downloads/zita-ajbridge-0.8.4.tar.bz2)
- Raw ring fill is a bad control input: it jumps by a period on each side, cannot be read consistently, and depends on when code ran rather than when samples moved.
- Delay error for capture: `E = (kA0 − kJ) + (kA1 − kA0)·(tJ − tA0)/(tA1 − tA0) + d_res − Δ`. `kA`, `tA` are the slave device's frame counts and DLL times, `kJ`, `tJ` the master's, `d_res` the resampler's fractional input distance, and `Δ` the target delay. For playback, `E = (kJ − kA0) − (interpolated term) + d_res·γ − Δ`.
- Keep the counter differences as integers and only the small terms in floating point. Counter overflow is then harmless.
- Omitting the fractional `d_res` term produces a sawtooth error. The worst case is nominally equal rates, which is exactly the 48k-to-48k driver case.
- Slave-thread DLL: bandwidth 0.1 Hz, `w1 = 1.6·ω`, `w2 = ω²`.
- Loop filter (bw in Hz, N = master period):
  ```
  w  = 2π·bw·N/fs
  w0 = 1 − exp(−20·w)      // two extra poles at 20x loop bandwidth
  w1 = 2·w/N               // proportional (scaled by the nominal ratio)
  w2 = w/2                 // integral
  z1 += w0*(w1*err − z1);  z2 += w0*(z1 − z2);  z3 += w2*z2
  ratio_correction = 1 − (z2 + z3)      // clamped to 0.95..1.05
  ```
- Start-up: measure the first error, skip or insert that whole number of frames in the queue, run at **1.0 Hz for 4 s, then 0.05 Hz**. If `|z3| > 0.05`, wait 10 s and restart.
- The resampler also low-passes the ratio with a time constant of 100 output samples.
- Settling takes about 15 s. After that, 1 kHz phase varies by less than 0.5° peak-to-peak (1° = 2.78 µs).
- Minimum round-trip delay added by the bridge: `Tres + 2·TJ + (1 + c)·TA` for capture devices and `Tres + 2·TJ + 2·TA` for playback, where `c` is the worst wake-up lateness as a fraction of a slave period.
- Claimed resampling-ratio stability is about 1 ppm — [zita-ajbridge guide](https://kokkinizita.linuxaudio.org/linuxaudio/zita-ajbridge-doc/quickguide.html).

**PipeWire** — [dll.h](https://github.com/PipeWire/pipewire/blob/master/spa/include/spa/utils/dll.h), [alsa-pcm.c](https://github.com/PipeWire/pipewire/blob/master/spa/plugins/alsa/alsa-pcm.c)
- Same three-state loop, with `w0 = 1 − exp(−20w)`, `w1 = 1.5·w/period`, `w2 = w/1.5`. Bandwidth limits are 0.128 Hz maximum and 0.016 Hz minimum in `dll.h`; the ALSA plugin lowers its minimum to 0.001 Hz.
- For a follower device, the error is `delay − target` for playback and `target − delay` for capture. An IRQ-driven driver device uses wake-up time error instead.
- Bandwidth adapts every 3 s: `bw = (|mean err| + sqrt(var err)) / 1000`, clamped to the limits. The statistics use a window of about 1 s.
- Errors above `max_resync = min(threshold + headroom, max_error)`, where `max_error = max(256, (threshold + headroom)/2)`, trigger a hard resync instead of a pitch bend.
- The correction can go to the software resampler or to a device pitch control. For UAC2 pitch control PipeWire advises a lower DLL bandwidth to avoid oscillation — [pipewire-props](https://docs.pipewire.org/page_man_pipewire-props_7.html).

**JACK2** — [JackFilters.h](https://github.com/jackaudio/jack2/blob/master/common/JackFilters.h), [JackAudioAdapterInterface.cpp](https://github.com/jackaudio/jack2/blob/master/common/JackAudioAdapterInterface.cpp)
- Server DLL: coefficient fixed at 0.01, with `integ += 0.5·0.01·δ` and `next += period + 0.01·(δ + integ)`.
- `netadapter`/`audioadapter` use a plain PI loop on ring error: `ratio = r0 − err/1e5 − Σerr/(1e5·1e4)`, feeding libsamplerate. The ring error is corrected for time since the last device callback.
- Adriaensen measured the older `alsa_in` client as far worse: his phase plot needs a 1000° axis where zita-a2j needs 2° — [zita-ajbridge guide](https://kokkinizita.linuxaudio.org/linuxaudio/zita-ajbridge-doc/quickguide.html) (comparison by zita's author).

**CoreAudio aggregate devices**
- One sub-device is the clock source; the others can have drift correction, with a quality value of 0 to 0x7F (Min 0, Low 0x20, Medium 0x40, High 0x60, Max 0x7F) — [AudioHardware.h, macOS 11.3 SDK](https://github.com/phracker/MacOSX-SDKs/blob/master/MacOSX11.3.sdk/System/Library/Frameworks/CoreAudio.framework/Versions/A/Headers/AudioHardware.h).
- Do not enable correction for hardware-synced devices. Timestamp noise looks like drift and correction can push them out of sync. Let the user state which devices are synced — [Jeff Moore, Apple, 2009](https://lists.apple.com/archives/coreaudio-api/2009/Nov/msg00224.html).
- JUCE 9 switched to Apple's aggregate API and reports 11 to 25 ms lower latency for aggregates than its earlier implementation — [RTL Utility release notes, Aug 2026](https://oblique-audio.com/rtl-utility.php).

**PulseAudio module-loopback** — [source](https://github.com/pulseaudio/pulseaudio/blob/master/src/modules/module-loopback.c)
- Separates the two jobs: a P-controller corrects latency (at most 0.2% change per step, 1% total) and a second-order low-pass (coefficient 0.125) estimates drift. Drift estimates over 1% are discarded.

**Windows clock inputs**
- `IAudioClock::GetPosition` returns a device position and the QPC time at which it was read. It can return `S_FALSE` in exclusive mode when the call was slow enough to hurt accuracy; reject those samples, but do not retry forever — [Microsoft](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclock-getposition).
- `IAudioClockAdjustment` does not work for exclusive-mode streams, so an exclusive-mode engine must resample itself — [Microsoft](https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nn-audioclient-iaudioclockadjustment).

### Loop behaviour, simulated
[own test] 200 ppm step, 64-frame period at 48 kHz, white Gaussian measurement noise, integrator starting at zero.

| Loop | Peak delay excursion (samples), 20 µs rms noise | Time to stay within 5 ppm, 1 µs noise |
|---|---|---|
| zita: 1 Hz for 4 s, then 0.05 Hz | 1.1 | 0.8 s |
| 4 Hz 0.5 s, 1 Hz to 3 s, 0.2 Hz to 12 s, 0.05 Hz | 0.4 | 0.2 s |
| Fixed 0.128 Hz (PipeWire coefficients) | 5.8 | 5.7 s |
| PipeWire adaptive rule | about 12 | about 40 s |
| Fixed 0.05 Hz | 12.2 | 15.6 s |

Steady state with unfiltered noise into the loop (zita coefficients):

| Loop bandwidth | Ratio ripple, 20 µs noise | Fill wander, 20 µs | Ratio ripple, 200 µs noise | Fill wander, 200 µs |
|---|---|---|---|---|
| 0.016 Hz | 0.11 ppm | 0.012 samples | 1.1 ppm | 0.12 samples |
| 0.05 Hz | 0.63 ppm | 0.022 | 6.3 ppm | 0.22 |
| 0.1 Hz | 1.8 ppm | 0.033 | 17.6 ppm | 0.33 |
| 0.2 Hz | 4.9 ppm | 0.047 | 49 ppm | 0.47 |
| 1.0 Hz | 53 ppm | 0.10 | 531 ppm | 1.03 |

### Inferences
- [derived] The three loops are the same second-order form with different damping: zita's main loop ζ = 1.0, PipeWire ζ = 0.75, zita's device DLL ζ = 0.8, the original DLL ζ = 0.71.
- [derived] For the critically damped loop, peak excursion is about `Δ·fs/(2.718·2π·bw)` samples. For 200 ppm at 48 kHz: 11.2 samples at 0.05 Hz, 0.56 at 1 Hz. This excursion must be covered by safety margin, so **slow loops cost latency unless pre-seeded**.
- Persist the learned ppm per device (by endpoint ID and sample rate) and preload `z3`. This removes most of the excursion. zita does the equivalent on restart by reusing the previous correction.
- Recommended starting point: the zita structure; device DLL at 0.1 Hz on `(position, QPC)` pairs; loop at 1 Hz then 0.05 Hz; clamp at ±1000 ppm rather than ±5%, since a real device outside that is a fault; hard resync with a short crossfade when the error exceeds the margin.
- Pick the master so that the most latency-critical path (usually instrument input to main output) needs no resampler. Only slave devices pay resampler delay.
- Bypass drift correction for endpoints on the same physical device or known-synced devices. Offer a manual override, as Apple advises.
- zita code is GPLv3 (stated in its file headers) and PipeWire's is MIT. Reimplement zita's maths from the paper, or derive from PipeWire's `dll.h`, if the driver is not GPL.

### Gaps
- No controlled study of drift across many USB interfaces was found. The ppm figures are vendor pages and individual measurements. One 2005 forum post seen only in search results gives about 1 ppm/°C for temperature drift.
- Apple does not document the aggregate resampler's algorithm, filter length or added latency.
- The simulation assumes white noise. Real Windows position jitter is quantised and bursty, and needs capture from real hardware.

## 2. Adaptive resampling: which design adds the least latency near ratio 1.0?

### Takeaway
A linear-phase polyphase FIR delays by half its length. A 32-tap polyphase kernel (16 samples, 0.33 ms at 48 kHz) designed by least squares for 0 to 20 kHz gives about 90 dB or better up to 18 kHz for about 0.02% of a core per channel. Cubic Hermite adds only 2 samples but falls to 29 dB SINAD at 10 kHz, so it is not acceptable as the default.

### Cited Findings
- zita-resampler: half-length `hlen` 16 to 96; the author recommends 32 at 48 kHz and above and 48 at 44.1 kHz. Listening tests at 44.1 kHz found no significant difference between 32 and 96 — [zita-resampler docs](https://kokkinizita.linuxaudio.org/linuxaudio/zita-resampler/resampler.html).
- `VResampler` takes a ratio adjustable from 0.95 to 16 relative to the configured one and interpolates coefficients between phases. The extra cost over the fixed-ratio class is marginal for multichannel. `setup()` is not RT-safe; `process()`, `reset()` and `set_rratio()` are — [zita-resampler docs](https://kokkinizita.linuxaudio.org/linuxaudio/zita-resampler/resampler.html).
- PipeWire's quality table maps to tap counts 8, 16, 24, 32, 48 (default, quality 4), 64, 80, 96, 128 and up. It uses at least 256 phases with linear interpolation, rounds taps up to a multiple of 8, and reports its delay as `n_taps/2 − 1`. When the ratio is exactly 1.0 it can switch to a plain copy that keeps the same delay — [resample-native.c](https://github.com/PipeWire/pipewire/blob/master/spa/plugins/audioconvert/resample-native.c), [resample-native-impl.h](https://github.com/PipeWire/pipewire/blob/master/spa/plugins/audioconvert/resample-native-impl.h).
- Polynomial interpolators need oversampled input. Niemitalo's "modified SNR" values — [Niemitalo, "Polynomial Interpolators for High-Quality Resampling of Oversampled Audio"](http://yehar.com/blog/wp-content/uploads/2009/08/deip.pdf):

| Interpolator | 2x | 4x | 8x | 16x | 32x oversampled |
|---|---|---|---|---|---|
| Linear | 19.1 | 33.8 | 47.0 | 59.7 | 72.0 dB |
| 4-point 3rd-order Hermite | 23.5 | 44.2 | 64.0 | 83.1 | 101.8 dB |
| 6-point 5th-order Hermite | 31.0 | 62.3 | 93.7 | 124.7 | 155.4 dB |
| 6-point 5th-order B-spline | 57.3 | 101.4 | 141.1 | 179.0 | 215.9 dB |

- Ratio modulation matters as much as filter quality. Slow, small ratio changes are inaudible, but higher-frequency variation creates noise and distortion like clock jitter — [Adriaensen](https://kokkinizita.linuxaudio.org/papers/adapt-resamp.pdf).

### Quality versus delay, measured
[own test] Single sine at 48 kHz, ratio 1.0002 (200 ppm), float32, 256 phases with linear coefficient interpolation except Hermite. SINAD in dB (equivalent to −(THD+N)). "Future taps" is the look-ahead, which is the added delay.

| Kernel | Delay (samples / ms at 48k) | 1 kHz | 10 kHz | 15 kHz | 18 kHz | 20 kHz |
|---|---|---|---|---|---|---|
| Cubic Hermite, 4-point | 2 / 0.04 | 92 | 29 | 17 | 11 | 7 (−3.3 dB gain) |
| Kaiser N=8, β=4 | 4 / 0.08 | 60 | 52 | 46 | 26 | 15 |
| Kaiser N=16, β=7 | 8 / 0.17 | 83 | 78 | 73 | 50 | 25 |
| Kaiser N=24, β=7 | 12 / 0.25 | 85 | 85 | 80 | 74 | 50 |
| Kaiser N=32, β=8 | 16 / 0.33 | 95 | 91 | 93 | 83 | 83 |
| Kaiser N=48, β=9 | 24 / 0.50 | 105 | 118 | 107 | 97 | 93 |
| Kaiser N=64, β=10 | 32 / 0.67 | 117 | 117 | 113 | 107 | 105 |
| Least-squares N=16, centred | 8 / 0.17 | 71 | 85 | 64 | 60 | 41 |
| Least-squares N=32, centred | 16 / 0.33 | 109 | 100 | 103 | 92 | 78 |
| Least-squares N=48, centred | 24 / 0.50 | 132 | 114 | 111 | 108 | 97 |
| Least-squares N=32, 8 future taps | 8 / 0.17 | 94 | 89 | 89 | 82 | 69 (+5.5 dB peak above 20 kHz) |
| Least-squares N=24, 6 future taps | 6 / 0.13 | 86 | 75 | 68 | 64 | 52 (+4.7 dB peak above 20 kHz) |

- Kaiser rows use cutoff at Nyquist, which suits near-unity ratios only.
- Phase count (96 taps, SINAD at 10 kHz): 32 phases 84 dB, 64 phases 96, 128 phases 108, 256 phases 120, 512 phases 132. That is 12 dB per doubling.

### CPU cost, measured
[own test] ns per output sample per channel, coefficient interpolation included, L1-warm. "% core" is one channel at 48 kHz.

| Kernel | SSE2 | AVX2+FMA | % core, AVX2 |
|---|---|---|---|
| Cubic Hermite (scalar) | 1.9 | – | 0.009 |
| 16 taps | 4.4 | 2.8 | 0.013 |
| 32 taps | 6.8 | 3.5 | 0.017 |
| 48 taps | 8.4 | 4.3 | 0.021 |
| 64 taps | 10.1 | 5.5 | 0.026 |
| 128 taps | 18.2 | 8.9 | 0.043 |

### Inferences
- [derived] PipeWire's default at equal rates: 48 taps divided by the default cutoff and rounded up to a multiple of 8 gives 56 taps, so 27 samples or 0.56 ms at 48 kHz per resampled direction.
- CPU is not the constraint; delay is. 32 resampled channels at 48 taps cost about 0.7% of a core.
- **Recommended default: centred least-squares, 32 taps, 256 phases** (16 samples). Offer "quality" at 48 to 64 taps and "lowest latency" at 32 taps with 8 future taps (8 samples).
- The asymmetric kernels trade latency for non-linear phase error and an ultrasonic boost. They are worth it only for near-unity ratios, and the boost needs a weight or limit in the design. No product documentation was found describing this approach for drift correction, so validate it by listening and measurement.
- Least-squares design, per phase μ: solve `R·h = r` with `R[i,j] = 2a·sinc(2a(ki−kj)) + λ[sinc(ki−kj) − 2a·sinc(2a(ki−kj))]`, `r[i] = 2a·sinc(2a(ki−μ))`, `a = 20000/fs`, taps `ki` running from `−(N−1−L)` to `L`, and λ about 1e-7 (1e-9 for the centred rows, which is marginally better). Compute offline in double precision and ship as tables.
- Do not switch the resampler in and out at run time. If the ratio is exactly 1.0, keep a copy path with the same delay, as PipeWire does.
- For different nominal rates (44.1 to 48 kHz) use a conventional cutoff and longer kernels. The near-unity results do not apply.
- Running at 96 kHz halves the millisecond cost and pushes the transition band out of the audible range, so 16 taps becomes viable [estimate].

### Gaps
- No published THD+N or CPU table covering zita, PipeWire and Hermite at drift-only ratios was found, which is why the tests above were run.
- The peer-reviewed ASRC literature was not reached (ACM returned 403; searches returned mostly patents).
- Multi-tone intermodulation and listening tests were not done.

## 3. Sample conversion: SIMD, dither and throughput

### Takeaway
Conversion is effectively free: 256 stereo frames take 19 to 53 ns with SIMD and 102 to 339 ns in scalar code. Use SSE2 as the baseline with SSSE3 and AVX2 variants chosen once at start-up. Dither only when reducing to 16 bits.

### Cited Findings
- PipeWire ships separate SSE2 and AVX2 format-conversion files and picks implementations from a table by matching CPU flags at init — [fmt-ops-sse2.c](https://github.com/PipeWire/pipewire/blob/master/spa/plugins/audioconvert/fmt-ops-sse2.c), [fmt-ops-avx2.c](https://github.com/PipeWire/pipewire/blob/master/spa/plugins/audioconvert/fmt-ops-avx2.c), [resample-native.c, the resampler's version of the same pattern](https://github.com/PipeWire/pipewire/blob/master/spa/plugins/audioconvert/resample-native.c).
- PortAudio's 16-bit dither is triangular: two linear congruential generators summed, then high-passed by subtracting the previous value to reduce audibility — [pa_dither.c](https://github.com/PortAudio/portaudio/blob/master/src/common/pa_dither.c).
- Adriaensen shows spectra of a −80 dBFS sine quantised to 16 bits without dither, with rectangular and triangular dither, and with noise shaping — [dithering examples](https://kokkinizita.linuxaudio.org/linuxaudio/dithering.html).

### Throughput, measured
[own test] 256 frames, stereo interleaved to or from planar float32, L1-warm.

| Conversion | Scalar | SSE2/SSSE3 | AVX2 |
|---|---|---|---|
| Int16 → Float32 | 102 ns | 53 ns | 29 ns |
| Int24 packed → Float32 | 195 ns | 33 ns (SSSE3) | 19 ns |
| Float32 → Int24 packed, clamped | 339 ns | not tested | 32 ns |
| Float32 → Int32, clamped | 313 ns | 43 ns | 22 ns |

The AVX2 24-bit paths matched the scalar results exactly, and Int24 → Float32 → Int24 was bit-exact.

### Working recipes
Used in the test above.
- **Int24 packed to float:** `pshufb` places each 3-byte sample in the top 24 bits of a 32-bit lane (mask `-1,0,1,2,-1,6,7,8,-1,3,4,5,-1,9,10,11` also de-interleaves stereo), then `cvtepi32_ps` and multiply by 2⁻³¹. No separate sign extension is needed.
- **Float to Int32:** multiply by 2³¹, clamp the top at 2147483520.0f (the largest float below 2³¹), then `cvtps_epi32`. Without the clamp, positive overflow becomes 0x80000000, which is full-scale negative. Negative overflow already lands on the correct value.
- **Float to Int24:** scale by 2²³, clamp to [−8388608, 8388607], convert, then `pshufb` to pack.
- The 16-byte loads for packed 24-bit read 4 bytes past the last 12 bytes used. Pad buffers, or finish the last block in scalar code.
- Interleave with `unpacklo/hi_epi32`; AVX2 also needs `permute2x128` because unpack works per 128-bit lane.

### Inferences
- [derived] Dither: 16-bit quantisation noise sits near −98 dBFS and becomes correlated with quiet signals, so use triangular dither of 2 LSB peak-to-peak (noise rises 4.8 dB). At 24 bits the floor is near −146 dBFS, below any converter cited here (PCM5102A is 112 dB), so dither has no practical effect.
- Pass bit-exact integer data straight through when host and device formats match and no resampling or gain is applied.
- Expose Float32 or Int32 to the ASIO host and convert once, at the device boundary.
- Avoid AVX-512: these loops are already far below 1% of a buffer period, so it adds risk for no gain [estimate].
- Dispatch by checking CPUID **and** OS support for YMM state (XGETBV), once, outside the audio thread, storing function pointers in the engine configuration.

### Gaps
- No independent published throughput table for these exact conversions was found. AMD, older Intel and Arm64 were not tested. Windows on Arm needs NEON versions.

## 4. Real-time safety

### Takeaway
Everything the audio thread touches must be pre-allocated, locked in memory and reached through wait-free single-producer/single-consumer (SPSC) queues or atomic pointer swaps. Set FTZ/DAZ on every audio thread.

### Cited Findings
- Bencina's rules for the callback: no allocation or freeing, no mutexes, no file or console I/O, no OS calls that may block, no algorithms with bad worst-case time, no untrusted third-party code. Reasons include priority inversion and unbounded critical sections — [Bencina](http://www.rossbencina.com/code/real-time-audio-programming-101-time-waits-for-nothing).
- He trusts almost no OS calls on the audio thread; `QueryPerformanceCounter` is one of two exceptions he names. He suggests locking real-time data with `VirtualLock` — [Bencina](http://www.rossbencina.com/code/real-time-audio-programming-101-time-waits-for-nothing).
- `VirtualLock` is limited to the process's minimum working set minus a small overhead. Raise it first with `SetProcessWorkingSetSize` — [Microsoft](https://learn.microsoft.com/en-us/windows/win32/api/memoryapi/nf-memoryapi-virtuallock).
- **SPSC queue cost:** `rigtorp::SPSCQueue` (padded indices, each side caching the other's index) reaches 219 Mops/s bounded with a 91 ns warm round trip on a Ryzen 7 8745HS. Boost's queue measured 187 Mops/s and 155 ns, folly's 149 Mops/s and 136 ns — [SPSCQueue README](https://github.com/rigtorp/SPSCQueue) (author's own benchmark).
- **Audio ring design:** power-of-two size with free-running 32-bit counters and index = counter modulo size. The commit functions impose no limits and accept negative counts, so the ring can recover from xruns and trim delay without locks — [Adriaensen](https://kokkinizita.linuxaudio.org/papers/adapt-resamp.pdf).
- PortAudio's ring uses the same power-of-two scheme with explicit read, write and full memory barriers — [pa_ringbuffer.c](https://github.com/PortAudio/portaudio/blob/master/src/common/pa_ringbuffer.c).
- **Denormals:** normal add/multiply takes 3 to 5 cycles; with FTZ/DAZ off, underflowing operations cost about two orders of magnitude more. FTZ/DAZ removes the penalty — [Wittmann et al., arXiv 1506.03997](https://arxiv.org/abs/1506.03997) (Sandy Bridge to Haswell and AMD Interlagos).
- [own test] A one-pole filter held in the denormal range ran at 26.8 ns/sample with FTZ/DAZ off and 1.16 ns with it on, a factor of 23.
- **Consistent multi-field reads:** JACK2 publishes its DLL state through a double-buffered atomic; readers retry if the index changed during the read — [JackFilters.h](https://github.com/jackaudio/jack2/blob/master/common/JackFilters.h).
- **Scheduling:** MMCSS "Pro Audio" is the standard Windows route to elevated thread priority. `SystemResponsiveness` reserves CPU for low-priority work, with 20% used in Microsoft's example and values below 10 clamped — [Microsoft MMCSS](https://learn.microsoft.com/en-us/windows/win32/procthread/multimedia-class-scheduler-service).
- Hard page faults are, in the LatencyMon author's view, the most common cause of dropouts — [Resplendence](https://www.resplendence.com/latencymon_using).

### Inferences
Implementation pattern:
- **Ring:** `alignas(64)` producer index plus cached consumer index on one line; consumer index plus cached producer index on another; data separately. Use release stores and acquire loads. Consider 128-byte spacing because Intel's adjacent-line prefetcher pulls pairs [estimate].
- **Config swap:** the control thread builds a complete immutable engine state (buffers, kernels, function pointers), pre-faults and locks it, then publishes the pointer atomically. The audio thread picks it up at a period boundary and returns the old pointer through a second SPSC queue for the control thread to free. The audio thread never frees.
- Crossfade 32 to 64 samples when a swap changes delay, or mute across it. ASIO hosts need a reset request when buffer size or reported latency changes.
- **MXCSR:** set FTZ (bit 15) and DAZ (bit 6) at thread start and again on return from each host callback, because the host or a plug-in can change it. Restore the original value on threads the driver does not own.
- **Glitch detection, four independent signals:** (1) device position advanced past the write pointer; (2) wake-up later than the margin by QPC; (3) callback time above a set share of the period; (4) device position jump not matching elapsed QPC × estimated rate. Put fixed-size event records in an SPSC queue and log from another thread.
- Compile the audio path without exceptions and add a debug allocator hook that traps any allocation on the audio thread.

### Gaps
- Denormal penalties on 2020s CPUs were tested on only one machine. Padded versus unpadded ring cost was not measured.
- Bencina's lock-free article was downloaded but not mined; it may add detail on multi-reader cases.

## 5. Adaptive safety margin

### Takeaway
Use fast increase and slow decrease. Raise the margin at once on an underrun or near-miss, and lower it in small steps only after a long clean period. PulseAudio is the documented example; CoreAudio's rule of thumb gives a starting value from measured timestamp jitter.

### Cited Findings
**CoreAudio safety offset**
- Defined as the number of frames ahead of (output) or behind (input) the current hardware position that is safe for I/O — [AudioHardwareBase.h](https://github.com/phracker/MacOSX-SDKs/blob/master/MacOSX11.3.sdk/System/Library/Frameworks/CoreAudio.framework/Versions/A/Headers/AudioHardwareBase.h).
- It covers DMA and transfer granularity first, timestamp inaccuracy second. It does **not** cover thread scheduling latency. No real hardware has an offset of 0 — [Jeff Moore, Apple, 2004](https://lists.apple.com/archives/coreaudio-api/2004/Oct/msg00166.html).
- USB's 1 ms clock granularity gave timestamps with about 0.5 ms average jitter (2004, full-speed era) — [same post](https://lists.apple.com/archives/coreaudio-api/2004/Oct/msg00166.html).
- Rule given on Apple's list: allow **2× timestamp jitter on input and 3× on output**, on top of the DMA offset — [Apple list, 2004](https://lists.apple.com/archives/coreaudio-api/2004/Oct/msg00267.html).
- The two Apple list pages returned errors live and were read through the Internet Archive.

**PulseAudio timer scheduling** — [alsa-sink.c](https://github.com/pulseaudio/pulseaudio/blob/master/src/modules/alsa/alsa-sink.c)
- Buffer 2 s; wake-up watermark starts at 20 ms.
- On underrun: `watermark = min(2·watermark, watermark + 10 ms)`. If it cannot grow, raise minimum latency by the same rule.
- After 20 s in which the buffer never dropped below a 100 ms threshold: `watermark = max(watermark/2, watermark − 5 ms)`.
- Minimum sleep 10 ms, minimum wake-up margin 4 ms. These constants suit desktop playback, not pro audio.

**PipeWire** — [alsa-pcm.c](https://github.com/PipeWire/pipewire/blob/master/spa/plugins/alsa/alsa-pcm.c)
- Timer mode turns off device period interrupts where possible and schedules the next wake-up from the DLL: `next_time += threshold/corr/rate`.
- Headroom is not adapted automatically. Default 0, but at least 32 samples for timer-driven capture. "Batch" devices, whose position updates only once per period, get one extra period.
- With IRQ scheduling the extra headroom is unnecessary, because the position is current at wake-up. The Pro Audio profile normally uses IRQ mode — [pipewire-props](https://docs.pipewire.org/page_man_pipewire-props_7.html).

**Windows timing tools**
- `CREATE_WAITABLE_TIMER_HIGH_RESOLUTION` (Windows 10 1803 and later) is intended for cases where delays of a few milliseconds are unacceptable — [Microsoft](https://learn.microsoft.com/en-us/windows/win32/api/synchapi/nf-synchapi-createwaitabletimerexw).
- QPC is the recommended source for timestamps of 1 µs resolution or better — [Microsoft](https://learn.microsoft.com/en-us/windows/win32/sysinfo/acquiring-high-resolution-time-stamps).

### Inferences
Proposed controller. All constants are [estimate] starting points to tune on hardware.
1. Each period record `lateness = wake QPC − DLL-predicted time` and `slack = device position − write pointer` at the end of the write. Keep a lock-free histogram with 5 to 10 µs bins.
2. Required output margin: `M_out = G + max(3·J_ts, L_p) + E_loop + guard`. `G` is transfer granularity (at least one 125 µs microframe burst for high-speed USB, or DMA FIFO), `J_ts` timestamp jitter, `L_p` the 99.999th percentile of lateness plus processing time, `E_loop` the drift-loop excursion from section 1, and `guard` 8 to 16 samples. For input use `2·J_ts`.
3. **Increase immediately:** on underrun, `M = max(1.25·M, observed shortfall + guard)`. On a near-miss (slack below `guard`), add 8 samples.
4. **Decrease slowly:** after 30 to 60 s with minimum slack above `guard + 8`, step down by 4 to 8 samples. After an underrun at some margin, do not go back below it for 10 minutes or more, doubling each time.
5. Change the margin by gliding the resampler target on slave devices. 8 samples at 200 ppm takes 0.83 s at 48 kHz [derived]. On the master, change it only at a declared reset.
6. Keep latency **reported to the host constant**: report a fixed maximum and adapt inside it, or adapt during a calibration run and then freeze. Moving latency breaks recording alignment. A "calibrate, then lock" mode is the better default for DAW users.
7. At the lowest settings prefer device event/IRQ wake-ups. Use timer wake-ups to run closer to the device pointer than the period boundary permits.

- [derived] Percentile target: at a 64-frame period and 48 kHz there are 2.7 million periods an hour, so a 99.999% margin still allows about 27 late wake-ups an hour. Tail behaviour, not average jitter, sets the margin.

### Gaps
- No published distribution of Windows 11 MMCSS wake-up jitter for audio threads was found. It must be measured on target machines.
- No source documents a shipping ASIO driver that adapts its margin at run time.

## 6. Measuring latency and benchmarking against ASIO4ALL

### Takeaway
Measure with a physical loopback cable and RTL Utility, never with the driver-reported figure. At a 64-sample setting good RME hardware measures about 4 ms, while published round trips across interfaces range from 3.6 to over 12 ms. In one 2020-era test ASIO4ALL measured 31.7 ms at its best setting where the vendor's own driver reached 5.7 ms.

### Cited Findings
**Methods and tools**
- RTL Utility 1.0.14 (25 Oct 2026) runs on Windows x64 and Arm64, macOS and Linux. It has a command line with JSON output, reports a noise-floor warning, and gives reported and measured latency — [Oblique Audio](https://oblique-audio.com/rtl-utility.php).
- Results repeat to within a sample or two — [Sound On Sound, 2012](https://www.soundonsound.com/techniques/round-trip-latency-rtl-j-scope-oscilloscope).
- It cross-checks with CEntrance's older tool: 510 versus 511 samples on the same UR22C setting — [AV Watch, 2021, in Japanese](https://av.watch.impress.co.jp/docs/series/dal/1339983.html).
- ASIO4ALL's author recommends the same tool, says ASIO4ALL can only guess hardware latency, and provides compensation sliders — [ASIO4ALL](https://asio4all.org/latency-compensation/). He also notes that a DAW's displayed latency is just the driver's claim — [2.19 comments](https://asio4all.org/version-2-19/).
- Reported figures can be wrong either way: a Babyface Pro FS in class-compliant mode on macOS reported 411 samples and measured 336 (64-sample buffer, 44.1 kHz) — [RME forum](https://forum.rme-audio.de/viewtopic.php?id=40058).
- FlexASIO warns that reported latency can badly underestimate the real figure and usually excludes hardware — [FlexASIO FAQ](https://github.com/dechamps/FlexASIO/blob/master/FAQ.md).
- LatencyMon thresholds: DPC/ISR execution below 2000 µs is "suitable", 2000 to 4000 µs "doubtful", above 4000 µs "unsuitable". The vendor calls these numbers arbitrary and says small buffers need far lower values — [Resplendence](https://www.resplendence.com/latencymon_using).
- DAWbench compares interfaces by plug-in and voice count at each **actual** round trip, because panel settings hide different safety buffers. Some interfaces need 9+ ms of playback latency to match others at 4 ms — [DAWbench](https://dawbench.substack.com/p/audio-interface-low-latency-performance).
- `KSRTAUDIO_HWLATENCY` exposes FIFO size, chipset delay and codec delay from a WaveRT driver — [Microsoft](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ksmedia/ns-ksmedia-ksrtaudio_hwlatency).

**Measured round trips (analogue loopback)**

| Device and driver | Setting | Measured RTL | Source |
|---|---|---|---|
| RME HDSPe AIO Pro (PCIe), RME ASIO | 32 / 64 samples | 2.49 / 3.94 ms | [Ableton forum](https://forum.ableton.com/viewtopic.php?p=1836585) |
| RME Babyface Pro FS (USB), RME ASIO, Windows 11 25H2 | 48 / 64 samples | 3.45 / 4.17 ms | [Ableton forum](https://forum.ableton.com/viewtopic.php?p=1836585) |
| Range across many PC interfaces, 2012 | 64, 44.1 kHz | 3.582 to 12.177 ms | [Sound On Sound](https://www.soundonsound.com/techniques/round-trip-latency-rtl-j-scope-oscilloscope) |
| Range across interfaces, DAWbench database | "64" setting | under 4 to over 12 ms | [DAWbench](https://dawbench.substack.com/p/audio-interface-low-latency-performance) |
| Babyface Pro FS, class-compliant, macOS | 64, 44.1 kHz | 336 samples (7.6 ms, derived) | [RME forum](https://forum.rme-audio.de/viewtopic.php?id=40058) |
| Steinberg UR22C, Yamaha ASIO, Windows | 64, 96 kHz | 5.31 ms | [AV Watch](https://av.watch.impress.co.jp/docs/series/dal/1339983.html) |
| NI Komplete Audio 2, **vendor ASIO** | 8, 44.1 kHz | 5.69 ms | [AV Watch, in Japanese](https://av.watch.impress.co.jp/docs/series/dal/1270953.html) |
| Same setup, **ASIO4ALL** | 512 / 128 / 64, 44.1 kHz | 46.67 / 31.72 / 72.24 ms | [AV Watch](https://av.watch.impress.co.jp/docs/series/dal/1270953.html) |
| Same setup, FL Studio ASIO | "512", 44.1 kHz | 11.66 ms | [AV Watch](https://av.watch.impress.co.jp/docs/series/dal/1270953.html) |

- The FL Studio result is shorter than two 512-sample buffers (23.2 ms), so its "512" is not the real transfer size [derived].
- The ASIO4ALL figures predate versions 2.19 to 2.22. Version 2.21 claims better round trip for USB class 1 devices — [2.21 notes](https://asio4all.org/version-2-21/). Do not quote 31.7 ms as ASIO4ALL's current performance.
- **Onboard HDA:** the inbox Windows HDAudio driver supports buffers from 128 samples (2.66 ms) to 480 samples (10 ms) at 48 kHz. The Windows 10+ shared engine adds about 1.3 ms on render and about 0 on capture — [Microsoft](https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/low-latency-audio).

**Converter group delay (typical, single-speed)**

| Part | ADC | DAC | Source |
|---|---|---|---|
| Cirrus CS4272 | 12/fs | 12/fs fast roll-off, 6.5/fs slow | [datasheet](https://statics.cirrus.com/pubs/proDatasheet/CS4272_F1.pdf) |
| TI PCM1863 | 30 samples classic FIR, 10 low-latency IIR | – | [datasheet](https://www.ti.com/lit/ds/symlink/pcm1863.pdf) |
| TI PCM5102A | – | 20/fs normal, 3.5/fs low-latency | [datasheet](https://www.ti.com/lit/ds/symlink/pcm5102a.pdf) |

### Inferences
- [derived] Converters add 24 samples (0.50 ms at 48 kHz) for a CS4272 pair and 50 samples (1.04 ms) for PCM1863 classic plus PCM5102A normal, or 13.5 samples (0.28 ms) in their low-latency modes. A driver cannot remove this.
- [derived] The RME forum results fit 44.1 kHz exactly: going from 32 to 64 samples adds 1.45 ms, which is 64 samples. Subtracting two buffers leaves about 1.04 ms of overhead for PCIe and 1.27 ms for USB. **About 1.0 to 1.3 ms over two buffers, converters included, is the practical target.**
- Budget model: `RTL = 2·B + M_in + M_out + D_src(slave only) + GD_adc + GD_dac + transport`.
- [estimate] For a class-compliant USB device at 48 kHz, B = 64, 24-sample margins each way, 24 samples of converters and about 12 of transport, RTL is about 212 samples or 4.4 ms; at B = 32, about 3.1 ms. Add 16 samples (0.33 ms) per resampled direction. For onboard HDA through the inbox driver's 128-sample floor, two buffers alone are 5.3 ms, so expect roughly 6 to 7 ms.

**In-house measurement tool**
1. Play a known broadband signal (a maximum length sequence, whose circular autocorrelation is nearly an impulse — [Wikipedia](https://en.wikipedia.org/wiki/Maximum_length_sequence) — or a short log sweep, 0.3 to 1 s, −12 dBFS) and record it through the cable.
2. Cross-correlate by FFT: `R = IFFT(conj(X)·Y)`, zero-padded to at least twice the length. The delay is the index of the largest `|R|`; use the absolute value because loopbacks can invert polarity.
3. Refine with a parabola through the peak and its neighbours: `δ = 0.5·(R₋₁ − R₊₁)/(R₋₁ − 2R₀ + R₊₁)`.
4. Reject the result if peak-to-second-peak is under about 10 dB [estimate]. Repeat across at least 20 stream restarts and report median, minimum and maximum. Restart-to-restart variation exposes unstable buffer alignment.
5. For drift, run continuously for 10+ minutes and plot delay over time. Within one device it should be flat; across two devices it should settle at the loop's fill wander.
6. A digital loopback (S/PDIF or ADAT) separates driver delay from converter delay.

**Fair comparison with ASIO4ALL**
- Same PC, USB port, device, cable, sample rate, channel count and Windows power plan. Use the current ASIO4ALL version and record it.
- Report three curves: measured RTL; the minimum buffer with **zero** glitches in 30 to 60 minutes; and achieved DSP load at that buffer.
- Compare at equal **measured RTL**, not equal panel setting.
- Tune ASIO4ALL fairly: test defaults and a tuned profile (hardware buffer, buffer offset and compensation adjusted) and publish both.
- Run idle and under stress (GPU, network, disk), logging LatencyMon with each run.
- Include WASAPI exclusive and the vendor ASIO driver as reference points; RTL Utility can test all of them.
- Cover at least a class 1 dongle, a UAC2 interface, onboard Realtek HDA, and a two-device aggregate.

### Gaps
- **No reliable measured round trip for onboard Realtek HDA** at small buffers was found, only forum statements such as "sub 5 ms", with no method given.
- No published comparison using ASIO4ALL 2.19 or later was found. This needs first-party testing.
- RTL Utility's detection algorithm is not described on its page. It was not verified as cross-correlation.
- The DAWbench result tables are images and were not read. The Ableton forum post does not state its sample rate in text; 44.1 kHz is inferred above.
- Group delay for current AKM, ESS and Realtek converters was not obtained.
